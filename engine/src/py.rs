//! The Python module `graphlore_engine._native`. Builds release the GIL.

use std::path::PathBuf;
use std::time::Duration;

use pyo3::exceptions::{PyKeyError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::BuildOptions;

/// Build a graph. Returns the report as a JSON string.
#[pyfunction]
#[pyo3(signature = (root, out=None, commit=None, documents=true, out_dir_name="graphlore-out",
                    max_file_bytes=crate::DEFAULT_MAX_FILE_BYTES, parse_timeout_ms=10_000,
                    threads=None, incremental=false, unresolved=None, read_vendor=false,
                    resolution=None))]
#[allow(clippy::too_many_arguments)]
fn build(
    py: Python<'_>,
    root: PathBuf,
    out: Option<PathBuf>,
    commit: Option<String>,
    documents: bool,
    out_dir_name: &str,
    max_file_bytes: u64,
    parse_timeout_ms: u64,
    threads: Option<usize>,
    incremental: bool,
    unresolved: Option<PathBuf>,
    read_vendor: bool,
    resolution: Option<f64>,
) -> PyResult<String> {
    let opts = BuildOptions {
        root,
        out,
        commit,
        documents,
        out_dir_name: out_dir_name.to_string(),
        max_file_bytes,
        parse_timeout: (parse_timeout_ms > 0).then(|| Duration::from_millis(parse_timeout_ms)),
        threads,
        incremental,
        unresolved,
        read_vendor,
        resolution,
    };
    let report = py.detach(|| crate::build(&opts)).map_err(PyRuntimeError::new_err)?;
    serde_json::to_string(&report).map_err(|e| PyRuntimeError::new_err(e.to_string()))
}

/// Detect the communities of a graph.json again and rewrite it. Returns the
/// community report as a JSON string.
#[pyfunction]
#[pyo3(signature = (graph, resolution=None))]
fn cluster(py: Python<'_>, graph: PathBuf, resolution: Option<f64>) -> PyResult<String> {
    let report =
        py.detach(|| crate::cluster(&graph, resolution)).map_err(PyRuntimeError::new_err)?;
    serde_json::to_string(&report).map_err(|e| PyRuntimeError::new_err(e.to_string()))
}

/// `(region_start, end_line, def_line, qualname)` per definition of one file.
#[pyfunction]
fn file_spans(py: Python<'_>, src: &[u8], rel: &str) -> Vec<(u32, u32, u32, String)> {
    let src = src.to_vec();
    py.detach(|| crate::file_spans(&src, rel))
}

/// `file_spans` without reading the rest of the file's facts.
#[pyfunction]
fn definition_spans(py: Python<'_>, src: &[u8], rel: &str) -> Vec<(u32, u32, u32, String)> {
    let src = src.to_vec();
    py.detach(|| crate::definition_spans(&src, rel))
}

/// `(def line, digest, body lines)` per function body of one file.
#[pyfunction]
fn body_fingerprints(py: Python<'_>, src: &[u8], rel: &str) -> Vec<(u32, String, u32)> {
    let src = src.to_vec();
    py.detach(|| crate::body_fingerprints(&src, rel))
}

/// The names of `names` that the files of `paths` mention, as
/// `review._count_mentions` counts them: `(identifiers, those written after a
/// dot, files read, stopped at max_files)`, each a list of `(name, [(index
/// into paths, count)])`. The files are read in parallel.
#[pyfunction]
#[allow(clippy::type_complexity)]
fn count_mentions(
    py: Python<'_>,
    paths: Vec<PathBuf>,
    names: Vec<String>,
    max_files: usize,
) -> (crate::mentions::Tally, crate::mentions::Tally, u32, bool) {
    let names: crate::mentions::Names = names.into_iter().collect();
    let got = py.detach(|| crate::mentions::count_mentions(&paths, &names, max_files));
    (got.identifiers, got.attributes, got.scanned, got.capped)
}

/// Everything the engine reads from one file, as a JSON string. `features`:
/// the Cargo features of a Rust file's crate that are on
/// (`default_features`); none, every feature off.
#[pyfunction]
#[pyo3(signature = (src, rel, features=None))]
fn file_facts(
    py: Python<'_>,
    src: &[u8],
    rel: &str,
    features: Option<Vec<String>>,
) -> PyResult<String> {
    let src = src.to_vec();
    let features = features.unwrap_or_default();
    let facts = py.detach(|| crate::file_facts_with_features(&src, rel, &features));
    serde_json::to_string(&facts).map_err(|e| PyRuntimeError::new_err(e.to_string()))
}

