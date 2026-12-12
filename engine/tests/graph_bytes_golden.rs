//! The bytes a build writes to graph.json, held for a small project that has
//! every kind of node (file, definition, heading, external, resource, route)
//! and of edge (containment, the resolver's with and without `runs`,
//! documents, coupling). The engine keeps nodes and edges in its own types
//! while it builds; this is what says they are written as before, key for
//! key and in the same order. A change that means to change the bytes
//! rewrites the golden with `GRAPHLORE_UPDATE_GOLDEN=1 cargo test --test
//! graph_bytes_golden` and shows the difference in its commit.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use graphlore_engine::{build, BuildOptions};
use serde_json::Value;

const FILES: &[(&str, &str)] = &[
    (
        "svc/app.py",
        "import os\nimport json\nfrom flask import Flask\n\nfrom svc.store import save, load\n\napp = Flask(__name__)\nMODE = os.environ.get(\"APP_MODE\", \"dev\")\ncounter = 0\n\n\n@app.route(\"/items\", methods=[\"GET\"])\ndef list_items():\n    global counter\n    counter += 1\n    return json.dumps(load())\n\n\n@app.route(\"/items\", methods=[\"POST\"])\ndef add_item():\n    save({\"n\": counter})\n    return \"ok\"\n",
    ),
    (
        "svc/store.py",
        "import os\n\nPATH = os.environ.get(\"APP_MODE\")\n\n\nclass Store:\n    \"\"\"Keeps the items.\"\"\"\n\n    items = []\n\n    def put(self, item):\n        self.items.append(item)\n\n    def all(self):\n        return list(self.items)\n\n\n_store = Store()\n\n\ndef save(item):\n    _store.put(item)\n\n\ndef load():\n    return _store.all()\n",
    ),
    (
        "web/server.ts",
        "import express from 'express';\nimport { Color, Shape } from './shapes';\n\nconst app = express();\n\nexport class Painter {\n  color: Color = Color.Red;\n  paint(s: Shape): string {\n    return s.draw() + this.color;\n  }\n}\n\napp.get('/paint', (req, res) => {\n  res.send(new Painter().paint(new Shape()));\n});\n",
    ),
    (
        "web/shapes.ts",
        "export enum Color {\n  Red = 'red',\n  Blue = 'blue',\n}\n\nexport class Shape {\n  draw(): string {\n    return 'shape';\n  }\n}\n",
    ),
    (
        "jvm/src/main/java/acme/Animal.java",
        "package acme;\n\npublic interface Animal {\n    String sound();\n}\n",
    ),
    (
        "jvm/src/main/java/acme/Dog.java",
        "package acme;\n\nimport java.util.List;\n\npublic class Dog implements Animal {\n    enum Size { SMALL, LARGE }\n\n    private Size size = Size.SMALL;\n\n    public String sound() {\n        return \"woof\";\n    }\n\n    public List<String> sounds() {\n        return List.of(sound(), new Dog().sound());\n    }\n}\n",
    ),
    ("svc/state.py", "level = 0\n"),
    ("svc/writer.py", "from svc import state\n\n\ndef raise_level():\n    state.level = 5\n"),
    ("svc/reader.py", "from svc import state\n\n\ndef show_level():\n    return state.level + 1\n"),
    (
        "tests/test_store.py",
        "from svc.store import save\n\n\ndef test_save():\n    save({})\n",
    ),
    (
        "core/src/lib.rs",
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    use super::add;\n\n    #[test]\n    fn adds() {\n        assert_eq!(add(1, 2), 3);\n    }\n}\n",
    ),
    ("c/util.h", "int twice(int x);\n"),
    ("c/util.c", "#include \"util.h\"\n\nint twice(int x) { return 2 * x; }\n"),
    ("c/main.c", "#include \"util.h\"\n\nint main(void) { return twice(2); }\n"),
    (
        "docs/guide.md",
        "# Guide\n\nThe service keeps its items with `save` and reads them with `load`.\n\n## Painting\n\n`Painter.paint` draws a `Shape`.\n\n### Colors\n\nSee `Color`.\n",
    ),
];

