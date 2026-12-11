//! The term statistics of graphlore's built-in code search (`search.py`'s
//! `_PyStore`): each chunk's terms, the postings of each term, the chunks'
//! lengths, and the overlay the graph adds (a node's docstring and the names of
//! what it calls and what calls it). Held here in flat arrays instead of
//! millions of Python dictionaries; `CodeIndex` keeps the rest (the walk, which
//! files are read, the chunks' spans, the dense tier, the reranking).
//!
//! The contract is `_PyStore`'s, and `tests/fixtures/search_golden.json`
//! (`store`) holds both to it: the same chunks and terms, BM25F and overlay
//! scores to the bit, related chunks in the same order. Every logarithm stays
//! with the Python caller, which hands over its tables (`set_logs`): an idf per
//! document frequency and `1 + log(tf)` per term frequency.
//!
//! Chunk ids are given in the order files are added, as `_PyStore` gives them,
//! and never reused; a term's postings are kept in chunk order, which is the
//! order `_PyStore`'s dictionaries iterate in.

use std::collections::HashMap;
use std::path::PathBuf;

use foldhash::fast::RandomState;
use rayon::prelude::*;

use crate::search::{chunk_file, term_score, tokenize, FileChunk, Params};

type Map<K, V> = HashMap<K, V, RandomState>;

/// One step of a refresh, in the order `CodeIndex.refresh` takes them: the
/// file's chunks are removed, then, when `path` is given, it is read and
/// indexed again with `spans` (`(region_start, end, def_line, qualname)`).
pub struct Op {
    pub rel: String,
    pub path: Option<PathBuf>,
    pub spans: Vec<(u32, u32, u32, String)>,
}

/// What became of one `Op`, as `CodeIndex._add` names it.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Removed only (the caller skipped the file).
    Removed,
    Unreadable,
    Binary,
    /// The index already holds the most chunks it may.
    Capped,
    /// Indexed: whether the spans were used, and its chunks with their ids
    /// (`text` only when it was asked for).
    Indexed {
        spans: bool,
        chunks: Vec<(u32, FileChunk)>,
    },
}

/// A file read, chunked and counted, ready to be added.
enum Prepared {
    Removed,
    Unreadable,
    Binary,
    Ready { spans: bool, chunks: Vec<FileChunk>, fields: Vec<crate::search::Fields> },
}

/// `capped`: the file cannot be added (the index is full and nothing before
/// it frees a chunk), so it is only read for what it would be skipped as.
fn prepare(op: &Op, capped: bool) -> Prepared {
    let Some(path) = &op.path else { return Prepared::Removed };
    let Ok(src) = std::fs::read(path) else { return Prepared::Unreadable };
    if src[..src.len().min(2048)].contains(&0) {
        return Prepared::Binary;
    }
    if capped {
        return Prepared::Ready { spans: false, chunks: Vec::new(), fields: Vec::new() };
    }
    let (chunks, spans) = chunk_file(&src, &op.spans);
    let pairs: Vec<(String, String)> =
        chunks.iter().map(|c| (c.qualname.clone(), c.text.clone())).collect();
    let fields = crate::search::file_fields(&op.rel, &pairs);
    Prepared::Ready { spans, chunks, fields }
}

/// The overlay: BM25 documents keyed by a (file, line) the caller numbers.
#[derive(Default)]
struct Overlay {
    term_ids: Map<Box<str>, u32>,
    /// by term id: (key, tf), keys in the order first met
    postings: Vec<Vec<(u32, u32)>>,
    /// per key the caller gave: its length, 0 for a key with no term
    lengths: Vec<u32>,
    keys: usize,
    avg: f64,
    idf: Vec<f64>,
}

