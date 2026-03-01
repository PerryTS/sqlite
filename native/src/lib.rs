//! perry-sqlite: Native Rust implementation of Prisma ORM using sqlx + SQLite.
//!
//! Implements a JSON query protocol:
//!   TypeScript → JSON string → FFI → Rust dispatcher → sqlx → JSON result → TypeScript
//!
//! Model metadata is generated at build time from prisma/schema.prisma by build.rs.

// Pull in the generated model metadata from build.rs
include!(concat!(env!("OUT_DIR"), "/generated_models.rs"));

use once_cell::sync::Lazy;
use perry_runtime::{js_promise_new, js_promise_resolve, js_promise_reject, js_string_from_bytes, JSValue, StringHeader};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions}, Column, Row};
use std::str::FromStr;
use std::sync::Mutex;
use tokio::runtime::Runtime;

/// Queue a promise resolution. In the current architecture, resolves immediately.
/// perry-stdlib's async_bridge provides a deferred version; this inline version
/// is sufficient for perry-sqlite's usage pattern.
fn queue_promise_resolution(promise_ptr: usize, is_success: bool, result_bits: u64) {
    unsafe {
        let promise = promise_ptr as *mut perry_runtime::Promise;
        if is_success {
            js_promise_resolve(promise, f64::from_bits(result_bits));
        } else {
            js_promise_reject(promise, f64::from_bits(result_bits));
        }
    }
}

// ─── Global Tokio Runtime ────────────────────────────────────────────────────

static RT: Lazy<Runtime> = Lazy::new(|| {
    Runtime::new().expect("[perry-sqlite] Failed to create Tokio runtime")
});

// ─── Global handle registry ───────────────────────────────────────────────────
//
// Perry's FFI calling convention: when TypeScript passes a number to an i64 FFI
// parameter, Perry's codegen calls ensure_i64() which does:
//   bitcast(f64 → i64) then band with 0x0000_FFFF_FFFF_FFFF
//
// To survive this transformation, we encode handle IDs as subnormal floats:
//   f64::from_bits(id) has IEEE 754 bit pattern == id exactly (for id < 2^52).
//   ensure_i64: bitcast → id, mask → id  ✓
//
// A single unified registry stores both pool handles and transaction handles.
// Index 0 is always None (the null sentinel) so "handle == 0" means not connected.

static HANDLE_REGISTRY: Lazy<Mutex<Vec<Option<SqlitePool>>>> =
    Lazy::new(|| Mutex::new(vec![None])); // index 0 = null sentinel

/// Stores the database URL so transaction begin can create a dedicated connection.
static DB_URL: Lazy<Mutex<String>> = Lazy::new(|| Mutex::new(String::new()));

/// Register a SqlitePool and return its ID (>= 1).
fn alloc_handle(pool: SqlitePool) -> u64 {
    let mut reg = HANDLE_REGISTRY.lock().unwrap();
    let id = reg.len() as u64;
    reg.push(Some(pool));
    id
}

/// Clone the SqlitePool for the given handle ID. Returns None if invalid/freed.
fn get_handle_pool(id: i64) -> Option<SqlitePool> {
    if id <= 0 {
        return None;
    }
    let reg = HANDLE_REGISTRY.lock().unwrap();
    reg.get(id as usize).and_then(|p| p.as_ref()).map(|p| p.clone())
}

/// Free a handle by ID.
fn free_handle(id: i64) {
    if id <= 0 {
        return;
    }
    if let Ok(mut reg) = HANDLE_REGISTRY.lock() {
        if let Some(slot) = reg.get_mut(id as usize) {
            *slot = None;
        }
    }
}

/// Encode a handle ID as a subnormal f64 so Perry's ensure_i64 round-trips
/// back to the original integer ID unchanged.
/// f64::from_bits(id) has bit pattern == id, so:
///   ensure_i64(f64::from_bits(id)) = bitcast → id, mask → id ✓
fn encode_handle_id(id: u64) -> u64 {
    JSValue::number(f64::from_bits(id)).bits()
}

// ─── Query Protocol ──────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct Query {
    model: String,
    operation: String,
    args: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct ConnectConfig {
    url: Option<String>,
}

// ─── String helpers ───────────────────────────────────────────────────────────

unsafe fn read_string(ptr: *const StringHeader) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let len = (*ptr).length as usize;
    let data_ptr = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data_ptr, len);
    std::str::from_utf8(bytes).ok().map(|s| s.to_string())
}

