//! The search kernel against graphlore's golden contract
//! (`tests/fixtures/search_golden.json`): the terms `search.py`'s `_PyKernel`
//! gives, and its BM25F scores to the bit (`float.hex` there).

use std::path::PathBuf;

use std::collections::BTreeMap;

use graphlore_engine::search::{bm25f, file_fields, tokenize, Params, Postings, KERNEL_ABI};
use serde_json::Value;

fn golden() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("search_golden.json");
    serde_json::from_str(&std::fs::read_to_string(&path).expect("the golden file")).unwrap()
}

/// Python's `float.hex` of a normal number (`0x1.0c777bae0a5e5p+0`), read back.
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

#[test]
fn the_kernel_meets_the_golden_contract() {
    let g = golden();
    assert_eq!(g["kernel_abi"].as_u64(), Some(u64::from(KERNEL_ABI)));
    for case in g["tokenize"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        let want: Vec<String> =
            case["terms"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().into()).collect();
        assert_eq!(tokenize(text), want, "tokenize({text:?})");
    }
    let b = &g["bm25f"];
    let triple = |v: &Value| -> [i64; 3] {
        let a = v.as_array().unwrap();
        [a[0].as_i64().unwrap(), a[1].as_i64().unwrap(), a[2].as_i64().unwrap()]
    };
    let terms: Vec<(f64, Postings)> = b["terms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let postings = t[1]
                .as_object()
                .unwrap()
                .iter()
                .map(|(c, v)| (c.parse::<i64>().unwrap(), triple(v)))
                .collect();
            (t[0].as_f64().unwrap(), postings)
        })
        .collect();
    let lengths = b["lengths"].as_object().unwrap();
    let avg: Vec<f64> = b["avg"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    let params: Vec<f64> =
        b["params"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    let got = bm25f(
        &terms,
        |cid| triple(&lengths[&cid.to_string()]),
        [avg[0], avg[1], avg[2]],
        &Params::from_slice(&params).unwrap(),
    );
    let want = b["expected"].as_object().unwrap();
    assert_eq!(got.len(), want.len());
    for (cid, score, matched) in got {
        let w = &want[&cid.to_string()];
        let expected = from_hex(w[0].as_str().unwrap());
        assert_eq!(score.to_bits(), expected.to_bits(), "chunk {cid}: {score} != {expected}");
        assert_eq!(u64::from(matched), w[1].as_u64().unwrap(), "chunk {cid}");
    }
}

/// A chunk's terms with their counts in name, path and body, and its lengths.
type Counted = (BTreeMap<String, [u32; 3]>, [u32; 3]);

#[test]
fn a_files_terms_are_counted_as_python_counts_them() {
    let g = golden();
    let f = &g["file_fields"];
    let chunks: Vec<(String, String)> = f["chunks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c[0].as_str().unwrap().into(), c[1].as_str().unwrap().into()))
        .collect();
    let u = |v: &Value| v.as_u64().unwrap() as u32;
    let want: Vec<Counted> = f["expected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let fields = e[0]
                .as_object()
                .unwrap()
                .iter()
                .map(|(t, v)| (t.clone(), [u(&v[0]), u(&v[1]), u(&v[2])]))
                .collect();
            (fields, [u(&e[1][0]), u(&e[1][1]), u(&e[1][2])])
        })
        .collect();
    // Python's order of a chunk's terms is a set's: compared as maps
    let got: Vec<Counted> = file_fields(f["rel"].as_str().unwrap(), &chunks)
        .into_iter()
        .map(|(terms, lens)| (terms.into_iter().collect(), lens))
        .collect();
    assert_eq!(got, want);
}

#[test]
fn a_file_is_cut_into_chunks_as_python_cuts_it() {
    use graphlore_engine::search::chunk_file;
    let g = golden();
    for case in g["chunk_file"].as_array().unwrap() {
        let hex = case["src_hex"].as_str().unwrap();
        let src: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let u = |v: &Value| v.as_u64().unwrap() as u32;
        let spans: Vec<(u32, u32, u32, String)> = case["spans"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (u(&s[0]), u(&s[1]), u(&s[2]), s[3].as_str().unwrap().into()))
            .collect();
        let (got, used) = chunk_file(&src, &spans);
        let got: Vec<Value> = got
            .into_iter()
            .map(|c| {
                serde_json::json!([c.start, c.end, c.def_line, c.qualname, c.kind.as_str(), c.text])
            })
            .collect();
        let why = case["case"].as_str().unwrap();
        assert_eq!(Value::Array(got), case["chunks"], "{why}");
        assert_eq!(Value::Bool(used), case["spans_used"], "{why}");
    }
}
