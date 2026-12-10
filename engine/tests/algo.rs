//! The graph algorithms of `src/algo.rs` on small graphs whose answers are
//! known by hand. That they equal `algorithms.py` bit for bit is held by
//! `tests/test_engine.py` on random graphs.

use graphlore_engine::algo;

#[test]
fn pagerank_of_a_two_cycle_and_a_sink() {
    // 0 <-> 1, and 2 with no edge out spreads its rank over every node
    let ranks = algo::pagerank(&[vec![1], vec![0], vec![]], 0.85, 1e-10, 200);
    assert!((ranks.iter().sum::<f64>() - 1.0).abs() < 1e-9);
    assert_eq!(ranks[0], ranks[1]);
    assert!(ranks[2] < ranks[0]);
    assert!(algo::pagerank(&[], 0.85, 1e-10, 200).is_empty());
}

#[test]
fn betweenness_counts_the_paths_through_a_node() {
    // a chain 0 -> 1 -> 2: only 1 is between two others
    let chain = [vec![1], vec![2], vec![]];
    assert_eq!(algo::betweenness(&chain, &[0, 1, 2]), Some(vec![0.0, 1.0, 0.0]));
    // a diamond 0 -> {1, 2} -> 3: each middle node carries half the one path pair
    let diamond = [vec![1, 2], vec![3], vec![3], vec![]];
    assert_eq!(algo::betweenness(&diamond, &[0, 1, 2, 3]), Some(vec![0.0, 0.5, 0.5, 0.0]));
}

#[test]
fn betweenness_gives_up_past_exact_path_counts() {
    // 60 diamonds in a row: 2^60 shortest paths, more than a float holds exactly
    let mut out: Vec<Vec<u32>> = Vec::new();
    for i in 0..60u32 {
        let s = 3 * i;
        out.push(vec![s + 1, s + 2]);
        out.push(vec![s + 3]);
        out.push(vec![s + 3]);
    }
    out.push(vec![]);
    assert_eq!(algo::betweenness(&out, &[0]), None);
    assert!(algo::betweenness(&out, &[out.len() as u32 - 1]).is_some());
}

#[test]
fn dominators_of_a_diamond_and_a_loop() {
    // 0 -> {1, 2} -> 3 -> 4 -> 3: 3 is reached past either side, so 0 dominates it
    let succ = [vec![1, 2], vec![3], vec![3], vec![4], vec![3], vec![0]];
    let idom = algo::dominators(0, &succ);
    let mut sorted = idom.clone();
    sorted.sort();
    assert_eq!(sorted, vec![(0, 0), (1, 0), (2, 0), (3, 0), (4, 3)]); // 5 is not reached
    assert_eq!(idom[0], (0, 0));
}