fn resolve_ok(promise_ptr: usize, json: &str) {
    unsafe {
        let s = js_string_from_bytes(json.as_ptr(), json.len() as u32);
        let bits = JSValue::string_ptr(s).bits();
        queue_promise_resolution(promise_ptr, true, bits);
    }
}

fn resolve_err(promise_ptr: usize, msg: &str) {
    unsafe {
        let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        let bits = JSValue::string_ptr(s).bits();
        queue_promise_resolution(promise_ptr, false, bits);
    }
}

// ─── SQL query builder ────────────────────────────────────────────────────────

/// Build a WHERE clause from a Prisma `where` arg.
/// Supports flat field equality and AND/OR/NOT recursion.
fn build_where(
    where_val: &Value,
    model_def: Option<&ModelDef>,
    params: &mut Vec<Value>,
) -> String {
    match where_val {
        Value::Object(map) => {
            let mut clauses: Vec<String> = Vec::new();
            for (key, val) in map {
                match key.as_str() {
                    "AND" => {
                        if let Value::Array(arr) = val {
                            let sub: Vec<String> = arr
                                .iter()
                                .map(|v| build_where(v, model_def, params))
                                .filter(|s| !s.is_empty())
                                .collect();
                            if !sub.is_empty() {
                                clauses.push(format!("({})", sub.join(" AND ")));
                            }
                        }
                    }
                    "OR" => {
                        if let Value::Array(arr) = val {
                            let sub: Vec<String> = arr
                                .iter()
                                .map(|v| build_where(v, model_def, params))
                                .filter(|s| !s.is_empty())
                                .collect();
                            if !sub.is_empty() {
                                clauses.push(format!("({})", sub.join(" OR ")));
                            }
                        }
                    }
                    "NOT" => {
                        let sub = build_where(val, model_def, params);
                        if !sub.is_empty() {
                            clauses.push(format!("NOT ({})", sub));
                        }
                    }
                    field_name => {
                        // Resolve column name from model metadata
                        let col = model_def
                            .and_then(|m| m.fields.iter().find(|f| f.name == field_name && !f.is_relation))
                            .map(|f| f.column)
                            .unwrap_or(field_name);

                        match val {
                            Value::Object(filter) => {
                                // Operator filters: { gt: ..., lt: ..., in: [...], contains: ..., etc }
                                for (op, op_val) in filter {
                                    match op.as_str() {
                                        "equals" | "is" => {
                                            params.push(op_val.clone());
                                            clauses.push(format!("\"{col}\" = ?"));
                                        }
                                        "not" => {
                                            params.push(op_val.clone());
                                            clauses.push(format!("\"{col}\" != ?"));
                                        }
                                        "gt" => {
                                            params.push(op_val.clone());
                                            clauses.push(format!("\"{col}\" > ?"));
                                        }
                                        "gte" => {
                                            params.push(op_val.clone());
                                            clauses.push(format!("\"{col}\" >= ?"));
                                        }
                                        "lt" => {
                                            params.push(op_val.clone());
                                            clauses.push(format!("\"{col}\" < ?"));
                                        }
                                        "lte" => {
                                            params.push(op_val.clone());
                                            clauses.push(format!("\"{col}\" <= ?"));
                                        }
                                        "in" => {
                                            if let Value::Array(arr) = op_val {
                                                if arr.is_empty() {
                                                    clauses.push("1=0".to_string());
                                                } else {
                                                    let placeholders = arr.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
                                                    for v in arr { params.push(v.clone()); }
                                                    clauses.push(format!("\"{col}\" IN ({placeholders})"));
                                                }
                                            }
                                        }
                                        "notIn" => {
                                            if let Value::Array(arr) = op_val {
                                                if !arr.is_empty() {
                                                    let placeholders = arr.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
                                                    for v in arr { params.push(v.clone()); }
                                                    clauses.push(format!("\"{col}\" NOT IN ({placeholders})"));
                                                }
                                            }
                                        }
                                        "contains" => {
                                            if let Value::String(s) = op_val {
                                                params.push(Value::String(format!("%{s}%")));
                                                clauses.push(format!("\"{col}\" LIKE ?"));
                                            }
                                        }
                                        "startsWith" => {
                                            if let Value::String(s) = op_val {
                                                params.push(Value::String(format!("{s}%")));
                                                clauses.push(format!("\"{col}\" LIKE ?"));
                                            }
                                        }
                                        "endsWith" => {
                                            if let Value::String(s) = op_val {
                                                params.push(Value::String(format!("%{s}")));
                                                clauses.push(format!("\"{col}\" LIKE ?"));
                                            }
                                        }
                                        "isNull" | "isEmpty" => {
                                            clauses.push(format!("\"{col}\" IS NULL"));
                                        }
                                        "isNotNull" | "isNotEmpty" => {
                                            clauses.push(format!("\"{col}\" IS NOT NULL"));
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            Value::Null => {
                                clauses.push(format!("\"{col}\" IS NULL"));
                            }
                            _ => {
                                params.push(val.clone());
                                clauses.push(format!("\"{col}\" = ?"));
                            }
                        }
                    }
                }
            }
            if clauses.is_empty() {
                String::new()
            } else {
                clauses.join(" AND ")
            }
        }
        _ => String::new(),
    }
}

/// Build ORDER BY clause from a Prisma `orderBy` arg.
fn build_order_by(order_by: &Value, model_def: Option<&ModelDef>) -> String {
    let pairs: Vec<(String, String)> = match order_by {
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("asc").to_string()))
            .collect(),
        Value::Array(arr) => arr
            .iter()
            .filter_map(|v| v.as_object())
            .flat_map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("asc").to_string())))
            .collect(),
        _ => return String::new(),
    };

    if pairs.is_empty() {
        return String::new();
    }

    let parts: Vec<String> = pairs
        .into_iter()
        .map(|(field, dir)| {
            let col = model_def
                .and_then(|m| m.fields.iter().find(|f| f.name == field && !f.is_relation))
                .map(|f| f.column)
                .unwrap_or(field.as_str());
            let dir_sql = if dir.to_lowercase() == "desc" { "DESC" } else { "ASC" };
            format!("\"{col}\" {dir_sql}")
        })
        .collect();

    format!("ORDER BY {}", parts.join(", "))
}

