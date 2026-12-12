//! The fingerprints of function bodies against graphlore's golden contract
//! (`tests/fixtures/body_golden.json`): per sample, the `[def line, digest,
//! body lines]` a file's hub lists under `bodies`, which
//! `review._body_fingerprints` reads in place of the file.

use std::path::PathBuf;

use graphlore_engine::{bodies::MIN_TOKENS, body_fingerprints};
use serde_json::Value;

fn golden() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("body_golden.json");
    serde_json::from_str(&std::fs::read_to_string(&path).expect("the golden file")).unwrap()
}

#[test]
fn the_bodies_meet_the_golden_contract() {
    let g = golden();
    assert_eq!(g["min_tokens"].as_u64(), Some(MIN_TOKENS as u64));
    let cases = g["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let rel = case["rel"].as_str().unwrap();
        let src = case["source"].as_str().unwrap();
        let want: Vec<(u32, String, u32)> = case["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| {
                let b = b.as_array().unwrap();
                (
                    b[0].as_u64().unwrap() as u32,
                    b[1].as_str().unwrap().to_string(),
                    b[2].as_u64().unwrap() as u32,
                )
            })
            .collect();
        assert_eq!(body_fingerprints(src.as_bytes(), rel), want, "{rel}");
    }
}
