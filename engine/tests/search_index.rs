//! The search store against graphlore's golden contract
//! (`tests/fixtures/search_golden.json`, `store`): the chunks `search.py`'s
//! `_PyStore` gives, its BM25F and overlay scores to the bit (`float.hex`),
//! and its related chunks to four places.

use std::path::PathBuf;

use graphlore_engine::search::Params;
use graphlore_engine::search_index::{Op, Outcome, Store};
use serde_json::{json, Value};

fn golden() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("search_golden.json");
    serde_json::from_str(&std::fs::read_to_string(&path).expect("the golden file")).unwrap()
}

/// Python's `float.hex` of a normal number, read back.
fn from_hex(s: &str) -> f64 {
    let (sign, s) = s.strip_prefix('-').map_or((1.0, s), |r| (-1.0, r));
    let s = s.strip_prefix("0x").expect("0x");
    let (mant, exp) = s.split_once('p').expect("p");
    let (int, frac) = mant.split_once('.').unwrap_or((mant, ""));
    let mut v = u64::from_str_radix(int, 16).unwrap() as f64;
    let mut scale = 1.0 / 16.0;
    for c in frac.chars() {
        v += c.to_digit(16).unwrap() as f64 * scale;
        scale /= 16.0;
    }
    sign * v * 2f64.powi(exp.parse::<i32>().unwrap())
}

fn hexes(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|x| from_hex(x.as_str().unwrap())).collect()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

#[test]
fn the_store_meets_the_golden_contract() {
    let g = golden();
    let s = &g["store"];
    let root = std::env::temp_dir().join(format!("graphlore-store-{}", std::process::id()));
    for (rel, text) in s["files"].as_object().unwrap() {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text.as_str().unwrap()).unwrap();
    }
    let spans_of = |rel: &str| -> Vec<(u32, u32, u32, String)> {
        s["spans"][rel]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| {
                let u = |v: &Value| v.as_u64().unwrap() as u32;
                (u(&x[0]), u(&x[1]), u(&x[2]), x[3].as_str().unwrap().into())
            })
            .collect()
    };
    let mut store = Store::new();
    let mut outcomes = Vec::new();
    for step in s["steps"].as_array().unwrap() {
        let kind = step[0].as_str().unwrap();
        let cap = step[2].as_u64().map_or(1000, |c| c as usize);
        let ops: Vec<Op> = match kind {
            "remove" => {
                let rel = step[1].as_str().unwrap();
                store.remove_file(rel);
                outcomes.push(json!(["remove", rel]));
                continue;
            }
            "skip" => vec![Op { rel: step[1].as_str().unwrap().into(), path: None, spans: vec![] }],
            _ => strings(&step[1])
                .into_iter()
                .map(|rel| Op { path: Some(root.join(&rel)), spans: spans_of(&rel), rel })
                .collect(),
        };
        let got: Vec<Value> = store
            .add_files(&ops, cap, false)
            .into_iter()
            .map(|o| match o {
                Outcome::Removed => json!(["removed", false, []]),
                Outcome::Unreadable => json!(["unreadable", false, []]),
                Outcome::Binary => json!(["binary", false, []]),
                Outcome::Capped => json!(["capped", false, []]),
                Outcome::Indexed { spans, chunks } => json!([
                    "indexed",
                    spans,
                    chunks
                        .iter()
                        .map(|(cid, c)| json!([
                            cid,
                            c.start,
                            c.end,
                            c.def_line,
                            c.qualname,
                            c.kind.as_str()
                        ]))
                        .collect::<Vec<_>>()
                ]),
            })
            .collect();
        outcomes.push(Value::Array(got));
    }
    std::fs::remove_dir_all(&root).ok();
    assert_eq!(Value::Array(outcomes), s["outcomes"]);
    assert_eq!(store.count() as u64, s["count"].as_u64().unwrap());

    for (cid, want) in s["terms"].as_object().unwrap() {
        let mut got: Vec<Value> = store
            .terms_of(cid.parse().unwrap())
            .into_iter()
            .map(|(t, tf)| json!([t, [tf[0], tf[1], tf[2]]]))
            .collect();
        got.sort_by_key(|v| v[0].as_str().unwrap().to_string());
        assert_eq!(Value::Array(got), *want, "chunk {cid}");
    }

    store.set_logs(hexes(&s["idf"]), hexes(&s["log_tf"]));
    let params: Vec<f64> =
        s["params"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    let p = Params::from_slice(&params).unwrap();
    for q in s["bm25f"].as_array().unwrap() {
        let got = store.bm25f(&strings(&q["terms"]), &p);
        let want = q["expected"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{}", q["terms"]);
        for ((cid, score, matched), w) in got.into_iter().zip(want) {
            assert_eq!(u64::from(cid), w[0].as_u64().unwrap(), "{}", q["terms"]);
            assert_eq!(
                score.to_bits(),
                from_hex(w[1].as_str().unwrap()).to_bits(),
                "{}",
                q["terms"]
            );
            assert_eq!(u64::from(matched), w[2].as_u64().unwrap());
        }
    }
    for r in s["related"].as_array().unwrap() {
        let cid = r["cid"].as_u64().unwrap() as u32;
        let got: Vec<Value> = store
            .related(cid, 5, 32, 200, true)
            .into_iter()
            .map(|(o, sc)| json!([o, round4(sc)]))
            .collect();
        assert_eq!(Value::Array(got), r["expected"], "related to {cid}");
    }

    let ov = &s["overlay"];
    let entries: Vec<(u32, String)> = ov["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e[0].as_u64().unwrap() as u32, e[1].as_str().unwrap().into()))
        .collect();
    let (keys, _max_df) = store.set_overlay(&entries);
    assert_eq!(keys as u64, ov["keys"].as_u64().unwrap());
    store.set_overlay_logs(hexes(&ov["idf"]));
    for q in ov["scores"].as_array().unwrap() {
        let got = store.overlay_scores(&strings(&q["terms"]), params[0]);
        let want = q["expected"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{}", q["terms"]);
        for ((key, score), w) in got.into_iter().zip(want) {
            assert_eq!(u64::from(key), w[0].as_u64().unwrap());
            assert_eq!(
                score.to_bits(),
                from_hex(w[1].as_str().unwrap()).to_bits(),
                "{}",
                q["terms"]
            );
        }
    }
}