/// Determine which columns to SELECT based on model fields (excludes relations).
fn build_select_cols(model_def: &ModelDef, select: Option<&Value>) -> String {
    if let Some(Value::Object(sel)) = select {
        // Explicit select — only include requested scalar fields
        let cols: Vec<String> = model_def
            .fields
            .iter()
            .filter(|f| !f.is_relation)
            .filter(|f| sel.get(f.name).and_then(|v| v.as_bool()).unwrap_or(false))
            .map(|f| format!("\"{}\"", f.column))
            .collect();
        if cols.is_empty() {
            "*".to_string()
        } else {
            cols.join(", ")
        }
    } else {
        // No select — return all scalar columns
        let cols: Vec<String> = model_def
            .fields
            .iter()
            .filter(|f| !f.is_relation)
            .map(|f| format!("\"{}\"", f.column))
            .collect();
        if cols.is_empty() { "*".to_string() } else { cols.join(", ") }
    }
}

// ─── Row → JSON conversion ───────────────────────────────────────────────────

/// Convert a sqlx SqliteRow to a serde_json::Value using model field metadata.
fn row_to_json(row: &sqlx::sqlite::SqliteRow, model_def: &ModelDef) -> Value {
    let mut map = serde_json::Map::new();
    for field in model_def.fields.iter().filter(|f| !f.is_relation) {
        let col = field.column;
        let val: Value = match field.field_type {
            FieldType::String => row
                .try_get::<Option<String>, _>(col)
                .ok()
                .map(|v| v.map(Value::String).unwrap_or(Value::Null))
                .unwrap_or(Value::Null),
            FieldType::Int => row
                .try_get::<Option<i64>, _>(col)
                .ok()
                .map(|v| v.map(|n| Value::Number(n.into())).unwrap_or(Value::Null))
                .unwrap_or(Value::Null),
            FieldType::BigInt => row
                .try_get::<Option<i64>, _>(col)
                .ok()
                .map(|v| v.map(|n| Value::String(n.to_string())).unwrap_or(Value::Null))
                .unwrap_or(Value::Null),
            FieldType::Float | FieldType::Decimal => row
                .try_get::<Option<f64>, _>(col)
                .ok()
                .map(|v| {
                    v.and_then(|n| serde_json::Number::from_f64(n).map(Value::Number))
                        .unwrap_or(Value::Null)
                })
                .unwrap_or(Value::Null),
            FieldType::Boolean => row
                .try_get::<Option<bool>, _>(col)
                .ok()
                .map(|v| v.map(Value::Bool).unwrap_or(Value::Null))
                .unwrap_or(Value::Null),
            FieldType::DateTime => row
                .try_get::<Option<chrono::DateTime<chrono::Utc>>, _>(col)
                .ok()
                .map(|v| {
                    v.map(|dt| Value::String(dt.to_rfc3339()))
                        .unwrap_or(Value::Null)
                })
                .unwrap_or(Value::Null),
            FieldType::Json => row
                .try_get::<Option<serde_json::Value>, _>(col)
                .ok()
                .map(|v| v.unwrap_or(Value::Null))
                .unwrap_or(Value::Null),
        };
        map.insert(field.name.to_string(), val);
    }
    Value::Object(map)
}

