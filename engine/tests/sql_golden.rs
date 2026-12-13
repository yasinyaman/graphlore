//! SQL schema files (`sql.rs`): a table or view a `.sql` file defines is a
//! resource node with its columns, a foreign key a `references` edge, and the
//! code's reads and writes of the table go to it, even from one definition.

use std::collections::BTreeSet;

use graphlore_engine::{build_graph, BuildOptions};
use serde_json::Value;

fn build(name: &str, files: &[(&str, &str)]) -> (Value, Value) {
    let dir = std::env::temp_dir().join(format!("graphlore-sql-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, text) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let (graph, report) = build_graph(&BuildOptions::new(&dir)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (graph, serde_json::to_value(&report).unwrap())
}

fn node<'g>(graph: &'g Value, id: &str) -> &'g Value {
    graph["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap_or_else(|| {
        let ids: Vec<&str> =
            graph["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_str()).collect();
        panic!("no node {id}: {ids:?}")
    })
}

/// `(source, target, relation, context)` of the edges that reach a table.
fn edges(graph: &Value) -> BTreeSet<(String, String, String, String)> {
    let tables: BTreeSet<&str> = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["type"] == "resource")
        .filter_map(|n| n["id"].as_str())
        .collect();
    graph["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| tables.contains(e["target"].as_str().unwrap_or("")))
        .map(|e| {
            let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
            (s("source"), s("target"), s("relation"), s("context"))
        })
        .collect()
}

fn set(rows: &[(&str, &str, &str, &str)]) -> BTreeSet<(String, String, String, String)> {
    rows.iter()
        .map(|(a, b, c, d)| (a.to_string(), b.to_string(), c.to_string(), d.to_string()))
        .collect()
}

#[test]
fn the_code_reaches_the_tables_its_schema_defines() {
    let (g, report) = build(
        "join",
        &[
            (
                "db/001_init.sql",
                "CREATE TABLE public.users (\n  id bigint PRIMARY KEY,\n  name text NOT NULL\n);\n\nCREATE TABLE orders (\n  id bigint PRIMARY KEY,\n  user_id bigint REFERENCES users(id)\n);\n",
            ),
            (
                "db/002_views.sql",
                "ALTER TABLE users ADD COLUMN email text;\nCREATE VIEW big_orders AS SELECT o.id FROM orders o JOIN users u ON u.id = o.user_id;\n",
            ),
            (
                "app/store.py",
                "def save(db, u):\n    db.execute(\"INSERT INTO users (id, name) VALUES (?, ?)\", u)\n\n\ndef count(db):\n    return db.execute(\"SELECT count(*) FROM big_orders\")\n\n\ndef audit(db):\n    return db.execute(\"SELECT * FROM audit_log WHERE id = ?\")\n",
            ),
        ],
    );
    let users = node(&g, "table_users");
    assert_eq!(users["type"], "resource");
    assert_eq!(users["resource"], "table");
    assert_eq!(users["source_file"], "db/001_init.sql");
    assert_eq!(users["source_location"], "L1-L4");
    let columns: Vec<&str> =
        users["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(columns, ["id", "name", "email"]);
    assert_eq!(node(&g, "view_big_orders")["kind"], "view");
    assert_eq!(
        edges(&g),
        set(&[
            ("app_store_save", "table_users", "writes", "sql"),
            ("app_store_count", "view_big_orders", "reads", "sql"),
            ("table_orders", "table_users", "references", "foreign_key"),
            ("view_big_orders", "table_orders", "reads", "view"),
            ("view_big_orders", "table_users", "reads", "view"),
        ])
    );
    // a table no schema file defines, touched once: no node, as before
    assert!(g["nodes"].as_array().unwrap().iter().all(|n| n["label"] != "audit_log"));
    let r = &report["sql"];
    assert_eq!(
        (r["files"].as_u64(), r["tables"].as_u64(), r["views"].as_u64()),
        (Some(2), Some(2), Some(1))
    );
    assert_eq!(r["foreign_keys"], 1);
}

#[test]
fn a_name_two_schemas_define_joins_no_code() {
    let (g, report) = build(
        "ambiguous",
        &[
            ("schema.sql", "CREATE TABLE users (id int);\nCREATE TABLE audit.users (id int);\n"),
            ("a.py", "def f(db):\n    db.execute(\"SELECT * FROM users WHERE id = ?\")\n"),
        ],
    );
    assert_eq!(report["sql"]["ambiguous"], serde_json::json!(["users"]));
    assert!(edges(&g).is_empty());
    assert_eq!(node(&g, "table_audit_users")["key"], "users");
}