fn golden() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/graph_bytes.json")
}

fn project() -> PathBuf {
    let root = std::env::temp_dir().join(format!("graphlore-bytes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    root
}

/// graph.json's bytes with the engine's version taken out (it changes with
/// every release), and with it the communities' `input`, the hash of what
/// detection read, which hashes the version too (`community::input_hash`).
fn written(root: &Path) -> String {
    let mut o = BuildOptions::new(root);
    o.out = Some(root.join("graphlore-out/graph.json"));
    build(&o).unwrap();
    let text = std::fs::read_to_string(root.join("graphlore-out/graph.json")).unwrap();
    let version = format!("\"engine_version\":\"{}\"", env!("CARGO_PKG_VERSION"));
    assert!(text.contains(&version), "no engine version in the graph");
    let text = text.replace(&version, "\"engine_version\":\"VERSION\"");
    let input = text.find("\"input\":\"").expect("no communities input in the graph") + 9;
    let end = input + text[input..].find('"').unwrap();
    assert_eq!(end - input, 16, "the input is not a 64-bit hash");
    format!("{}INPUT{}", &text[..input], &text[end..])
}

/// The keys of each kind of node and edge, in the order written.
fn shapes(graph: &Value) -> BTreeSet<String> {
    let keys = |v: &Value| -> String {
        v.as_object().unwrap().keys().cloned().collect::<Vec<_>>().join(",")
    };
    let mut out = BTreeSet::new();
    for n in graph["nodes"].as_array().unwrap() {
        let kind = n
            .get("type")
            .or_else(|| n.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string();
        out.insert(format!("node {kind}: {}", keys(n)));
    }
    for e in graph["links"].as_array().unwrap() {
        out.insert(format!("edge {}: {}", e["relation"].as_str().unwrap(), keys(e)));
    }
    out
}

#[test]
fn graph_json_is_written_byte_for_byte_as_before() {
    let root = project();
    let text = written(&root);
    let _ = std::fs::remove_dir_all(&root);
    let graph: Value = serde_json::from_str(&text).unwrap();
    // every kind the build writes is in the project
    let kinds = shapes(&graph);
    for want in [
        "node file:",
        "node function:",
        "node method:",
        "node class:",
        "node heading:",
        "node external:",
        "node resource:",
        "node route:",
        "edge contains:",
        "edge method:",
        "edge case_of:",
        "edge calls:",
        "edge imports_from:",
        "edge documents:",
        "edge couples_with:",
        "edge handles:",
    ] {
        assert!(kinds.iter().any(|k| k.starts_with(want)), "no {want} in {kinds:#?}");
    }
    // and the keys only some nodes have
    for key in [",test,", ",declaration,", ",coupling,", ",runs"] {
        assert!(kinds.iter().any(|k| k.contains(key)), "no {key} in {kinds:#?}");
    }
    if std::env::var("GRAPHLORE_UPDATE_GOLDEN").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(golden().parent().unwrap()).unwrap();
        std::fs::write(golden(), &text).unwrap();
        return;
    }
    let want = std::fs::read_to_string(golden()).unwrap();
    if text != want {
        let want_graph: Value = serde_json::from_str(&want).unwrap();
        let (now, before) = (shapes(&graph), shapes(&want_graph));
        let at = text.bytes().zip(want.bytes()).take_while(|(a, b)| a == b).count();
        let near = |s: &str| s[at.saturating_sub(80)..(at + 80).min(s.len())].to_string();
        panic!(
            "graph.json's bytes changed at byte {at}:\n now    {}\n before {}\nshapes only now: {:#?}\nshapes only before: {:#?}",
            near(&text),
            near(&want),
            now.difference(&before).collect::<Vec<_>>(),
            before.difference(&now).collect::<Vec<_>>(),
        );
    }
}