// ─── Query execution ──────────────────────────────────────────────────────────

async fn execute_query(pool: &SqlitePool, query: Query) -> Result<Value, String> {
    let args = query.args.unwrap_or(Value::Object(Default::default()));

    // Handle raw SQL operations
    if query.model == "__raw" {
        return execute_raw(pool, &query.operation, &args).await;
    }

    let model_def = find_model(&query.model)
        .ok_or_else(|| format!("Unknown model: {}", query.model))?;

    let table = model_def.table;

    match query.operation.as_str() {
        "findMany" => find_many(pool, model_def, table, &args).await,
        "findFirst" => find_first(pool, model_def, table, &args).await,
        "findUnique" => find_unique(pool, model_def, table, &args).await,
        "create" => create_record(pool, model_def, table, &args).await,
        "update" => update_record(pool, model_def, table, &args).await,
        "upsert" => upsert_record(pool, model_def, table, &args).await,
        "delete" => delete_record(pool, model_def, table, &args).await,
        "deleteMany" => delete_many(pool, model_def, table, &args).await,
        "updateMany" => update_many(pool, model_def, table, &args).await,
        "createMany" => create_many(pool, model_def, table, &args).await,
        "count" => count_records(pool, model_def, table, &args).await,
        op => Err(format!("Unsupported operation: {op}")),
    }
}

async fn execute_raw(pool: &SqlitePool, operation: &str, args: &Value) -> Result<Value, String> {
    let sql = args.get("sql").and_then(|v| v.as_str()).unwrap_or("").to_string();
    // values binding for raw queries is complex; we execute without binding for now
    match operation {
        "executeRaw" => {
            let result = sqlx::query(&sql).execute(pool).await
                .map_err(|e| format!("Raw execute error: {e}"))?;
            Ok(serde_json::json!({ "count": result.rows_affected() }))
        }
        "queryRaw" => {
            let rows = sqlx::query(&sql).fetch_all(pool).await
                .map_err(|e| format!("Raw query error: {e}"))?;
            let results: Vec<Value> = rows.iter().map(|row| {
                let mut map = serde_json::Map::new();
                for (i, col) in row.columns().iter().enumerate() {
                    let val: Value = row.try_get::<Option<String>, _>(i)
                        .ok()
                        .map(|v| v.map(Value::String).unwrap_or(Value::Null))
                        .unwrap_or(Value::Null);
                    map.insert(col.name().to_string(), val);
                }
                Value::Object(map)
            }).collect();
            Ok(Value::Array(results))
        }
        _ => Err(format!("Unknown raw operation: {operation}")),
    }
}

async fn find_many(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let mut params: Vec<Value> = Vec::new();

    let select_cols = build_select_cols(model, args.get("select"));

    let where_clause = args.get("where")
        .map(|w| {
            let clause = build_where(w, Some(model), &mut params);
            if clause.is_empty() { String::new() } else { format!("WHERE {clause}") }
        })
        .unwrap_or_default();

    let order_by = args.get("orderBy")
        .map(|o| build_order_by(o, Some(model)))
        .unwrap_or_default();

    let limit = args.get("take").and_then(|v| v.as_i64());
    let offset = args.get("skip").and_then(|v| v.as_i64()).unwrap_or(0);

    let limit_clause = match limit {
        Some(n) => format!("LIMIT {n} OFFSET {offset}"),
        None if offset > 0 => format!("LIMIT -1 OFFSET {offset}"),
        None => String::new(),
    };

    let sql = format!("SELECT {select_cols} FROM \"{table}\" {where_clause} {order_by} {limit_clause}");

    let mut q = sqlx::query(&sql);
    for p in &params {
        q = bind_param(q, p);
    }

    let rows = q.fetch_all(pool).await.map_err(|e| format!("findMany error: {e}"))?;
    let results: Vec<Value> = rows.iter().map(|r| row_to_json(r, model)).collect();
    Ok(Value::Array(results))
}

