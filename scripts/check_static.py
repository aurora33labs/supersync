#!/usr/bin/env python3
"""Validate SQLite query preparation and API route coverage without downloading tools.

This supplements cargo tests; it is not a Rust type check or an HTTP integration test.
"""
from pathlib import Path
import json
import re
import sqlite3
import tempfile

ROOT = Path(__file__).resolve().parents[1]
connection = sqlite3.connect(":memory:")
connection.execute("PRAGMA foreign_keys=ON")
# sqlx creates this table itself; the server reads it to know which migrations are pending.
connection.execute("CREATE TABLE _sqlx_migrations (version BIGINT PRIMARY KEY, description TEXT NOT NULL, installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, success BOOLEAN NOT NULL, checksum BLOB NOT NULL, execution_time BIGINT NOT NULL)")
for migration in sorted((ROOT / "crates/server/migrations").glob("*.sql")):
    connection.executescript(migration.read_text())
queries = 0
for path in (ROOT / "crates/server/src").glob("*.rs"):
    for match in re.finditer(r'sqlx::query(?:_scalar)?\("((?:[^"\\]|\\.)*)"\)', path.read_text()):
        query = match.group(1)
        connection.execute("EXPLAIN " + query, [None] * query.count("?"))
        queries += 1

# Verify the schema protects old revisions, memberships and dangling attachments.
connection.execute("INSERT INTO users(id,username,display_name,password_hash,admin,created_at) VALUES ('u','alice','Alice','hash',1,'now')")
connection.execute("INSERT INTO projects(id,name,created_at) VALUES ('p','Project','now')")
connection.execute("INSERT INTO members VALUES ('p','u','owner')")
connection.execute("INSERT INTO items(id,project_id,kind,head) VALUES ('i','p','note',1)")
connection.execute("INSERT INTO revisions VALUES ('i',1,'Title','Original','[]','u','now',NULL)")
connection.commit()
try:
    connection.execute("INSERT INTO revisions VALUES ('i',1,'Title','Overwrite','[]','u','now',NULL)")
    raise AssertionError("A revision was overwritten")
except sqlite3.IntegrityError:
    connection.rollback()
try:
    connection.execute("INSERT INTO attachments VALUES ('a','i',1,'missing-upload')")
    raise AssertionError("Dangling attachment accepted")
except sqlite3.IntegrityError:
    connection.rollback()
assert connection.execute("SELECT body FROM revisions WHERE item_id='i' AND version=1").fetchone()[0] == "Original"

# One version everywhere: the workspace, the web app and the changelog's latest release.
cargo_version = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M).group(1)
web_version = json.loads((ROOT / "apps/web/package.json").read_text())["version"]
assert web_version == cargo_version, f"apps/web/package.json {web_version} != Cargo.toml {cargo_version}"
released = re.findall(r"^## \[(\d[^\]]*)\]", (ROOT / "CHANGELOG.md").read_text(), re.M)
assert released and released[0] == cargo_version, f"CHANGELOG's latest release {released[:1]} != {cargo_version}"

spec = json.loads((ROOT / "docs/openapi.json").read_text())
routes = set(re.findall(r'\.route\(\s*"/api/v1([^"]+)"', (ROOT / "crates/server/src/lib.rs").read_text()))
assert routes - {"/openapi.json"} == set(spec["paths"]), (routes, set(spec["paths"]))
for path, methods in spec["paths"].items():
    for operation in methods.values():
        params = {p["name"] for p in operation.get("parameters", []) if p["in"] == "path"}
        assert params == set(re.findall(r"\{([^}]+)\}", path)), path
for path in ROOT.rglob("*.json"):
    if any(p in path.parts for p in (".cache", "node_modules", "target")):
        continue
    json.loads(path.read_text())
print(f"Prepared {queries} SQLite queries; schema integrity, {len(routes)-1} API routes and JSON validated.")