#[derive(Default)]
pub struct Store {
    term_ids: Map<Box<str>, u32>,
    terms: Vec<Box<str>>,
    postings: Vec<Vec<(u32, [u32; 3])>>,
    /// by chunk id: its terms in the order first met (name, path, body)
    fwd: Vec<Vec<(u32, [u32; 3])>>,
    lengths: Vec<[u32; 3]>,
    /// by chunk id: (file, start line, end line), the order `_order` sorts by
    order: Vec<(u32, u32, u32)>,
    alive: Vec<bool>,
    file_ids: Map<Box<str>, u32>,
    files: Vec<Box<str>>,
    file_cids: Vec<Vec<u32>>,
    totals: [i64; 3],
    count: usize,
    idf: Vec<f64>,
    log_tf: Vec<f64>,
    overlay: Overlay,
}

/// Python's `sum()` of floats: from 3.12 the compensated sum (Neumaier) CPython
/// computes, before that one addition after another.
fn py_sum(xs: impl Iterator<Item = f64>, compensated: bool) -> f64 {
    let mut s = 0.0_f64;
    let mut c = 0.0_f64;
    for x in xs {
        if compensated {
            let t = s + x;
            if s.abs() >= x.abs() {
                c += (s - t) + x;
            } else {
                c += (x - t) + s;
            }
            s = t;
        } else {
            s += x;
        }
    }
    if compensated && c != 0.0 && c.is_finite() {
        s += c;
    }
    s
}

impl Store {
    pub fn new() -> Self {
        Store::default()
    }

    /// How many chunks the index holds (`len(self.chunks)`).
    pub fn count(&self) -> usize {
        self.count
    }

    fn file_id(&mut self, rel: &str) -> u32 {
        if let Some(&id) = self.file_ids.get(rel) {
            return id;
        }
        let id = self.files.len() as u32;
        self.file_ids.insert(rel.into(), id);
        self.files.push(rel.into());
        self.file_cids.push(Vec::new());
        id
    }

    fn term_id(&mut self, term: String) -> u32 {
        if let Some(&id) = self.term_ids.get(term.as_str()) {
            return id;
        }
        let id = self.terms.len() as u32;
        let term: Box<str> = term.into();
        self.term_ids.insert(term.clone(), id);
        self.terms.push(term);
        self.postings.push(Vec::new());
        id
    }

    /// `_PyStore.remove_file`: the file's chunks leave the index.
    pub fn remove_file(&mut self, rel: &str) {
        let Some(&fid) = self.file_ids.get(rel) else { return };
        let cids = std::mem::take(&mut self.file_cids[fid as usize]);
        if cids.is_empty() {
            return;
        }
        let mut gone: Map<u32, Vec<u32>> = Map::default();
        for &cid in &cids {
            let c = cid as usize;
            for &(t, _) in &self.fwd[c] {
                gone.entry(t).or_default().push(cid);
            }
            self.fwd[c] = Vec::new();
            let [ln, lp, lb] = self.lengths[c];
            self.totals[0] -= i64::from(ln);
            self.totals[1] -= i64::from(lp);
            self.totals[2] -= i64::from(lb);
            self.alive[c] = false;
            self.count -= 1;
        }
        for (t, mut out) in gone {
            out.sort_unstable();
            let list = &mut self.postings[t as usize];
            list.retain(|(cid, _)| out.binary_search(cid).is_err());
        }
    }

    fn insert(
        &mut self,
        rel: &str,
        chunks: &[FileChunk],
        fields: Vec<crate::search::Fields>,
    ) -> Vec<u32> {
        let fid = self.file_id(rel);
        let mut cids = Vec::with_capacity(chunks.len());
        for (chunk, (terms, lens)) in chunks.iter().zip(fields) {
            let cid = self.alive.len() as u32;
            let mut fwd = Vec::with_capacity(terms.len());
            for (term, tf) in terms {
                let t = self.term_id(term);
                self.postings[t as usize].push((cid, tf));
                fwd.push((t, tf));
            }
            self.fwd.push(fwd);
            self.lengths.push(lens);
            self.totals[0] += i64::from(lens[0]);
            self.totals[1] += i64::from(lens[1]);
            self.totals[2] += i64::from(lens[2]);
            self.order.push((fid, chunk.start, chunk.end));
            self.alive.push(true);
            self.count += 1;
            cids.push(cid);
        }
        self.file_cids[fid as usize] = cids.clone();
        cids
    }