async fn find_first(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let mut args_with_take = args.as_object().cloned().unwrap_or_default();
    args_with_take.insert("take".to_string(), Value::Number(1.into()));
    let result = find_many(pool, model, table, &Value::Object(args_with_take)).await?;
    Ok(result.as_array().and_then(|arr| arr.first().cloned()).unwrap_or_else(|| serde_json::json!({ "__notFound": true })))
}

async fn find_unique(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    find_first(pool, model, table, args).await
}

async fn create_record(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let data = args.get("data")
        .and_then(|d| d.as_object())
        .ok_or("create: missing data")?;

    // Filter to scalar, non-relation fields that are present in data
    let fields: Vec<(&str, &Value)> = data
        .iter()
        .filter_map(|(k, v)| {
            model.fields.iter()
                .find(|f| f.name == k.as_str() && !f.is_relation)
                .map(|f| (f.column, v))
        })
        .collect();

    if fields.is_empty() {
        return Err("create: no scalar data fields provided".to_string());
    }

    let cols = fields.iter().map(|(c, _)| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
    let placeholders = fields.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
    let sql = format!("INSERT INTO \"{table}\" ({cols}) VALUES ({placeholders})");

    let mut q = sqlx::query(&sql);
    for (_, v) in &fields { q = bind_param(q, v); }

    let result = q.execute(pool).await.map_err(|e| format!("create error: {e}"))?;
    let last_id = result.last_insert_rowid();

    // Return the created record — use last_insert_rowid if @id is auto-increment int,
    // otherwise look up by the provided id field.
    let id_field = model.fields.iter().find(|f| f.is_id);
    let fetch_where = if let Some(id_f) = id_field {
        if let Some(id_val) = data.get(id_f.name) {
            format!("WHERE \"{}\" = '{}'", id_f.column,
                id_val.as_str().unwrap_or(&id_val.to_string()))
        } else {
            format!("WHERE \"{}\" = {last_id}", id_f.column)
        }
    } else {
        format!("WHERE rowid = {last_id}")
    };

    let select_cols = build_select_cols(model, args.get("select"));
    let fetch_sql = format!("SELECT {select_cols} FROM \"{table}\" {fetch_where} LIMIT 1");
    let rows = sqlx::query(&fetch_sql).fetch_all(pool).await
        .map_err(|e| format!("create fetch error: {e}"))?;
    Ok(rows.first().map(|r| row_to_json(r, model)).unwrap_or(Value::Null))
}

async fn update_record(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let data = args.get("data").and_then(|d| d.as_object())
        .ok_or("update: missing data")?;
    let where_val = args.get("where").ok_or("update: missing where")?;

    let set_fields: Vec<(&str, &Value)> = data
        .iter()
        .filter_map(|(k, v)| {
            model.fields.iter()
                .find(|f| f.name == k.as_str() && !f.is_relation)
                .map(|f| (f.column, v))
        })
        .collect();

    if set_fields.is_empty() {
        return Err("update: no scalar data fields".to_string());
    }

    let mut params: Vec<Value> = Vec::new();
    let set_clause = set_fields.iter()
        .map(|(c, v)| {
            params.push((*v).clone());
            format!("\"{c}\" = ?")
        })
        .collect::<Vec<_>>()
        .join(", ");

    let where_clause = build_where(where_val, Some(model), &mut params);
    let where_sql = if where_clause.is_empty() { String::new() } else { format!("WHERE {where_clause}") };

    let sql = format!("UPDATE \"{table}\" SET {set_clause} {where_sql}");
    let mut q = sqlx::query(&sql);
    for p in &params { q = bind_param(q, p); }
    q.execute(pool).await.map_err(|e| format!("update error: {e}"))?;

    // Re-fetch the updated record
    find_first(pool, model, table, &serde_json::json!({ "where": where_val, "select": args.get("select") })).await
}

async fn upsert_record(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let where_val = args.get("where").ok_or("upsert: missing where")?;
    let create_data = args.get("create").ok_or("upsert: missing create")?;
    let update_data = args.get("update").ok_or("upsert: missing update")?;

    // Check if record exists
    let existing = find_first(pool, model, table,
        &serde_json::json!({ "where": where_val })).await?;

    if existing.get("__notFound").and_then(|v| v.as_bool()).unwrap_or(false) {
        // Create — merge where + create fields
        let mut merged = serde_json::Map::new();
        if let Value::Object(w) = where_val { merged.extend(w.clone()); }
        if let Value::Object(c) = create_data { merged.extend(c.clone()); }
        create_record(pool, model, table,
            &serde_json::json!({ "data": Value::Object(merged), "select": args.get("select") })).await
    } else {
        // Update
        update_record(pool, model, table,
            &serde_json::json!({ "where": where_val, "data": update_data, "select": args.get("select") })).await
    }
}

async fn delete_record(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let where_val = args.get("where").ok_or("delete: missing where")?;

    // Fetch the record first so we can return it
    let record = find_first(pool, model, table,
        &serde_json::json!({ "where": where_val, "select": args.get("select") })).await?;

    let mut params: Vec<Value> = Vec::new();
    let where_clause = build_where(where_val, Some(model), &mut params);
    let where_sql = if where_clause.is_empty() { String::new() } else { format!("WHERE {where_clause}") };

    let sql = format!("DELETE FROM \"{table}\" {where_sql}");
    let mut q = sqlx::query(&sql);
    for p in &params { q = bind_param(q, p); }
    q.execute(pool).await.map_err(|e| format!("delete error: {e}"))?;

    Ok(record)
}

async fn delete_many(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let mut params: Vec<Value> = Vec::new();
    let where_clause = args.get("where")
        .map(|w| build_where(w, Some(model), &mut params))
        .unwrap_or_default();
    let where_sql = if where_clause.is_empty() { String::new() } else { format!("WHERE {where_clause}") };

    let sql = format!("DELETE FROM \"{table}\" {where_sql}");
    let mut q = sqlx::query(&sql);
    for p in &params { q = bind_param(q, p); }
    let result = q.execute(pool).await.map_err(|e| format!("deleteMany error: {e}"))?;

    Ok(serde_json::json!({ "count": result.rows_affected() }))
}

async fn update_many(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let data = args.get("data").and_then(|d| d.as_object())
        .ok_or("updateMany: missing data")?;

    let set_fields: Vec<(&str, &Value)> = data
        .iter()
        .filter_map(|(k, v)| {
            model.fields.iter()
                .find(|f| f.name == k.as_str() && !f.is_relation)
                .map(|f| (f.column, v))
        })
        .collect();

    if set_fields.is_empty() {
        return Ok(serde_json::json!({ "count": 0 }));
    }

    let mut params: Vec<Value> = Vec::new();
    let set_clause = set_fields.iter()
        .map(|(c, v)| { params.push((*v).clone()); format!("\"{c}\" = ?") })
        .collect::<Vec<_>>()
        .join(", ");

    let where_clause = args.get("where")
        .map(|w| build_where(w, Some(model), &mut params))
        .unwrap_or_default();
    let where_sql = if where_clause.is_empty() { String::new() } else { format!("WHERE {where_clause}") };

    let sql = format!("UPDATE \"{table}\" SET {set_clause} {where_sql}");
    let mut q = sqlx::query(&sql);
    for p in &params { q = bind_param(q, p); }
    let result = q.execute(pool).await.map_err(|e| format!("updateMany error: {e}"))?;

    Ok(serde_json::json!({ "count": result.rows_affected() }))
}

async fn create_many(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let data_arr = args.get("data").and_then(|d| d.as_array())
        .ok_or("createMany: data must be an array")?;

    let skip_duplicates = args.get("skipDuplicates").and_then(|v| v.as_bool()).unwrap_or(false);
    let insert_keyword = if skip_duplicates { "INSERT OR IGNORE" } else { "INSERT" };

    let mut count: u64 = 0;
    for item in data_arr {
        let create_args = serde_json::json!({ "data": item });
        // Use create for each item, but with INSERT OR IGNORE semantics for skip_duplicates
        if skip_duplicates {
            if let Some(data) = item.as_object() {
                let fields: Vec<(&str, &Value)> = data
                    .iter()
                    .filter_map(|(k, v)| {
                        model.fields.iter()
                            .find(|f| f.name == k.as_str() && !f.is_relation)
                            .map(|f| (f.column, v))
                    })
                    .collect();

                if fields.is_empty() { continue; }
                let cols = fields.iter().map(|(c, _)| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
                let placeholders = fields.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
                let sql = format!("{insert_keyword} INTO \"{table}\" ({cols}) VALUES ({placeholders})");
                let mut q = sqlx::query(&sql);
                for (_, v) in &fields { q = bind_param(q, v); }
                if let Ok(r) = q.execute(pool).await { count += r.rows_affected(); }
            }
        } else {
            create_record(pool, model, table, &create_args).await?;
            count += 1;
        }
    }

    Ok(serde_json::json!({ "count": count }))
}

async fn count_records(pool: &SqlitePool, model: &ModelDef, table: &str, args: &Value) -> Result<Value, String> {
    let mut params: Vec<Value> = Vec::new();
    let where_clause = args.get("where")
        .map(|w| build_where(w, Some(model), &mut params))
        .unwrap_or_default();
    let where_sql = if where_clause.is_empty() { String::new() } else { format!("WHERE {where_clause}") };

    let limit = args.get("take").and_then(|v| v.as_i64());
    let offset = args.get("skip").and_then(|v| v.as_i64()).unwrap_or(0);
    let limit_clause = match limit {
        Some(n) => format!("LIMIT {n} OFFSET {offset}"),
        None if offset > 0 => format!("LIMIT -1 OFFSET {offset}"),
        None => String::new(),
    };

    let sql = format!("SELECT COUNT(*) FROM \"{table}\" {where_sql} {limit_clause}");
    let mut q = sqlx::query(&sql);
    for p in &params { q = bind_param(q, p); }

    let row = q.fetch_one(pool).await.map_err(|e| format!("count error: {e}"))?;
    let count: i64 = row.try_get(0).unwrap_or(0);
    Ok(serde_json::json!({ "count": count }))
}

// ─── Parameter binding ────────────────────────────────────────────────────────

type QueryBuilder<'q> = sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>>;

fn bind_param<'q>(q: QueryBuilder<'q>, val: &Value) -> QueryBuilder<'q> {
    match val {
        Value::Null => q.bind(Option::<String>::None),
        Value::Bool(b) => q.bind(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                q.bind(i)
            } else if let Some(f) = n.as_f64() {
                q.bind(f)
            } else {
                q.bind(n.to_string())
            }
        }
        Value::String(s) => q.bind(s.clone()),
        // For JSON/Array values, serialize to string
        other => q.bind(other.to_string()),
    }
}