/// The features a build of a crate with no flags turns on, from the text of
/// its `Cargo.toml`.
#[pyfunction]
fn default_features(cargo_toml: &str) -> Vec<String> {
    crate::cargo_default_features(cargo_toml)
}

/// External-package API uses of one file, as a JSON string. Python's reader
/// stays in graphlore; every tree-sitter language shares the graph's facts.
#[pyfunction]
#[pyo3(signature = (src, rel, features=None))]
fn api_uses(
    py: Python<'_>,
    src: &[u8],
    rel: &str,
    features: Option<Vec<String>>,
) -> PyResult<String> {
    let src = src.to_vec();
    let features = features.unwrap_or_default();
    let uses = py
        .detach(|| crate::api::from_facts(&crate::file_facts_with_features(&src, rel, &features)));
    serde_json::to_string(&uses).map_err(|e| PyRuntimeError::new_err(e.to_string()))
}

/// `(language, [extensions])` for every language the engine reads.
#[pyfunction]
fn languages() -> Vec<(&'static str, Vec<&'static str>)> {
    crate::languages()
}

/// A JSON file read into Python objects a piece at a time (`pyjson`): what
/// `json.loads` gives, without the whole file as one string first. Raises
/// `ValueError` with serde's reason when it cannot read it so.
#[pyfunction]
fn load_json(py: Python<'_>, path: PathBuf) -> PyResult<Bound<'_, PyAny>> {
    crate::pyjson::load(py, &path).map_err(PyValueError::new_err)
}

/// Every node number of `lists` and `extra` is below `lists.len()`.
fn numbered(lists: &[Vec<u32>], extra: &[u32]) -> PyResult<()> {
    let n = lists.len();
    if lists.iter().flatten().chain(extra).any(|v| *v as usize >= n) {
        return Err(PyValueError::new_err(format!("a node number is not below {n}")));
    }
    Ok(())
}

/// `algorithms.pagerank` over nodes `0..len(out)`.
#[pyfunction]
fn pagerank(
    py: Python<'_>,
    out: Vec<Vec<u32>>,
    damping: f64,
    tol: f64,
    max_iter: usize,
) -> PyResult<Vec<f64>> {
    numbered(&out, &[])?;
    Ok(py.detach(|| crate::algo::pagerank(&out, damping, tol, max_iter)))
}

/// `algorithms.betweenness`' unscaled scores, the paths counted from
/// `sources`; None when a path count is too large for a float to hold exactly.
#[pyfunction]
fn betweenness(
    py: Python<'_>,
    out: Vec<Vec<u32>>,
    sources: Vec<u32>,
) -> PyResult<Option<Vec<f64>>> {
    numbered(&out, &sources)?;
    Ok(py.detach(|| crate::algo::betweenness(&out, &sources)))
}

/// `algorithms.dominators`: `(node, immediate dominator)` in the order first set.
#[pyfunction]
fn dominators(py: Python<'_>, root: u32, succ: Vec<Vec<u32>>) -> PyResult<Vec<(u32, u32)>> {
    numbered(&succ, &[root])?;
    Ok(py.detach(|| crate::algo::dominators(root, &succ)))
}

/// The kernel of graphlore's built-in search (`search.py`'s `_PyKernel`):
/// the same terms and bit-identical scores, `KERNEL_ABI` its contract.
/// One chunk's terms with their counts per field, and the fields' lengths.
type ChunkFields<'py> = (Bound<'py, PyDict>, (u32, u32, u32));

#[pyclass(frozen, module = "graphlore_engine")]
struct SearchKernel;

#[pymethods]
impl SearchKernel {
    #[new]
    fn new() -> Self {
        SearchKernel
    }

