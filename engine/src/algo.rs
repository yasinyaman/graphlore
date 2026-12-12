//! The graph algorithms of graphlore's `algorithms.py` that walk the edges
//! many times (PageRank, betweenness, dominators), over nodes numbered `0..n`.
//!
//! Each is a port of its Python twin, operation for operation: the same visit
//! order, the same ties, and the floating-point sums in the same order, so
//! that what the native and the Python code give is equal bit for bit (a test
//! of `tests/test_engine.py` holds them together on random graphs). The Python
//! side numbers the nodes, calls these, and names the answer again; anything
//! that needs the ids themselves (the hash order of sampled sources) stays
//! there.
//!
//! Numbering the nodes is itself a pass over every edge in Python, as costly
//! as an algorithm that makes one: strongly connected components and the cut
//! structure were ported and measured no faster on vscode's 2.4 million
//! edges (5.2 s against 3.4 s, 6.3 s against 6.2 s), and stay in Python.

use rayon::prelude::*;

/// PageRank over `out` (an edge `u -> v` hands rank from `u` to `v`; one
/// written twice counts twice). A node with no edge out spreads its rank over
/// every node. `algorithms.pagerank`.
pub fn pagerank(out: &[Vec<u32>], damping: f64, tol: f64, max_iter: usize) -> Vec<f64> {
    let n = out.len();
    if n == 0 {
        return Vec::new();
    }
    let nf = n as f64;
    let mut rank = vec![1.0 / nf; n];
    let mut nxt = vec![0.0; n];
    for _ in 0..max_iter {
        nxt.iter_mut().for_each(|x| *x = 0.0);
        let mut dangling = 0.0;
        for (i, outs) in out.iter().enumerate() {
            if outs.is_empty() {
                dangling += rank[i];
            } else {
                let share = rank[i] / outs.len() as f64;
                for &j in outs {
                    nxt[j as usize] += share;
                }
            }
        }
        let base = (1.0 - damping) / nf + damping * dangling / nf;
        let mut diff = 0.0;
        for (x, r) in nxt.iter_mut().zip(&rank) {
            *x = base + damping * *x;
            diff += (*x - r).abs();
        }
        std::mem::swap(&mut rank, &mut nxt);
        if diff < tol {
            break;
        }
    }
    rank
}

/// The largest path count that converts to a float exactly: beyond it the
/// Python twin divides integers of any size, which a float division here would
/// not match.
const EXACT_COUNT: u64 = 1 << 53;

/// One source's part of Brandes' betweenness: the nodes it reached, each
/// with what it adds to that node's score. None when a path count passes
/// [`EXACT_COUNT`].
fn brandes_from(out: &[Vec<u32>], s: usize) -> Option<Vec<(u32, f64)>> {
    let n = out.len();
    let mut stack: Vec<u32> = Vec::new();
    let mut preds: Vec<Vec<u32>> = vec![Vec::new(); n];
    let mut sigma = vec![0u64; n];
    let mut dist = vec![-1i64; n];
    sigma[s] = 1;
    dist[s] = 0;
    let mut queue = std::collections::VecDeque::from([s as u32]);
    while let Some(v) = queue.pop_front() {
        stack.push(v);
        let v = v as usize;
        for &w in &out[v] {
            let wi = w as usize;
            if dist[wi] < 0 {
                dist[wi] = dist[v] + 1;
                queue.push_back(w);
            }
            if dist[wi] == dist[v] + 1 {
                sigma[wi] = sigma[wi].checked_add(sigma[v]).filter(|c| *c <= EXACT_COUNT)?;
                preds[wi].push(v as u32);
            }
        }
    }
    let mut delta = vec![0.0f64; n];
    let mut gained = Vec::with_capacity(stack.len());
    while let Some(w) = stack.pop() {
        let wi = w as usize;
        for &v in &preds[wi] {
            let vi = v as usize;
            delta[vi] += sigma[vi] as f64 / sigma[wi] as f64 * (1.0 + delta[wi]);
        }
        if wi != s {
            gained.push((w, delta[wi]));
        }
    }
    Some(gained)
}

/// Brandes' betweenness along the directed edges of `out` (no self-edges),
/// the paths counted from `sources`, not yet scaled; `algorithms.betweenness`
/// picks the sources and scales. None when a node has more than 2^53 shortest
/// paths from one source.
///
/// The sources are walked in parallel, a block at a time, and their parts are
/// added in the order of `sources`: each score is the same sum, in the same
/// order, as the one-at-a-time walk makes.
pub fn betweenness(out: &[Vec<u32>], sources: &[u32]) -> Option<Vec<f64>> {
    let mut score = vec![0.0f64; out.len()];
    let block = rayon::current_num_threads().max(1) * 4;
    for chunk in sources.chunks(block) {
        let parts: Vec<Option<Vec<(u32, f64)>>> =
            chunk.par_iter().map(|&s| brandes_from(out, s as usize)).collect();
        for part in parts {
            for (w, d) in part? {
                score[w as usize] += d;
            }
        }
    }
    Some(score)
}

/// The immediate dominator of every node reachable from `root` along `succ`,
/// in the order the Python twin first sets it (the root first, mapped to
/// itself). Cooper, Harvey and Kennedy on the reverse postorder of a
/// depth-first walk; `algorithms.dominators`.
pub fn dominators(root: u32, succ: &[Vec<u32>]) -> Vec<(u32, u32)> {
    const NONE: u32 = u32::MAX;
    let n = succ.len();
    let mut order: Vec<u32> = Vec::new();
    let mut seen = vec![false; n];
    seen[root as usize] = true;
    let mut stack: Vec<(u32, usize)> = vec![(root, 0)];
    while let Some((node, k)) = stack.pop() {
        let kids = &succ[node as usize];
        if k < kids.len() {
            stack.push((node, k + 1));
            let nxt = kids[k];
            if !seen[nxt as usize] {
                seen[nxt as usize] = true;
                stack.push((nxt, 0));
            }
        } else {
            order.push(node);
        }
    }
    order.reverse();
    let mut rpo = vec![NONE; n];
    for (i, &v) in order.iter().enumerate() {
        rpo[v as usize] = i as u32;
    }
    let mut preds: Vec<Vec<u32>> = vec![Vec::new(); n];
    for &u in &order {
        for &v in &succ[u as usize] {
            if rpo[v as usize] != NONE && u != v {
                preds[v as usize].push(u);
            }
        }
    }
    let mut idom = vec![NONE; n];
    idom[root as usize] = root;
    let mut first_set: Vec<(u32, u32)> = vec![(root, root)];
    let meet = |idom: &[u32], mut a: u32, mut b: u32| {
        while a != b {
            while rpo[a as usize] > rpo[b as usize] {
                a = idom[a as usize];
            }
            while rpo[b as usize] > rpo[a as usize] {
                b = idom[b as usize];
            }
        }
        a
    };
    let mut changed = true;
    while changed {
        changed = false;
        for &v in &order[1..] {
            let mut done = preds[v as usize].iter().copied().filter(|p| idom[*p as usize] != NONE);
            let Some(mut new) = done.next() else {
                continue;
            };
            for p in done {
                new = meet(&idom, p, new);
            }
            if idom[v as usize] != new {
                if idom[v as usize] == NONE {
                    first_set.push((v, NONE));
                }
                idom[v as usize] = new;
                changed = true;
            }
        }
    }
    for entry in &mut first_set {
        entry.1 = idom[entry.0 as usize];
    }
    first_set
}