// ─── FFI Exports ─────────────────────────────────────────────────────────────

/// Connect to SQLite and return a pool handle.
/// Returns a Perry Promise resolving to an i64 handle.
#[no_mangle]
pub unsafe extern "C" fn sqlite_connect(config_json: *const StringHeader) -> *mut perry_runtime::Promise {
    let promise = js_promise_new();
    let promise_ptr = promise as usize;

    let json = match read_string(config_json) {
        Some(s) => s,
        None => {
            resolve_err(promise_ptr, "sqlite_connect: null config");
            return promise;
        }
    };

    RT.spawn(async move {
        let config: ConnectConfig = match serde_json::from_str(&json) {
            Ok(c) => c,
            Err(e) => {
                resolve_err(promise_ptr, &format!("sqlite_connect: config parse error: {e}"));
                return;
            }
        };

        let url = config.url.as_deref()
            .or_else(|| std::option_env!("DATABASE_URL"))
            .unwrap_or("")
            .to_string();

        if url.is_empty() {
            resolve_err(promise_ptr, "sqlite_connect: DATABASE_URL is not set");
            return;
        }

        // Save URL for transaction pool creation later
        *DB_URL.lock().unwrap() = url.clone();

        let connect_opts = match SqliteConnectOptions::from_str(&url) {
            Ok(o) => o.create_if_missing(true),
            Err(e) => {
                resolve_err(promise_ptr, &format!("sqlite_connect: URL parse error: {e}"));
                return;
            }
        };

        match SqlitePool::connect_with(connect_opts).await {
            Ok(pool) => {
                let id = alloc_handle(pool);
                // Encode as subnormal float so Perry's ensure_i64 round-trips the ID.
                queue_promise_resolution(promise_ptr, true, encode_handle_id(id));
            }
            Err(e) => {
                resolve_err(promise_ptr, &format!("sqlite_connect: DB error: {e}"));
            }
        }
    });

    promise
}

