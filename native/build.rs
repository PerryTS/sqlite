//! build.rs — Reads prisma/schema.prisma and generates Rust model metadata.
//!
//! Generates `src/generated_models.rs` with:
//!   - `ModelDef` and `FieldDef` structs
//!   - `MODELS` constant: a static slice of all model definitions
//!   - `table_name(model)` helper
//!
//! The schema path is resolved in this order:
//!   1. PRISMA_SCHEMA_PATH env var
//!   2. ../../../chainblick/api/prisma/schema.prisma (relative to this crate)
//!   3. Falls back to an empty model list with a compile warning.

use std::{
    env,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn main() {
    // Tell Cargo to re-run if the schema changes
    let schema_path = find_schema();
    if let Some(ref p) = schema_path {
        println!("cargo:rerun-if-changed={}", p.display());
    }
    println!("cargo:rerun-if-env-changed=PRISMA_SCHEMA_PATH");

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR not set");
    let dest = Path::new(&out_dir).join("generated_models.rs");

    let models = schema_path
        .and_then(|p| fs::read_to_string(&p).ok())
        .map(|src| parse_schema(&src))
        .unwrap_or_else(|| {
            eprintln!("cargo:warning=perry-prisma: schema.prisma not found — using empty model list");
            Vec::new()
        });

    let mut f = fs::File::create(&dest).expect("Cannot create generated_models.rs");
    emit_model_code(&mut f, &models);
}

fn find_schema() -> Option<PathBuf> {
    // 1. Env var
    if let Ok(p) = env::var("PRISMA_SCHEMA_PATH") {
        let path = PathBuf::from(p);
        if path.exists() {
            return Some(path);
        }
    }

    // 2. Default relative path
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").ok()?;
    let default = PathBuf::from(&manifest_dir)
        .join("../../chainblick/api/prisma/schema.prisma");

    if default.exists() {
        Some(default.canonicalize().unwrap_or(default))
    } else {
        None
    }
}

// ─── Schema Parser ────────────────────────────────────────────────────────────

#[derive(Debug)]
struct ModelDef {
    name: String,
    /// The MySQL table name (Prisma defaults to the model name)
    table: String,
    fields: Vec<FieldDef>,
}

#[derive(Debug)]
struct FieldDef {
    /// Prisma/TypeScript field name (camelCase)
    name: String,
    /// MySQL column name (same as field name in Prisma by default)
    column: String,
    /// Rust-facing type tag
    field_type: FieldType,
    nullable: bool,
    is_id: bool,
    is_unique: bool,
    /// True if this field is a relation (not a direct column)
    is_relation: bool,
    /// Default value token (for code generation commentary)
    default_val: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldType {
    String,
    Int,
    BigInt,
    Float,
    Decimal,
    Boolean,
    DateTime,
    Json,
}

impl FieldType {
    fn as_str(self) -> &'static str {
        match self {
            FieldType::String => "String",
            FieldType::Int => "Int",
            FieldType::BigInt => "BigInt",
            FieldType::Float => "Float",
            FieldType::Decimal => "Decimal",
            FieldType::Boolean => "Boolean",
            FieldType::DateTime => "DateTime",
            FieldType::Json => "Json",
        }
    }
}

fn parse_type(raw: &str) -> (FieldType, bool) {
    let (base, nullable) = if raw.ends_with('?') {
        (&raw[..raw.len() - 1], true)
    } else {
        (raw, false)
    };
    let ft = match base {
        "String" => FieldType::String,
        "Int" => FieldType::Int,
        "BigInt" => FieldType::BigInt,
        "Float" => FieldType::Float,
        "Decimal" => FieldType::Decimal,
        "Boolean" => FieldType::Boolean,
        "DateTime" => FieldType::DateTime,
        "Json" => FieldType::Json,
        _ => FieldType::String, // unknown types / relations treated as String placeholder
    };
    (ft, nullable)
}

/// Returns true if this field line represents a relation (another model, not scalar).
fn is_scalar_type(raw: &str) -> bool {
    let base = raw.trim_end_matches('?').trim_end_matches("[]");
    matches!(
        base,
        "String" | "Int" | "BigInt" | "Float" | "Decimal" | "Boolean" | "DateTime" | "Json"
    )
}

fn parse_schema(src: &str) -> Vec<ModelDef> {
    let mut models = Vec::new();
    let mut in_model = false;
    let mut current_name = String::new();
    let mut current_fields: Vec<FieldDef> = Vec::new();

    for line in src.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with("model ") && trimmed.ends_with('{') {
            in_model = true;
            current_name = trimmed
                .strip_prefix("model ")
                .unwrap_or("")
                .trim_end_matches('{')
                .trim()
                .to_string();
            current_fields.clear();
            continue;
        }

        if in_model && trimmed == "}" {
            in_model = false;
            models.push(ModelDef {
                table: current_name.clone(),
                name: current_name.clone(),
                fields: std::mem::take(&mut current_fields),
            });
            continue;
        }

        if !in_model {
            continue;
        }

        // Skip comments, blank lines, annotations-only lines, @@-directives
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with("@@")
        {
            continue;
        }

        // Parse field line: `fieldName  FieldType?  @attribute  // comment`
        let without_comment = if let Some(pos) = trimmed.find("//") {
            &trimmed[..pos]
        } else {
            trimmed
        };

        let tokens: Vec<&str> = without_comment.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }

        let field_name = tokens[0];
        let raw_type = tokens[1];

        // Skip relation fields (type is another model, not a scalar or array of scalars)
        // Relation fields have type names starting with uppercase that aren't scalar types.
        // We still include them as "relation" markers (is_relation = true) but won't map to columns.
        let is_rel = !is_scalar_type(raw_type);

        let (ft, nullable) = parse_type(raw_type);

        let is_id = tokens.iter().any(|t| *t == "@id");
        let is_unique = tokens.iter().any(|t| *t == "@unique");

        // Extract @default(...) value
        let default_val = tokens
            .iter()
            .find_map(|t| {
                if t.starts_with("@default(") {
                    Some(t.trim_start_matches("@default(").trim_end_matches(')').to_string())
                } else {
                    None
                }
            });

        // @map("column_name") override
        let column = tokens
            .iter()
            .find_map(|t| {
                if t.starts_with("@map(\"") {
                    Some(t.trim_start_matches("@map(\"").trim_end_matches("\")").to_string())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| field_name.to_string());

        current_fields.push(FieldDef {
            name: field_name.to_string(),
            column,
            field_type: ft,
            nullable: nullable || is_rel,
            is_id,
            is_unique,
            is_relation: is_rel,
            default_val,
        });
    }

    models
}

// ─── Code Generator ───────────────────────────────────────────────────────────

fn emit_model_code(f: &mut fs::File, models: &[ModelDef]) {
    writeln!(f, "// AUTO-GENERATED by perry-prisma build.rs — do not edit manually.").unwrap();
    writeln!(f).unwrap();

    // FieldType enum
    writeln!(f, "#[derive(Debug, Clone, Copy, PartialEq, Eq)]").unwrap();
    writeln!(f, "pub enum FieldType {{").unwrap();
    writeln!(f, "    String, Int, BigInt, Float, Decimal, Boolean, DateTime, Json,").unwrap();
    writeln!(f, "}}").unwrap();
    writeln!(f).unwrap();

    // FieldDef struct
    writeln!(f, "#[derive(Debug)]").unwrap();
    writeln!(f, "pub struct FieldDef {{").unwrap();
    writeln!(f, "    pub name: &'static str,").unwrap();
    writeln!(f, "    pub column: &'static str,").unwrap();
    writeln!(f, "    pub field_type: FieldType,").unwrap();
    writeln!(f, "    pub nullable: bool,").unwrap();
    writeln!(f, "    pub is_id: bool,").unwrap();
    writeln!(f, "    pub is_unique: bool,").unwrap();
    writeln!(f, "    pub is_relation: bool,").unwrap();
    writeln!(f, "}}").unwrap();
    writeln!(f).unwrap();

    // ModelDef struct
    writeln!(f, "#[derive(Debug)]").unwrap();
    writeln!(f, "pub struct ModelDef {{").unwrap();
    writeln!(f, "    pub name: &'static str,").unwrap();
    writeln!(f, "    pub table: &'static str,").unwrap();
    writeln!(f, "    pub fields: &'static [FieldDef],").unwrap();
    writeln!(f, "}}").unwrap();
    writeln!(f).unwrap();

    // One const per model's field list
    for model in models {
        let const_name = format!("{}_FIELDS", model.name.to_uppercase());
        writeln!(f, "pub static {const_name}: &[FieldDef] = &[").unwrap();
        for field in &model.fields {
            writeln!(
                f,
                "    FieldDef {{ name: {:?}, column: {:?}, field_type: FieldType::{}, nullable: {}, is_id: {}, is_unique: {}, is_relation: {} }},",
                field.name,
                field.column,
                field.field_type.as_str(),
                field.nullable,
                field.is_id,
                field.is_unique,
                field.is_relation,
            ).unwrap();
        }
        writeln!(f, "];").unwrap();
        writeln!(f).unwrap();
    }

    // MODELS slice
    writeln!(f, "pub static MODELS: &[ModelDef] = &[").unwrap();
    for model in models {
        let const_name = format!("{}_FIELDS", model.name.to_uppercase());
        writeln!(
            f,
            "    ModelDef {{ name: {:?}, table: {:?}, fields: {const_name} }},",
            model.name, model.table,
        ).unwrap();
    }
    writeln!(f, "];").unwrap();
    writeln!(f).unwrap();

    // Helper: find model by name
    writeln!(f, "pub fn find_model(name: &str) -> Option<&'static ModelDef> {{").unwrap();
    writeln!(f, "    MODELS.iter().find(|m| m.name == name)").unwrap();
    writeln!(f, "}}").unwrap();
}