    #[getter]
    fn name(&self) -> &'static str {
        "engine"
    }

    fn tokenize(&self, text: &str) -> Vec<String> {
        crate::search::tokenize(text)
    }

    /// `terms`: `[(idf, {chunk: (tf_name, tf_path, tf_body)})]`; `lengths`:
    /// `{chunk: (name, path, body)}`, read only for the chunks the postings
    /// name; returns `{chunk: (score, terms matched)}`, the chunk keys being
    /// the postings' own objects.
    fn bm25f<'py>(
        &self,
        py: Python<'py>,
        terms: Vec<(f64, Bound<'py, PyDict>)>,
        lengths: Bound<'py, PyDict>,
        avg: (f64, f64, f64),
        params: Vec<f64>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let p = crate::search::Params::from_slice(&params)
            .ok_or_else(|| PyValueError::new_err("bm25f takes 7 parameters"))?;
        let mut keys: Vec<Bound<'py, PyAny>> = Vec::new();
        let mut seen: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
        let mut plain: Vec<(f64, crate::search::Postings)> = Vec::with_capacity(terms.len());
        let mut lens: Vec<[i64; 3]> = Vec::new();
        for (idf, postings) in &terms {
            let mut list = Vec::with_capacity(postings.len());
            for (k, v) in postings.iter() {
                let cid: i64 = k.extract()?;
                let (a, b, c): (i64, i64, i64) = v.extract()?;
                if let std::collections::hash_map::Entry::Vacant(e) = seen.entry(cid) {
                    let l = lengths.get_item(&k)?.ok_or_else(|| PyKeyError::new_err(cid))?;
                    let (ln, lp, lb): (i64, i64, i64) = l.extract()?;
                    e.insert(keys.len());
                    keys.push(k);
                    lens.push([ln, lp, lb]);
                }
                list.push((cid, [a, b, c]));
            }
            plain.push((*idf, list));
        }
        let avg = [avg.0, avg.1, avg.2];
        let scored = py.detach(|| crate::search::bm25f(&plain, |cid| lens[seen[&cid]], avg, &p));
        let out = PyDict::new(py);
        for (cid, score, matched) in scored {
            out.set_item(&keys[seen[&cid]], (score, matched))?;
        }
        Ok(out)
    }

    /// `_PyKernel.file_fields`: per chunk `(qualname, text)` of the file `rel`,
    /// `({term: (tf_name, tf_path, tf_body)}, (name, path, body lengths))`.
    fn file_fields<'py>(
        &self,
        py: Python<'py>,
        rel: &str,
        chunks: Vec<(String, String)>,
    ) -> PyResult<Vec<ChunkFields<'py>>> {
        let rel = rel.to_string();
        let got = py.detach(|| crate::search::file_fields(&rel, &chunks));
        let mut out = Vec::with_capacity(got.len());
        for (terms, [ln, lp, lb]) in got {
            let fields = PyDict::new(py);
            for (term, [tn, tp, tb]) in terms {
                fields.set_item(term, (tn, tp, tb))?;
            }
            out.push((fields, (ln, lp, lb)));
        }
        Ok(out)
    }
}