    /// `_PyStore.add_files`: each step in order (remove, then read and add),
    /// a file not added once the index holds `cap` chunks. The files are read,
    /// cut and counted in parallel first; ids are given in the order of `ops`.
    /// A file the cap leaves out for certain is not cut (`_add_batch`'s rule).
    /// `texts`: keep each chunk's indexed text in the outcome.
    pub fn add_files(&mut self, ops: &[Op], cap: usize, texts: bool) -> Vec<Outcome> {
        let full_at_start = self.count >= cap;
        let mut may_free = false;
        let capped: Vec<bool> = ops
            .iter()
            .map(|op| {
                may_free = may_free
                    || self
                        .file_ids
                        .get(op.rel.as_str())
                        .is_some_and(|&f| !self.file_cids[f as usize].is_empty());
                full_at_start && !may_free
            })
            .collect();
        let prepared: Vec<Prepared> =
            ops.par_iter().zip(&capped).map(|(op, &capped)| prepare(op, capped)).collect();
        let mut out = Vec::with_capacity(ops.len());
        for (op, prep) in ops.iter().zip(prepared) {
            self.remove_file(&op.rel);
            out.push(match prep {
                Prepared::Removed => Outcome::Removed,
                Prepared::Unreadable => Outcome::Unreadable,
                Prepared::Binary => Outcome::Binary,
                Prepared::Ready { .. } if self.count >= cap => Outcome::Capped,
                Prepared::Ready { spans, mut chunks, fields } => {
                    let cids = self.insert(&op.rel, &chunks, fields);
                    if !texts {
                        for c in &mut chunks {
                            c.text = String::new();
                        }
                    }
                    Outcome::Indexed { spans, chunks: cids.into_iter().zip(chunks).collect() }
                }
            });
        }
        out
    }

    /// What the caller's log tables must cover: (chunks, the largest document
    /// frequency, the largest body term frequency).
    pub fn log_needs(&self) -> (usize, usize, u32) {
        let max_df = self.postings.iter().map(Vec::len).max().unwrap_or(0);
        let max_tf = self.fwd.iter().flat_map(|f| f.iter().map(|(_, tf)| tf[2])).max().unwrap_or(0);
        (self.count, max_df, max_tf)
    }

    /// `idf[df]` is `_idf(len(chunks), df)`; `log_tf[tf]` is `1 + log(tf)`.
    pub fn set_logs(&mut self, idf: Vec<f64>, log_tf: Vec<f64>) {
        self.idf = idf;
        self.log_tf = log_tf;
    }

    /// `_PyStore.avg`: each field's mean length, at least 1.
    pub fn avg(&self) -> [f64; 3] {
        let n = self.count.max(1) as f64;
        self.totals.map(|t| (t as f64 / n).max(1.0))
    }

    pub fn df(&self, term: &str) -> usize {
        self.term_ids.get(term).map_or(0, |&t| self.postings[t as usize].len())
    }

    pub fn has_term(&self, term: &str) -> bool {
        self.df(term) > 0
    }

    /// A chunk's terms and their (name, path, body) counts, in the order kept.
    pub fn terms_of(&self, cid: u32) -> Vec<(&str, [u32; 3])> {
        self.fwd
            .get(cid as usize)
            .map(|f| f.iter().map(|&(t, tf)| (&*self.terms[t as usize], tf)).collect())
            .unwrap_or_default()
    }

