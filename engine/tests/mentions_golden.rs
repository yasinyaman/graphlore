//! The identifier mentions of a file against graphlore's golden contract
//! (`tests/fixtures/mention_golden.json`): per sample, what
//! `review._file_mentions` counts, which `review._count_mentions` reads from
//! `count_mentions` in its place.

use std::collections::HashSet;
use std::path::PathBuf;

use graphlore_engine::mentions::{count_mentions, file_mentions, Counts, Mentions, Tally};
use serde_json::Value;

fn golden() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("mention_golden.json");
    serde_json::from_str(&std::fs::read_to_string(&path).expect("the golden file")).unwrap()
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn counts(v: &Value) -> Counts {
    v.as_array()
        .unwrap()
        .iter()
        .map(|p| (p[0].as_str().unwrap().to_string(), p[1].as_u64().unwrap() as u32))
        .collect()
}

fn want(case: &Value) -> Option<(Counts, Counts)> {
    let m = &case["mentions"];
    (!m.is_null()).then(|| (counts(&m[0]), counts(&m[1])))
}

#[test]
fn the_mentions_meet_the_golden_contract() {
    let g = golden();
    let names: HashSet<String> =
        g["names"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
    let cases = g["cases"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let src = hex(case["hex"].as_str().unwrap());
        assert_eq!(file_mentions(&src, &names), want(case), "{}", case["title"]);
    }
}

#[test]
fn files_are_merged_in_their_order_and_the_count_stops_at_the_cap() {
    let g = golden();
    let names: HashSet<String> =
        g["names"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
    let dir = std::env::temp_dir().join(format!("mentions-golden-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cases = g["cases"].as_array().unwrap();
    let mut paths = vec![dir.join("missing.txt")];
    for (i, case) in cases.iter().enumerate() {
        let path = dir.join(format!("{i}.txt"));
        std::fs::write(&path, hex(case["hex"].as_str().unwrap())).unwrap();
        paths.push(path);
    }
    for cap in [usize::MAX, 3] {
        // what review._count_mentions does with the answers file by file
        let mut ids: Tally = Vec::new();
        let mut attrs: Tally = Vec::new();
        let (mut scanned, mut capped) = (0u32, false);
        for (index, case) in cases.iter().enumerate() {
            let Some((i, a)) = want(case) else { continue };
            if scanned as usize >= cap {
                capped = true;
                break;
            }
            scanned += 1;
            for (into, counts) in [(&mut ids, i), (&mut attrs, a)] {
                for (name, n) in counts {
                    match into.iter_mut().find(|(have, _)| *have == name) {
                        Some((_, files)) => files.push((index as u32 + 1, n)),
                        None => into.push((name, vec![(index as u32 + 1, n)])),
                    }
                }
            }
        }
        let got = count_mentions(&paths, &names, cap);
        assert_eq!(
            got,
            Mentions { identifiers: ids, attributes: attrs, scanned, capped },
            "cap {cap}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