/// `search.py`'s `_chunk_file` from the file's bytes and graphlore's spans for
/// it: `([(start, end, def_line, qualname, kind, text)], whether the spans were
/// used)`.
#[pyfunction]
#[allow(clippy::type_complexity)]
fn chunk_file(
    py: Python<'_>,
    src: Vec<u8>,
    spans: Vec<(u32, u32, u32, String)>,
) -> (Vec<(u32, u32, u32, String, &'static str, String)>, bool) {
    let (chunks, used) = py.detach(|| crate::search::chunk_file(&src, &spans));
    let out = chunks
        .into_iter()
        .map(|c| (c.start, c.end, c.def_line, c.qualname, c.kind.as_str(), c.text))
        .collect();
    (out, used)
}

/// One chunk handed back by `SearchStore.add_files`: `(id, start, end,
/// def_line, qualname, kind, text or None)`.
type StoredChunk = (u32, u32, u32, u32, String, &'static str, Option<String>);

/// The term statistics of graphlore's built-in search (`search.py`'s
/// `_PyStore`), held in the engine: see `search_index.rs`.
#[pyclass(module = "graphlore_engine")]
struct SearchStore {
    store: crate::search_index::Store,
}

#[pymethods]
impl SearchStore {
    #[new]
    fn new() -> Self {
        SearchStore { store: crate::search_index::Store::new() }
    }

    #[getter]
    fn name(&self) -> &'static str {
        "engine"
    }

    fn count(&self) -> usize {
        self.store.count()
    }

    fn remove_file(&mut self, rel: &str) {
        self.store.remove_file(rel);
    }

    /// `ops`: `[(rel, path or None, spans)]` in order; returns per step
    /// `(status, spans used, chunks)`, the status one of `removed`,
    /// `unreadable`, `binary`, `capped`, `indexed`.
    #[allow(clippy::type_complexity)]
    fn add_files(
        &mut self,
        py: Python<'_>,
        ops: Vec<(String, Option<PathBuf>, Vec<(u32, u32, u32, String)>)>,
        cap: usize,
        texts: bool,
    ) -> Vec<(&'static str, bool, Vec<StoredChunk>)> {
        use crate::search_index::{Op, Outcome};
        let ops: Vec<Op> =
            ops.into_iter().map(|(rel, path, spans)| Op { rel, path, spans }).collect();
        let store = &mut self.store;
        let got = py.detach(|| store.add_files(&ops, cap, texts));
        got.into_iter()
            .map(|o| match o {
                Outcome::Removed => ("removed", false, Vec::new()),
                Outcome::Unreadable => ("unreadable", false, Vec::new()),
                Outcome::Binary => ("binary", false, Vec::new()),
                Outcome::Capped => ("capped", false, Vec::new()),
                Outcome::Indexed { spans, chunks } => (
                    "indexed",
                    spans,
                    chunks
                        .into_iter()
                        .map(|(cid, c)| {
                            let text = texts.then_some(c.text);
                            (cid, c.start, c.end, c.def_line, c.qualname, c.kind.as_str(), text)
                        })
                        .collect(),
                ),
            })
            .collect()
    }

    fn log_needs(&self) -> (usize, usize, u32) {
        self.store.log_needs()
    }

    fn set_logs(&mut self, idf: Vec<f64>, log_tf: Vec<f64>) {
        self.store.set_logs(idf, log_tf);
    }

    fn df(&self, terms: Vec<String>) -> Vec<usize> {
        terms.iter().map(|t| self.store.df(t)).collect()
    }

    fn has_term(&self, term: &str) -> bool {
        self.store.has_term(term)
    }

    fn terms_of(&self, cid: u32) -> Vec<(String, (u32, u32, u32))> {
        self.store
            .terms_of(cid)
            .into_iter()
            .map(|(t, [a, b, c])| (t.to_string(), (a, b, c)))
            .collect()
    }

    fn bm25f(
        &self,
        py: Python<'_>,
        terms: Vec<String>,
        params: Vec<f64>,
    ) -> PyResult<Vec<(u32, f64, u32)>> {
        let p = crate::search::Params::from_slice(&params)
            .ok_or_else(|| PyValueError::new_err("bm25f takes 7 parameters"))?;
        let store = &self.store;
        Ok(py.detach(|| store.bm25f(&terms, &p)))
    }

    fn related(
        &self,
        py: Python<'_>,
        cid: u32,
        top_k: usize,
        heavy: usize,
        candidates: usize,
        compensated: bool,
    ) -> Vec<(u32, f64)> {
        let store = &self.store;
        py.detach(|| store.related(cid, top_k, heavy, candidates, compensated))
    }

    fn set_overlay(&mut self, py: Python<'_>, entries: Vec<(u32, String)>) -> (usize, usize) {
        let store = &mut self.store;
        py.detach(|| store.set_overlay(&entries))
    }

    fn set_overlay_logs(&mut self, idf: Vec<f64>) {
        self.store.set_overlay_logs(idf);
    }

    fn overlay_scores(&self, terms: Vec<String>, k1: f64) -> Vec<(u32, f64)> {
        self.store.overlay_scores(&terms, k1)
    }
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("KERNEL_ABI", crate::search::KERNEL_ABI)?;
    m.add_class::<SearchKernel>()?;
    m.add_class::<SearchStore>()?;
    m.add_function(wrap_pyfunction!(chunk_file, m)?)?;
    m.add("__version__", crate::VERSION)?;
    m.add("SCHEMA_VERSION", crate::SCHEMA_VERSION)?;
    m.add_function(wrap_pyfunction!(build, m)?)?;
    m.add_function(wrap_pyfunction!(cluster, m)?)?;
    m.add_function(wrap_pyfunction!(file_spans, m)?)?;
    m.add_function(wrap_pyfunction!(definition_spans, m)?)?;
    m.add_function(wrap_pyfunction!(body_fingerprints, m)?)?;
    m.add_function(wrap_pyfunction!(count_mentions, m)?)?;
    m.add_function(wrap_pyfunction!(file_facts, m)?)?;
    m.add_function(wrap_pyfunction!(api_uses, m)?)?;
    m.add_function(wrap_pyfunction!(default_features, m)?)?;
    m.add_function(wrap_pyfunction!(languages, m)?)?;
    m.add_function(wrap_pyfunction!(load_json, m)?)?;
    m.add_function(wrap_pyfunction!(pagerank, m)?)?;
    m.add_function(wrap_pyfunction!(betweenness, m)?)?;
    m.add_function(wrap_pyfunction!(dominators, m)?)?;
    Ok(())
}