    /// `_PyStore.bm25f`: the query's terms in order (those the index lacks
    /// left out), each chunk's score summed over them and the terms it matched,
    /// in the order a chunk is first met.
    pub fn bm25f(&self, terms: &[String], p: &Params) -> Vec<(u32, f64, u32)> {
        let avg = self.avg();
        let mut at: Map<u32, usize> = Map::default();
        let mut out: Vec<(u32, f64, u32)> = Vec::new();
        for term in terms {
            let Some(&t) = self.term_ids.get(term.as_str()) else { continue };
            let list = &self.postings[t as usize];
            if list.is_empty() {
                continue;
            }
            let idf = self.idf[list.len()];
            for &(cid, tf) in list {
                let len = self.lengths[cid as usize];
                let s = term_score(idf, tf.map(i64::from), len.map(i64::from), avg, p);
                match at.get(&cid) {
                    Some(&i) => {
                        out[i].1 += s;
                        out[i].2 += 1;
                    }
                    None => {
                        at.insert(cid, out.len());
                        out.push((cid, s, 1));
                    }
                }
            }
        }
        out
    }

    /// `_PyStore._tfidf`: the body's terms, `(1 + log tf) * idf`, in the order kept.
    fn tfidf(&self, cid: u32) -> Vec<(u32, f64)> {
        self.fwd[cid as usize]
            .iter()
            .filter(|(_, tf)| tf[2] != 0)
            .map(|&(t, tf)| {
                (t, self.log_tf[tf[2] as usize] * self.idf[self.postings[t as usize].len()])
            })
            .collect()
    }

    fn order_key(&self, cid: u32) -> (&str, u32, u32) {
        let (f, s, e) = self.order[cid as usize];
        (&self.files[f as usize], s, e)
    }