/// Disconnect and free a pool handle.
#[no_mangle]
pub unsafe extern "C" fn sqlite_disconnect(handle: i64) -> *mut perry_runtime::Promise {
    let promise = js_promise_new();
    let promise_ptr = promise as usize;

    if handle == 0 {
        resolve_ok(promise_ptr, "null");
        return promise;
    }

    RT.spawn(async move {
        if let Some(pool) = get_handle_pool(handle) {
            pool.close().await;
        }
        free_handle(handle);
        resolve_ok(promise_ptr, "null");
    });

    promise
}

/// Execute a Prisma-style JSON query and return a JSON result string.
#[no_mangle]
pub unsafe extern "C" fn sqlite_execute(
    handle: i64,
    query_json: *const StringHeader,
) -> *mut perry_runtime::Promise {
    let promise = js_promise_new();
    let promise_ptr = promise as usize;

    if handle == 0 {
        resolve_err(promise_ptr, "sqlite_execute: invalid pool handle (not connected)");
        return promise;
    }

    let json = match read_string(query_json) {
        Some(s) => s,
        None => {
            resolve_err(promise_ptr, "sqlite_execute: null query");
            return promise;
        }
    };

    let pool = match get_handle_pool(handle) {
        Some(p) => p,
        None => {
            resolve_err(promise_ptr, "sqlite_execute: pool not found for handle");
            return promise;
        }
    };

    RT.spawn(async move {
        let query: Query = match serde_json::from_str(&json) {
            Ok(q) => q,
            Err(e) => {
                resolve_err(promise_ptr, &format!("sqlite_execute: query parse error: {e}"));
                return;
            }
        };

        match execute_query(&pool, query).await {
            Ok(result) => {
                let result_json = serde_json::to_string(&result)
                    .unwrap_or_else(|_| "null".to_string());
                resolve_ok(promise_ptr, &result_json);
            }
            Err(e) => {
                resolve_err(promise_ptr, &format!("sqlite_execute: {e}"));
            }
        }
    });

    promise
}

