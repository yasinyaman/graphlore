//! Comments that state a reason and the records code cites (`rationale.rs`):
//! a note is a node with a `rationale_for` edge to the innermost definition
//! that holds it, else its file; `ADR-12` / `RFC 42` in a comment is a
//! `cites` edge to the one document that is that record.

use std::collections::BTreeSet;

use graphlore_engine::{build_graph, BuildOptions};
use serde_json::Value;

fn build(name: &str, files: &[(&str, &str)]) -> (Value, Value) {
    let dir =
        std::env::temp_dir().join(format!("graphlore-rationale-{name}-{}", std::process::id()));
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

/// `(note id, label, marker, location, target)` of every note.
fn notes(graph: &Value) -> BTreeSet<(String, String, String, String, String)> {
    let links = graph["links"].as_array().unwrap();
    graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["type"] == "rationale")
        .map(|n| {
            let s = |k: &str| n[k].as_str().unwrap_or("").to_string();
            let target = links
                .iter()
                .find(|e| e["source"] == n["id"] && e["relation"] == "rationale_for")
                .map(|e| e["target"].as_str().unwrap().to_string())
                .unwrap_or_default();
            (s("id"), s("label"), s("marker"), s("source_location"), target)
        })
        .collect()
}

fn cites(graph: &Value) -> BTreeSet<(String, String, String)> {
    graph["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["relation"] == "cites")
        .map(|e| {
            let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
            (s("source"), s("target"), s("context"))
        })
        .collect()
}

fn set(
    rows: &[(&str, &str, &str, &str, &str)],
) -> BTreeSet<(String, String, String, String, String)> {
    rows.iter()
        .map(|(a, b, c, d, e)| {
            (a.to_string(), b.to_string(), c.to_string(), d.to_string(), e.to_string())
        })
        .collect()
}

#[test]
fn a_note_belongs_to_the_definition_that_holds_it() {
    let (g, report) = build(
        "python",
        &[
            (
                "app/cache.py",
                "# NOTE: module-wide, the cache is shared by every worker\n\nclass Cache:\n    # WHY: a dict, not an LRU: entries never outnumber the routes\n    # and the routes are known at start.\n\n    def get(self, key):\n        # HACK: a miss returns None; see ADR-3\n        return self.d.get(key)\n\n    # TODO(ana): expire\n    # FIXME: see RFC 7231\n    def put(self, key, value):\n        # note: lower case is no marker\n        self.d[key] = value  # IMPORTANT: password=hunter2 is not a label\n",
            ),
            ("docs/adr/0003-cache-misses.md", "# Cache misses\n\nNone is a miss.\n"),
        ],
    );
    assert_eq!(
        notes(&g),
        set(&[
            (
                "app_cache_note_l1",
                "module-wide, the cache is shared by every worker",
                "NOTE",
                "L1",
                "app_cache",
            ),
            (
                "app_cache_note_l4",
                "a dict, not an LRU: entries never outnumber the routes and the routes are known…",
                "WHY",
                "L4-L5",
                "app_cache_cache",
            ),
            (
                "app_cache_note_l8",
                "a miss returns None; see ADR-3",
                "HACK",
                "L8",
                "app_cache_cache_get",
            ),
            ("app_cache_note_l11", "expire", "TODO", "L11", "app_cache_cache_put"),
            ("app_cache_note_l12", "see RFC 7231", "FIXME", "L12", "app_cache_cache_put"),
            (
                "app_cache_note_l15",
                "password=[redacted] is not a label",
                "IMPORTANT",
                "L15",
                "app_cache_cache_put",
            ),
        ])
    );
    // ADR 3 is the project's decision record; RFC 7231 is no document of it
    assert_eq!(
        cites(&g),
        BTreeSet::from([(
            "app_cache_cache_get".to_string(),
            "docs_adr_0003_cache_misses".to_string(),
            "ADR-3".to_string()
        )])
    );
    let r = &report["rationale"];
    assert_eq!(r["notes"], 6);
    assert_eq!(r["citations"], 2);
    assert_eq!(r["cited"], 1);
    assert_eq!(r["not_found"], 1);
}

#[test]
fn notes_are_read_in_every_comment_syntax() {
    let (g, _) = build(
        "polyglot",
        &[
            (
                "src/lib.rs",
                "/// NOTE: the parser keeps no state\npub fn parse() {}\n\n/*\n * WHY: a block comment's lines\n * go on together\n */\npub fn walk() {}\n",
            ),
            (
                "web/app.ts",
                "export class App {\n  /** RATIONALE: one instance per page, see ADR 0012 */\n  start(): void {}\n}\n",
            ),
            ("decisions/adr-12-one-app.md", "# ADR 12: One app per page\n"),
            ("main.go", "package main\n\n// TODO: flags\nfunc main() {}\n"),
        ],
    );
    let got: BTreeSet<(String, String, String)> = notes(&g)
        .into_iter()
        .map(|(_, label, marker, _, target)| (label, marker, target))
        .collect();
    let want: BTreeSet<(String, String, String)> = [
        ("the parser keeps no state", "NOTE", "src_lib_parse"),
        ("a block comment's lines go on together", "WHY", "src_lib_walk"),
        ("one instance per page, see ADR 0012", "RATIONALE", "web_app_app_start"),
        ("flags", "TODO", "main_main"),
    ]
    .into_iter()
    .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
    .collect();
    assert_eq!(got, want);
    assert_eq!(
        cites(&g),
        BTreeSet::from([(
            "web_app_app_start".to_string(),
            "decisions_adr_12_one_app".to_string(),
            "ADR-12".to_string()
        )])
    );
    // a note joins the community of what it is about
    let community = |id: &str| {
        g["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap()["community"].clone()
    };
    let note = notes(&g).into_iter().find(|n| n.2 == "TODO").unwrap();
    assert_eq!(community(&note.0), community("main_main"));
}

#[test]
fn a_record_two_documents_answer_names_neither() {
    let (g, report) = build(
        "ambiguous",
        &[
            ("a.py", "def f():\n    # see ADR-1\n    pass\n"),
            ("docs/adr/0001-a.md", "# A\n"),
            ("old/adr/0001-b.md", "# B\n"),
        ],
    );
    assert!(cites(&g).is_empty());
    assert_eq!(report["rationale"]["ambiguous"], 1);
}

#[test]
fn every_language_reads_its_notes() {
    // (one function per language, a note written inside it)
    let files: &[(&str, &str)] = &[
        ("a.py", "def f():\n    # NOTE: python\n    pass\n"),
        ("b.js", "function f() {\n  // NOTE: javascript\n}\n"),
        ("c.ts", "function f(): void {\n  /* NOTE: typescript */\n}\n"),
        ("d.go", "package d\n\nfunc F() {\n\t// NOTE: go\n}\n"),
        ("e.rs", "fn f() {\n    // NOTE: rust\n}\n"),
        ("F.java", "class F {\n  void f() {\n    // NOTE: java\n  }\n}\n"),
        ("g.kt", "fun f() {\n    // NOTE: kotlin\n}\n"),
        ("h.scala", "object H {\n  def f(): Unit = {\n    // NOTE: scala\n  }\n}\n"),
        ("i.c", "void f(void) {\n    /* NOTE: c */\n}\n"),
        ("j.cpp", "void f() {\n    // NOTE: cpp\n}\n"),
        ("K.cs", "class K {\n  void F() {\n    // NOTE: csharp\n  }\n}\n"),
        ("l.rb", "def f\n  # NOTE: ruby\nend\n"),
        ("m.php", "<?php\nfunction f() {\n    # NOTE: php\n}\n"),
        ("n.swift", "func f() {\n    // NOTE: swift\n}\n"),
    ];
    let (g, _) = build("languages", files);
    let got: BTreeSet<String> = notes(&g).into_iter().map(|n| n.1).collect();
    let want: BTreeSet<String> = [
        "python",
        "javascript",
        "typescript",
        "go",
        "rust",
        "java",
        "kotlin",
        "scala",
        "c",
        "cpp",
        "csharp",
        "ruby",
        "php",
        "swift",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(got, want);
    // each to its function, none to a file
    let ids: BTreeSet<String> = g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["id"].as_str().map(String::from))
        .collect();
    for (_, label, _, _, target) in notes(&g) {
        let hub = ids.contains(&target)
            && g["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["id"] == target.as_str() && n["kind"] == "file");
        assert!(!hub, "{label} -> {target}");
    }
}