    /// `_PyStore.related`: the chunks most like `cid` by the cosine of their
    /// body's tf-idf, best first, never one overlapping it in its own file:
    /// the `heavy` heaviest terms find `candidates` chunks, which are scored.
    /// `compensated`: Python's `sum()` is the compensated one (3.12 on).
    pub fn related(
        &self,
        cid: u32,
        top_k: usize,
        heavy: usize,
        candidates: usize,
        compensated: bool,
    ) -> Vec<(u32, f64)> {
        if !self.alive.get(cid as usize).copied().unwrap_or(false) {
            return Vec::new();
        }
        let vec = self.tfidf(cid);
        if vec.is_empty() {
            return Vec::new();
        }
        let norm = py_sum(vec.iter().map(|(_, w)| w * w), compensated).sqrt();
        let mut by_weight: Vec<&(u32, f64)> = vec.iter().collect();
        by_weight.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| self.terms[a.0 as usize].cmp(&self.terms[b.0 as usize]))
        });
        let mut at: Map<u32, usize> = Map::default();
        let mut partial: Vec<(u32, f64)> = Vec::new();
        for &&(t, w) in by_weight.iter().take(heavy) {
            for &(other, _) in &self.postings[t as usize] {
                if other == cid {
                    continue;
                }
                match at.get(&other) {
                    Some(&i) => partial[i].1 += w,
                    None => {
                        at.insert(other, partial.len());
                        partial.push((other, w));
                    }
                }
            }
        }
        partial.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| self.order_key(a.0).cmp(&self.order_key(b.0)))
        });
        let (mf, ms, me) = self.order[cid as usize];
        let mut scored: Vec<(f64, u32)> = Vec::new();
        for &(other, _) in partial.iter().take(candidates) {
            let (f, s, e) = self.order[other as usize];
            if f == mf && s <= me && e >= ms {
                continue; // overlaps the chunk in its own file
            }
            let ov = self.tfidf(other);
            let onorm = py_sum(ov.iter().map(|(_, w)| w * w), compensated).sqrt();
            if onorm == 0.0 {
                continue;
            }
            let theirs: Map<u32, f64> = ov.into_iter().collect();
            let dot =
                py_sum(vec.iter().filter_map(|(t, w)| theirs.get(t).map(|o| w * o)), compensated);
            scored.push(((dot / (norm * onorm)).min(1.0), other));
        }
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| self.order_key(a.1).cmp(&self.order_key(b.1)))
        });
        scored.into_iter().take(top_k).map(|(s, o)| (o, s)).collect()
    }

    /// `_PyStore.set_overlay`: `(key, text)` per node, keys numbered by the
    /// caller (several nodes may share one). Returns (keys with a term, the
    /// largest document frequency), what the overlay's idf table must cover.
    pub fn set_overlay(&mut self, entries: &[(u32, String)]) -> (usize, usize) {
        let tokens: Vec<Vec<String>> = entries.par_iter().map(|(_, text)| tokenize(text)).collect();
        let mut ov = Overlay::default();
        let keys = entries.iter().map(|(k, _)| *k as usize + 1).max().unwrap_or(0);
        ov.lengths = vec![0; keys];
        // a key with several documents (its docstring, its callees, its callers)
        // adds to its postings again: where each of its terms stands is kept
        let mut entries_of = vec![0u32; keys];
        for (k, text) in entries {
            if !text.is_empty() {
                entries_of[*k as usize] += 1;
            }
        }
        let mut where_in: Map<(u32, u32), usize> = Map::default();
        for ((key, _), terms) in entries.iter().zip(tokens) {
            if terms.is_empty() {
                continue;
            }
            let k = *key as usize;
            if ov.lengths[k] == 0 {
                ov.keys += 1;
            }
            ov.lengths[k] += terms.len() as u32;
            let mut counted: Vec<(String, u32)> = Vec::new();
            let mut at: Map<&str, usize> = Map::default();
            for t in &terms {
                match at.get(t.as_str()) {
                    Some(&i) => counted[i].1 += 1,
                    None => {
                        at.insert(t.as_str(), counted.len());
                        counted.push((t.clone(), 1));
                    }
                }
            }
            let repeats = entries_of[k] > 1;
            for (t, c) in counted {
                let next = ov.postings.len() as u32;
                let tid = *ov.term_ids.entry(t.into()).or_insert(next);
                if tid == next {
                    ov.postings.push(Vec::new());
                }
                let list = &mut ov.postings[tid as usize];
                if !repeats {
                    // the key's only document: the term is new to it
                    list.push((*key, c));
                    continue;
                }
                let slot = where_in.entry((tid, *key)).or_insert(list.len());
                if *slot == list.len() {
                    list.push((*key, c));
                } else {
                    list[*slot].1 += c;
                }
            }
        }
        let total: u64 = ov.lengths.iter().map(|&l| u64::from(l)).sum();
        ov.avg = (total as f64 / ov.keys.max(1) as f64).max(1.0);
        let max_df = ov.postings.iter().map(Vec::len).max().unwrap_or(0);
        let keys = ov.keys;
        self.overlay = ov;
        (keys, max_df)
    }

    /// `idf[df]` is `_idf(keys with a term, df)` for the overlay.
    pub fn set_overlay_logs(&mut self, idf: Vec<f64>) {
        self.overlay.idf = idf;
    }

    /// `_overlay_scores`: per key, summed over the query's terms in order, in
    /// the order a key is first met.
    pub fn overlay_scores(&self, terms: &[String], k1: f64) -> Vec<(u32, f64)> {
        let ov = &self.overlay;
        let mut at: Map<u32, usize> = Map::default();
        let mut out: Vec<(u32, f64)> = Vec::new();
        for term in terms {
            let Some(&tid) = ov.term_ids.get(term.as_str()) else { continue };
            let list = &ov.postings[tid as usize];
            if list.is_empty() {
                continue;
            }
            let idf = ov.idf[list.len()];
            for &(key, tf) in list {
                let norm = f64::from(tf)
                    / ((1.0 - 0.5) + 0.5 * f64::from(ov.lengths[key as usize]) / ov.avg);
                let s = idf * norm / (k1 + norm);
                match at.get(&key) {
                    Some(&i) => out[i].1 += s,
                    None => {
                        at.insert(key, out.len());
                        out.push((key, s));
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_as_python_does() {
        let xs = [1e16, 1.0, -1e16];
        assert_eq!(py_sum(xs.into_iter(), false), 0.0);
        assert_eq!(py_sum(xs.into_iter(), true), 1.0);
        assert_eq!(py_sum([0.1, 0.2, 0.3].into_iter(), true), 0.6);
    }
}
