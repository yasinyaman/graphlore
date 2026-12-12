//! An expression nested tens of thousands deep (generated code, a test
//! source): read in time linear in its length, and on a stack it fits in.
//! A chain `a + b + … + z` is one binary node per link: every question the
//! reader asked of a node's ancestors, or of what a link is made of, made it
//! quadratic (C# 4,000 terms 18 s), and the recursion down it overflowed a
//! reading thread's stack from about 3,000, which ended the whole build.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use graphlore_engine::{build_graph, BuildOptions};
use serde_json::Value;

fn project(name: &str, files: &[(&str, String)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("graphlore-deep-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (rel, text) in files {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    root
}

fn build(root: &Path) -> Value {
    let mut o = BuildOptions::new(root);
    o.out = Some(root.join("graphlore-out/graph.json"));
    // (on worker threads, whose stack is what overflowed)
    o.threads = Some(2);
    build_graph(&o).unwrap();
    let g =
        serde_json::from_str(&fs::read_to_string(root.join("graphlore-out/graph.json")).unwrap())
            .unwrap();
    let _ = fs::remove_dir_all(root);
    g
}

fn chain(terms: usize) -> String {
    (0..terms).map(|i| format!("x{}", i % 3)).collect::<Vec<_>>().join(" + ")
}

fn csharp(terms: usize) -> String {
    format!(
        "class Money {{\n    public static Money operator +(Money a, Money b) => a;\n}}\n\nclass Ledger {{\n    static Money Total(Money x0, Money x1, Money x2) {{\n        return {};\n    }}\n}}\n",
        chain(terms)
    )
}

fn cpp(terms: usize) -> String {
    format!(
        "class Money {{\n public:\n  Money operator+(const Money& o) const {{ return *this; }}\n}};\n\nMoney Total(const Money& x0, const Money& x1, const Money& x2) {{\n  return {};\n}}\n",
        chain(terms)
    )
}

/// `source -calls-> target` by the ends of the two ids.
fn calls(g: &Value, source_end: &str, target_end: &str) -> bool {
    g["links"].as_array().unwrap().iter().any(|e| {
        e["relation"] == "calls"
            && e["source"].as_str().unwrap_or("").ends_with(source_end)
            && e["target"].as_str().unwrap_or("").ends_with(target_end)
    })
}

#[test]
fn a_short_chain_calls_the_user_defined_operator() {
    let g = build(&project("short", &[("Ledger.cs", csharp(5)), ("money.cpp", cpp(5))]));
    assert!(calls(&g, "ledger_total", "money_operator"), "C#: Total -calls-> Money.operator+");
    assert!(calls(&g, "money_total", "money_operator"), "C++: Total -calls-> Money.operator+");
}

#[test]
fn a_chain_of_twenty_thousand_terms_is_read_and_resolved() {
    let started = Instant::now();
    let g = build(&project("long", &[("Ledger.cs", csharp(20_000)), ("money.cpp", cpp(20_000))]));
    // (about a second in a release build; minutes, or a crash, before)
    assert!(started.elapsed() < Duration::from_secs(120), "took {:?}", started.elapsed());
    assert!(calls(&g, "ledger_total", "money_operator"));
    assert!(calls(&g, "money_total", "money_operator"));
}