/// Begin a transaction on the pool. Returns a transaction handle.
#[no_mangle]
pub unsafe extern "C" fn sqlite_transaction_begin(handle: i64) -> *mut perry_runtime::Promise {
    let promise = js_promise_new();
    let promise_ptr = promise as usize;

    if handle == 0 {
        resolve_err(promise_ptr, "sqlite_transaction_begin: invalid pool handle");
        return promise;
    }

    let pool = match get_handle_pool(handle) {
        Some(p) => p,
        None => {
            resolve_err(promise_ptr, "sqlite_transaction_begin: pool not found");
            return promise;
        }
    };

    RT.spawn(async move {
        let url = DB_URL.lock().unwrap().clone();
        if url.is_empty() {
            resolve_err(promise_ptr, "sqlite_transaction_begin: DB_URL not set");
            return;
        }

        // Create a dedicated single-connection pool for this transaction.
        // max_connections(1) ensures BEGIN, all queries, and COMMIT/ROLLBACK
        // all run on the same physical SQLite connection.
        let opts = match SqliteConnectOptions::from_str(&url) {
            Ok(o) => o.create_if_missing(true),
            Err(e) => {
                resolve_err(promise_ptr, &format!("sqlite_transaction_begin: URL error: {e}"));
                return;
            }
        };
        let tx_pool = match SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                resolve_err(promise_ptr, &format!("sqlite_transaction_begin: connect error: {e}"));
                return;
            }
        };

        if let Err(e) = sqlx::query("BEGIN").execute(&tx_pool).await {
            resolve_err(promise_ptr, &format!("sqlite_transaction_begin: BEGIN error: {e}"));
            return;
        }

        let tx_id = alloc_handle(tx_pool);
        queue_promise_resolution(promise_ptr, true, encode_handle_id(tx_id));
    });

    promise
}

/// Commit or roll back a transaction.
#[no_mangle]
pub unsafe extern "C" fn sqlite_transaction_end(
    tx_handle: i64,
    options_json: *const StringHeader,
) -> *mut perry_runtime::Promise {
    let promise = js_promise_new();
    let promise_ptr = promise as usize;

    if tx_handle == 0 {
        resolve_ok(promise_ptr, "null");
        return promise;
    }

    let options_str = read_string(options_json).unwrap_or_else(|| r#"{"commit":true}"#.to_string());

    RT.spawn(async move {
        let commit = serde_json::from_str::<Value>(&options_str)
            .ok()
            .and_then(|v| v.get("commit").and_then(|c| c.as_bool()))
            .unwrap_or(true);

        if let Some(pool) = get_handle_pool(tx_handle) {
            let sql = if commit { "COMMIT" } else { "ROLLBACK" };
            let _ = sqlx::query(sql).execute(&pool).await;
        }
        free_handle(tx_handle);

        resolve_ok(promise_ptr, "null");
    });

    promise
}
