#!/usr/bin/env bash
# Run the perry-sqlite integration test suite.
#
# Usage:
#   cd tests && ./run.sh
#   OR from the perry-sqlite root:
#   DATABASE_URL=sqlite:/tmp/perry_sqlite_test.db tests/run.sh
#
# Requires:
#   - perry CLI installed (https://perry.dev)
#   - npm or bun (for installing the local perry-sqlite dependency)
#   - The chainblick prisma schema at ../../../chainblick/api/prisma/schema.prisma
#     OR set PRISMA_SCHEMA_PATH to point at a valid schema file

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

# ── Configuration ────────────────────────────────────────────────────────────

DB_URL="${DATABASE_URL:-sqlite:/tmp/perry_sqlite_test.db}"
BIN="/tmp/perry_sqlite_test"

echo "perry-sqlite test suite"
echo "  DB:     $DB_URL"
echo "  Binary: $BIN"
echo ""

# ── Dependencies ─────────────────────────────────────────────────────────────

if [ ! -d node_modules ]; then
  echo "[setup] Installing dependencies..."
  if command -v bun &>/dev/null; then
    bun install
  else
    npm install
  fi
fi

# ── Compile ───────────────────────────────────────────────────────────────────

echo "[compile] perry compile test.ts -o $BIN"
DATABASE_URL="$DB_URL" perry compile test.ts -o "$BIN"

echo "[compile] Done."
echo ""

# ── Run ───────────────────────────────────────────────────────────────────────

echo "[run] Executing test binary..."
echo ""
DATABASE_URL="$DB_URL" "$BIN"
