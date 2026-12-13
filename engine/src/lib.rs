//! graphlore's native code-graph extractor.
//!
//! One pass over a project: discover files (`walk`), parse each in parallel with
//! a tree-sitter grammar compiled into this library (`parse`), extract the
//! definitions with the generic walk plus per-language modules (`generic`,
//! `lang`), read document headings (`docs`), and assemble a graph.json that
//! graphlore's readers — and graphify's own `query`/`path`/`explain` — accept
//! (`graph`). Nothing here reaches the network.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rayon::prelude::*;
use serde_json::{json, Map, Value};

pub mod algo;
pub mod api;
pub mod bodies;
pub mod cache;
pub mod community;
pub mod component;
pub mod concurrency;
pub mod coupling;
pub mod docs;
pub mod facts;
pub mod generic;
pub mod graph;
pub mod http;
pub mod lang;
pub mod manifests;
pub(crate) mod measure;
pub mod mentions;
pub mod parse;
pub mod rationale;
pub mod refs;
pub mod report;
pub mod resolve;
pub mod resources;
pub mod search;
mod search_digits;
pub mod search_index;
pub mod sql;
pub mod state;
pub mod versions;
pub mod walk;

#[cfg(feature = "python")]
mod py;
#[cfg(feature = "python")]
mod pyjson;

pub use facts::{Def, DefKind, FileFacts};
pub use lang::Lang;
pub use report::BuildReport;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Bumped when graph.json changes in a way graphlore's readers must know about.
pub const SCHEMA_VERSION: u32 = 8;
pub const DEFAULT_MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const DEFAULT_PARSE_TIMEOUT: Duration = Duration::from_secs(10);

pub struct BuildOptions {
    pub root: PathBuf,
    /// The graph.json to write; `None` builds without writing.
    pub out: Option<PathBuf>,
    /// The commit the working tree was at (`built_at_commit`), from the caller.
    pub commit: Option<String>,
    /// Read Markdown and reStructuredText headings.
    pub documents: bool,
    /// The output directory's name, never walked into.
    pub out_dir_name: String,
    pub max_file_bytes: u64,
    pub parse_timeout: Option<Duration>,
    /// Worker threads; `None` uses every core.
    pub threads: Option<usize>,
    /// Reuse the facts of files unchanged since the last build (`update=True`).
    /// The cache is written either way.
    pub incremental: bool,
    /// Where to write the calls the resolver left without an edge although
    /// their name is one definition of the project (a JSON list, each with
    /// the reason): what `benchmarks/unresolved.py` reads. `None` writes
    /// nothing; graph.json is the same either way.
    pub unresolved: Option<PathBuf>,
    /// Read a Go module's `vendor/` directory (`walk::go_vendor_dir`), which
    /// a build leaves out by default.
    pub read_vendor: bool,
    /// Leiden's resolution for the communities (`community::resolution`):
    /// `None` keeps the previous graph's, else the default.
    pub resolution: Option<f64>,
}

impl BuildOptions {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        BuildOptions {
            root: root.into(),
            out: None,
            commit: None,
            documents: true,
            out_dir_name: OUT_DIR_NAME.into(),
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            parse_timeout: Some(DEFAULT_PARSE_TIMEOUT),
            threads: None,
            incremental: false,
            unresolved: None,
            read_vendor: false,
            resolution: None,
        }
    }
}

#[allow(clippy::large_enum_variant)] // one per file, moved once
enum Read {
    /// A file's facts, its stamp, whether they came from the cache, the
    /// names it was read with (the project's own types named like a wrapper,
    /// and a Rust file's crate's features, `rust_features`), and the hash of
    /// its facts when the cache had it.
    Facts(FileFacts, cache::Stamp, bool, Vec<String>, Option<u64>),
    Unreadable(String),
}

/// The Cargo features a build with no flags turns on, per crate: the
/// directory of each `Cargo.toml` with a `[package]` and its
/// `lang::rust::default_features`, as the names a file is read with
/// (`FEATURE_PREFIX`), deepest directory first.
fn rust_features(manifests: &[(String, std::path::PathBuf)]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = manifests
        .iter()
        .filter(|(rel, _)| rel == "Cargo.toml" || rel.ends_with("/Cargo.toml"))
        .filter_map(|(rel, abs)| {
            let src = std::fs::read_to_string(abs).ok()?;
            if !src.lines().any(|l| l.trim() == "[package]") {
                return None;
            }
            let dir = rel.strip_suffix("Cargo.toml")?.trim_end_matches('/').to_string();
            let on: Vec<String> = lang::rust::default_features(&src)
                .into_iter()
                .map(|f| format!("{}{f}", lang::rust::FEATURE_PREFIX))
                .collect();
            Some((dir, on))
        })
        .collect();
    out.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    out
}

/// The features of the crate a Rust file belongs to (the nearest
/// `Cargo.toml` with a `[package]` at or above it), sorted; none for a file
/// of another language.
fn features_of(c: &walk::Candidate, crates: &[(String, Vec<String>)]) -> Vec<String> {
    if !matches!(c.kind, walk::FileKind::Code(Lang::Rust)) {
        return Vec::new();
    }
    crates
        .iter()
        .find(|(dir, _)| dir.is_empty() || c.rel.starts_with(&format!("{dir}/")))
        .map(|(_, on)| on.clone())
        .unwrap_or_default()
}

/// The stack of a thread that reads files (`build`): 64 MiB, for an
/// expression nested tens of thousands deep (generated code).
const READ_STACK_BYTES: usize = 64 << 20;

fn read_all(
    files: &[walk::Candidate],
    timeout: Option<Duration>,
    cached: Option<&cache::Cache>,
    crates: &[(String, Vec<String>)],
) -> Vec<Read> {
    files
        .par_iter()
        .map(|c| {
            let meta = std::fs::metadata(&c.abs).ok();
            let (size, mtime) = meta.as_ref().map_or((0, 0), |m| (m.len(), cache::mtime_ns(m)));
            if let Some(e) = cached.and_then(|k| k.unchanged(&c.rel, size, mtime)) {
                return Read::Facts(e.facts, e.stamp, true, e.shadowed, Some(e.facts_hash));
            }
            let src = match std::fs::read(&c.abs) {
                Err(_) => return Read::Unreadable(c.rel.clone()),
                Ok(src) => src,
            };
            let stamp =
                cache::Stamp { size: src.len() as u64, mtime_ns: mtime, hash: cache::hash(&src) };
            if let Some(e) = cached.and_then(|k| k.same_content(&c.rel, stamp.size, stamp.hash)) {
                return Read::Facts(e.facts, stamp, true, e.shadowed, Some(e.facts_hash));
            }
            let names = features_of(c, crates);
            let mut facts = match c.kind {
                walk::FileKind::Code(lang) => {
                    let lang = lang::detect(&c.rel, Some(&src)).unwrap_or(lang);
                    let read = || parse::file_facts(&c.rel, &src, Some(lang), None, timeout);
                    if names.is_empty() {
                        read()
                    } else {
                        let set = names.iter().cloned().collect();
                        parse::with_shadowed(std::sync::Arc::new(set), read)
                    }
                }
                walk::FileKind::Doc(kind) => {
                    parse::file_facts(&c.rel, &src, None, Some(kind), timeout)
                }
            };
            facts.shrink();
            Read::Facts(facts, stamp, false, names, None)
        })
        .collect()
}

/// A library wrapper's name (`Optional`, `Future`, `Provider`, `Box`) is a
/// wrapper only where the project does not mean its own type of that name.
/// The reader works a file at a time and cannot know; so the files that see a
/// project type named like a wrapper are read again with that name as an
/// ordinary type. A file sees it when it defines it, sits in the directory of
/// a file that does, or imports it from where it is defined (not
/// `java.util.Optional` beside the project's `com.acme.Optional`). The answer
/// is the same from the cache as from the sources: what a file defines and
/// imports does not depend on it.
/// Returns how many files were read again.
fn reread_shadowed(
    reads: &mut [Read],
    files: &[walk::Candidate],
    timeout: Option<Duration>,
    crates: &[(String, Vec<String>)],
) -> usize {
    use std::collections::{HashMap, HashSet};
    // (language, name) -> the files that define a type of that name
    let mut defined: HashMap<(Lang, String), Vec<usize>> = HashMap::new();
    for (i, r) in reads.iter().enumerate() {
        let Read::Facts(f, ..) = r else { continue };
        let Some(lang) = f.lang else { continue };
        for d in &f.defs {
            if d.kind.is_class_like() && refs::wrapper_name(&d.name) {
                let at = defined.entry((lang, d.name.clone())).or_default();
                if !at.contains(&i) {
                    at.push(i);
                }
            }
        }
    }
    let mut plan: HashMap<usize, HashSet<String>> = HashMap::new();
    if !defined.is_empty() {
        plan = shadow_plan(reads, &defined);
    }
    // what to read again: a file whose names differ from those its facts
    // were read with (a cached file read with names it no longer sees is
    // read again with none), with the names; fixed before any is read
    let again_with: Vec<Option<Vec<String>>> = reads
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let Read::Facts(_, _, _, shadowed, _) = r else { return None };
            // (and, of a Rust file, the features its crate turns on)
            let mut names: Vec<String> = plan.remove(&i).into_iter().flatten().collect();
            names.extend(features_of(&files[i], crates));
            names.sort();
            names.dedup();
            (names != *shadowed).then_some(names)
        })
        .collect();
    let count = again_with.iter().flatten().count();
    // each read again on a reader's thread and put in its place there: the
    // facts it replaces are let go as the new ones come, not all at the end
    reads.par_iter_mut().zip(again_with).enumerate().for_each(|(i, (r, names))| {
        let Some(names) = names else { return };
        let Read::Facts(old, _, _, shadowed, hash) = r else { return };
        let c = &files[i];
        let walk::FileKind::Code(lang) = c.kind else { return };
        let Ok(src) = std::fs::read(&c.abs) else { return };
        let lang = lang::detect(&c.rel, Some(&src)).unwrap_or(lang);
        let set: HashSet<String> = names.iter().cloned().collect();
        *old = parse::with_shadowed(std::sync::Arc::new(set), || {
            parse::file_facts(&c.rel, &src, Some(lang), None, timeout)
        });
        old.shrink();
        *shadowed = names;
        *hash = None;
    });
    count
}

/// Which files see a project type named like a wrapper, with the names.
fn shadow_plan(
    reads: &[Read],
    defined: &std::collections::HashMap<(Lang, String), Vec<usize>>,
) -> std::collections::HashMap<usize, std::collections::HashSet<String>> {
    use std::collections::{HashMap, HashSet};
    let same_language = |a: Lang, b: Lang| {
        let ecma = |l: Lang| matches!(l, Lang::JavaScript | Lang::TypeScript | Lang::Tsx);
        a == b || (ecma(a) && ecma(b))
    };
    let dir = |p: &str| p.rfind('/').map_or(String::new(), |i| p[..i].to_string());
    let facts_of = |i: usize| match &reads[i] {
        Read::Facts(f, ..) => Some(f),
        Read::Unreadable(_) => None,
    };
    let mut plan: HashMap<usize, HashSet<String>> = HashMap::new();
    for (i, r) in reads.iter().enumerate() {
        let Read::Facts(f, ..) = r else { continue };
        let Some(lang) = f.lang else { continue };
        for ((l, name), at) in defined {
            if !same_language(*l, lang) {
                continue;
            }
            let imported = || {
                f.imports.iter().any(|imp| {
                    let module = imp.module.replace("::", ".").replace(['\\', '/'], ".");
                    let named = imp.names.iter().any(|(n, _)| n == name)
                        || module.rsplit('.').next() == Some(name.as_str());
                    // from where the project defines it: its package, or a
                    // path inside the project
                    let from_project = at.iter().filter_map(|&d| facts_of(d)).any(|d| {
                        match d.package.as_deref() {
                            Some(pkg) => {
                                let pkg = pkg.replace('\\', ".");
                                module == pkg || module == format!("{pkg}.{name}")
                            }
                            None => {
                                imp.module.starts_with('.')
                                    || imp.module.starts_with("crate")
                                    || imp.module.starts_with("super")
                                    || imp.module.starts_with("self")
                                    || lang == Lang::Python
                            }
                        }
                    });
                    let whole = imp.form == facts::ImportForm::Wildcard;
                    from_project && (named || whole)
                })
            };
            let sees = at.contains(&i)
                || at.iter().filter_map(|&d| facts_of(d)).any(|d| dir(&d.path) == dir(&f.path))
                || imported();
            if sees {
                plan.entry(i).or_default().insert(name.clone());
            }
        }
    }
    plan
}

/// Build the graph and its report. Writes `opts.out` when it is set.
pub fn build_graph(opts: &BuildOptions) -> Result<(Value, BuildReport), String> {
    build_inner(opts, true)
}

/// The build; the graph is handed back as a `Value` only when `want_graph`
/// (`build` writes it and keeps its edges typed to the end).
fn build_inner(opts: &BuildOptions, want_graph: bool) -> Result<(Value, BuildReport), String> {
    let started = Instant::now();
    // (a resolution out of range is refused before any work)
    community::resolution(opts.resolution, None)?;
    let root = opts
        .root
        .canonicalize()
        .map_err(|e| format!("cannot read {}: {e}", opts.root.display()))?;
    if !root.is_dir() {
        return Err(format!("not a directory: {}", root.display()));
    }
    let mut found = walk::discover(
        &root,
        &opts.out_dir_name,
        opts.documents,
        opts.max_file_bytes,
        opts.read_vendor,
    );
    let mut phase = Instant::now();
    let mut memory: BTreeMap<&'static str, [u64; 2]> = BTreeMap::new();
    let mut address: BTreeMap<&'static str, [u64; 2]> = BTreeMap::new();
    let mut lap = |name: &'static str, phases: &mut Vec<(&'static str, u128)>| {
        phases.push((name, phase.elapsed().as_millis()));
        if let Some(m) = memory_mb() {
            memory.insert(name, m);
        }
        if let Some(m) = measure::address_mb() {
            address.insert(name, m);
        }
        measure::rss(name);
        phase = Instant::now();
    };
    let mut phases: Vec<(&'static str, u128)> = Vec::new();
    phases.push(("walk", started.elapsed().as_millis()));
    let cache_key = cache::Key {
        format: cache::FORMAT,
        engine_version: VERSION.to_string(),
        schema_version: SCHEMA_VERSION,
        documents: opts.documents,
        max_file_bytes: opts.max_file_bytes,
    };
    let cache_path = opts.out.as_deref().and_then(cache::path_for);
    let cached = if opts.incremental {
        cache_path.as_deref().and_then(|p| cache::Cache::load(p, &cache_key))
    } else {
        None
    };
    lap("cache_load", &mut phases);
    let crates = rust_features(&found.manifests);
    // Files are read on threads of their own, with a larger stack: a few of
    // the readers walk a tree by recursion, and rayon's default thread stack
    // (2 MiB) overflowed at an expression nested about 3,000 deep, which ended
    // the whole build. Only what is used of the stack is ever memory.
    let readers = rayon::ThreadPoolBuilder::new()
        .num_threads(opts.threads.map_or(0, |n| n.max(1)))
        .stack_size(READ_STACK_BYTES)
        .build()
        .map_err(|e| e.to_string())?;
    let reads =
        readers.install(|| read_all(&found.files, opts.parse_timeout, cached.as_ref(), &crates));

    let mut reads = reads;
    lap("parse", &mut phases);
    if std::env::var("GRAPHLORE_TRACE_STATS").is_ok_and(|v| v == "1") {
        let steps: Vec<String> = parse::STEPS
            .iter()
            .zip(&parse::STEP_NS)
            .map(|(n, ns)| {
                format!("{n} {} ms", ns.load(std::sync::atomic::Ordering::Relaxed) / 1_000_000)
            })
            .collect();
        eprintln!("parse steps (summed over threads): {}", steps.join(", "));
    }
    // (`GRAPHLORE_STOP_AFTER=parse`: the facts as the first reading left them)
    let reread = if measure::stops_at(measure::Stop::Parse) {
        0
    } else {
        readers.install(|| reread_shadowed(&mut reads, &found.files, opts.parse_timeout, &crates))
    };
    drop(readers);
    // (what the readers' threads freed is in their arenas, of no use to the
    // threads that come after: handed back)
    measure::trim();
    lap("reread", &mut phases);
    let mut report = BuildReport {
        engine: "graphlore",
        engine_version: VERSION,
        schema_version: SCHEMA_VERSION,
        root: root.display().to_string(),
        out: opts.out.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
        not_read: found.not_read,
        non_utf8_paths: found.non_utf8_paths,
        max_file_bytes: opts.max_file_bytes,
        ..Default::default()
    };
    let (too_large, n) = report::sample(found.too_large);
    report.too_large = too_large;
    report.too_large_count = n;
    let (hidden, n) = report::sample(std::mem::take(&mut found.hidden));
    report.hidden_skipped = hidden;
    report.hidden_skipped_count = n;
    report.vendored_skipped_count = found.vendored_skipped.iter().map(|(_, n)| n).sum();
    report.vendored_skipped = found.vendored_skipped.into_iter().map(|(d, _)| d).collect();

    let mut facts = Vec::new();
    let mut stamps = Vec::new();
    let mut shadows: Vec<Vec<String>> = Vec::new();
    let mut known_hashes: Vec<Option<u64>> = Vec::new();
    let mut unreadable = Vec::new();
    let mut timed_out = Vec::new();
    let mut not_recovered = Vec::new();
    report.incremental.cache = cached.is_some();
    for r in reads {
        match r {
            Read::Unreadable(rel) => unreadable.push(rel),
            Read::Facts(f, stamp, reused, shadowed, hash) => {
                if reused {
                    report.incremental.reused += 1;
                } else {
                    report.incremental.parsed += 1;
                }
                stamps.push(stamp);
                shadows.push(shadowed);
                known_hashes.push(hash);
                if f.is_document {
                    report.documents += 1;
                    report.headings += f.headings.len();
                } else if let Some(lang) = f.lang {
                    let stats = report.languages.entry(lang.name().to_string()).or_default();
                    stats.files += 1;
                    stats.definitions += f.defs.len();
                    stats.parse_errors += usize::from(f.parse.has_error);
                    stats.not_recovered += f.parse.not_recovered.len();
                    stats.not_recovered_files += usize::from(!f.parse.not_recovered.is_empty());
                    for d in &f.parse.not_recovered {
                        not_recovered.push(report::NotRecovered {
                            language: lang.name().to_string(),
                            path: f.path.clone(),
                            line: d.line,
                            name: d.name.clone(),
                        });
                    }
                    report.files += 1;
                    report.definitions += f.defs.len();
                    if f.parse.timed_out {
                        timed_out.push(f.path.clone());
                    }
                }
                facts.push(f);
            }
        }
    }
    if let Some(c) = &cached {
        let found: std::collections::HashSet<&str> =
            facts.iter().map(|f: &FileFacts| f.path.as_str()).collect();
        report.incremental.removed = c.removed(&found);
    }
    drop(cached);
    measure::trim();
    (report.unreadable, report.unreadable_count) = report::sample(unreadable);
    (report.timed_out, report.timed_out_count) = report::sample(timed_out);
    not_recovered.sort_by(|a, b| {
        (&a.language, &a.path, a.line, &a.name).cmp(&(&b.language, &b.path, b.line, &b.name))
    });
    report.not_recovered = not_recovered;
    measure::facts(&facts, "after reread");
    report.reread = reread;
    if let Some(step) = measure::stop_after().filter(|s| *s <= measure::Stop::Reread) {
        if step == measure::Stop::Reread {
            let content = facts_hashes(&facts, &known_hashes);
            let path = cache_path.as_deref().filter(|_| opts.out.is_some());
            report.incremental.cache_written =
                path.is_some_and(|p| store_facts(p, cache_key, facts, stamps, shadows, content));
        }
        return Ok(stopped(report, step, phases, memory, address, started));
    }

    let mut assembled = graph::assemble::assemble(&facts);
    lap("assemble", &mut phases);
    measure::assembled(&assembled);
    if measure::stops_at(measure::Stop::Assemble) {
        let content = facts_hashes(&facts, &known_hashes);
        let path = cache_path.as_deref().filter(|_| opts.out.is_some());
        report.incremental.cache_written =
            path.is_some_and(|p| store_facts(p, cache_key, facts, stamps, shadows, content));
        return Ok(stopped(report, measure::Stop::Assemble, phases, memory, address, started));
    }
    // the language version each file's project states, per language
    let declared = versions::read(&root, &found.manifests);
    // what the manifests declare (read before the resolver takes the list)
    let (manifest_list, manifests_not_read) = manifests::read(&found.manifests);
    // the tables the `.sql` files define: their nodes, before the resolver
    // joins the code's table names to them
    let mut schema = sql::read(&found.sql);
    let (table_nodes, table_links, tables) = sql::link(&mut schema, &mut assembled);
    let mut language_versions: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for f in &facts {
        let Some(lang) = f.lang else { continue };
        if let Some(v) = versions::of_file(&declared, &f.path, lang.name()) {
            *language_versions
                .entry(lang.name().to_string())
                .or_default()
                .entry(v.to_string())
                .or_default() += 1;
        }
    }
    // incremental resolution (`resolve/reuse.rs`): what every file's
    // resolution depends on beside what it reads, and the last build's cache
    let resolved_path = opts.out.as_deref().and_then(resolve::reuse::path_for);
    let resolve_key = resolved_path.as_ref().map(|_| {
        let mut h = resolve::trace::Fnv::new();
        h.write(format!("{cache_key:?}").as_bytes());
        h.sep();
        for f in &facts {
            h.write(f.path.as_bytes());
            h.sep();
        }
        for (rel, abs) in &found.manifests {
            h.write(rel.as_bytes());
            h.sep();
            h.write(&std::fs::read(abs).unwrap_or_default());
            h.sep();
        }
        for r in &found.repos {
            h.write(r.as_bytes());
            h.sep();
        }
        // (the hosts a workspace file maps to repositories)
        h.write(&std::fs::read(root.join(walk::WORKSPACE_FILE)).unwrap_or_default());
        h.0
    });
    let previous_resolution = match (&resolved_path, resolve_key, opts.incremental) {
        (Some(path), Some(key), true) => resolve::reuse::load(path, key),
        _ => None,
    };
    lap("resolve_cache_load", &mut phases);
    // what other files read of each: its facts (`cache::facts_hash`; the
    // cache's, for a file it gave unchanged)
    let content = facts_hashes(&facts, &known_hashes);
    lap("facts_hash", &mut phases);
    let resolve::Resolution {
        nodes: ext_nodes,
        links: edges,
        stats: resolution,
        unresolved,
        phases: resolve_phases,
        cache_written: resolve_cache_written,
        reused: resolve_reused,
        workers: resolve_workers,
        workers_wanted: resolve_workers_wanted,
        stopped: resolve_stopped,
    } = resolve::resolve(
        &root,
        &facts,
        &mut assembled,
        found.manifests,
        &found.repos,
        &tables,
        opts.unresolved.is_some(),
        resolve::Incremental {
            content: &content,
            previous: previous_resolution.as_ref(),
            key: resolve_key,
            store: resolved_path.as_deref(),
        },
    );
    lap("resolve", &mut phases);
    phases.extend(resolve_phases);
    if resolve_stopped {
        let path = cache_path.as_deref().filter(|_| opts.out.is_some());
        report.incremental.cache_written =
            path.is_some_and(|p| store_facts(p, cache_key, facts, stamps, shadows, content));
        return Ok(stopped(report, measure::Stop::Indexes, phases, memory, address, started));
    }
    drop(previous_resolution);
    report.incremental.resolve_reused = resolve_reused;
    report.resolve_workers = resolve_workers;
    report.resolve_workers_wanted = resolve_workers_wanted;
    // (the resolver writes its cache itself, from its results as they are)
    report.incremental.resolve_cache_written = resolve_cache_written == Some(true);
    // (every file's resolution reused: the cache on disk is this build's)
    report.incremental.resolve_cache_kept =
        resolve_key.is_some() && resolve_cache_written.is_none();
    if let Some(path) = &opts.unresolved {
        let text = serde_json::to_string(&unresolved).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    lap("resolve_cache_store", &mut phases);
    assembled.nodes.extend(ext_nodes.into_iter().map(graph::nodes::AnyNode::Json));
    let mut documented = docs::link::edges(&facts, &assembled);
    report.doc_links = documented.len();
    let (package_nodes, package_links, manifest_report) =
        manifests::link(&manifest_list, &facts, &mut assembled, manifests_not_read);
    assembled.nodes.extend(package_nodes.into_iter().map(graph::nodes::AnyNode::Json));
    documented.extend(package_links);
    report.manifests = manifest_report;
    let (note_nodes, note_links, rationale_report) = rationale::link(&facts, &mut assembled);
    assembled.nodes.extend(note_nodes.into_iter().map(graph::nodes::AnyNode::Json));
    documented.extend(note_links);
    report.rationale = rationale_report;
    assembled.nodes.extend(table_nodes.into_iter().map(graph::nodes::AnyNode::Json));
    documented.extend(table_links);
    report.sql = schema.report;
    drop(manifest_list);
    // what reads the facts is done: the cache keeps them, and they are let go
    // before the graph's own phases (coupling, communities, the write), which
    // read only nodes and links. (A cache holds each file's facts, whatever the
    // graph's write does.)
    // (nothing parsed, read again or gone: the cache on disk is the one this
    // build would write)
    let same_cache = report.incremental.cache
        && report.incremental.parsed == 0
        && report.incremental.removed == 0
        && reread == 0;
    if let (Some(path), true, false) = (&cache_path, opts.out.is_some(), same_cache) {
        report.incremental.cache_written =
            store_facts(path, cache_key, facts, stamps, shadows, content);
        lap("cache", &mut phases);
    } else {
        report.incremental.cache_kept = same_cache;
        drop(facts);
        drop(stamps);
        drop(content);
    }
    // (the facts, the largest part of the build's memory, are let go)
    measure::trim();
    // the resolver's edges stay typed to the end (`graph::links`)
    let mut links = graph::links::Links {
        head: std::mem::take(&mut assembled.links),
        resolved: edges,
        tail: documented,
    };
    let (coupled, coupling) = coupling::detect(&mut assembled.nodes, &links);
    links.tail.extend(coupled);
    report.coupling = coupling;
    lap("coupling", &mut phases);
    let previous = opts.out.as_deref().and_then(community::Previous::load).map(|(p, cached)| {
        report.incremental.previous_cached = cached;
        p
    });
    lap("previous", &mut phases);
    let labels_path = opts.out.as_deref().and_then(|o| o.parent()).map(|d| d.join(LABELS_FILE));
    let saved = labels_path.as_deref().and_then(read_saved_labels);
    let leiden_resolution = community::resolution(opts.resolution, previous.as_ref())?;
    let communities = community::detect(
        &mut assembled.nodes,
        &links,
        &previous.unwrap_or_default(),
        saved.as_ref(),
        leiden_resolution,
    );
    report.communities = communities.report.clone();
    lap("communities", &mut phases);
    report.nodes = assembled.nodes.len();
    report.edges = links.len();
    for n in &assembled.nodes {
        use graph::nodes::{AnyNode, NodeView};
        if matches!(n.kind(), Some("variable" | "property" | "constant")) {
            report.state.state_nodes += 1;
        }
        if let AnyNode::Typed(t) = n {
            report.state.sync_state += usize::from(t.has_sync());
        }
        // (routes and resources are the resolver's nodes, objects)
        let AnyNode::Json(n) = n else { continue };
        if n["type"] == "route" {
            report.http.routes += 1;
            let fw = n["framework"].as_str().unwrap_or("?").to_string();
            *report.http.by_framework.entry(fw).or_default() += 1;
            if n["prefix_unresolved"] == true {
                report.http.prefix_unresolved += 1;
            }
        }
        if n["type"] == "resource" {
            let kind = n["resource"].as_str().unwrap_or("?").to_string();
            *report.state.resources.entry(kind).or_default() += 1;
        }
    }
    for e in graph::links::LinkSource::links(&links) {
        if let graph::links::Link::Typed(t, _) = e {
            report.state.concurrent += usize::from(t.sync & concurrency::SPAWNED != 0);
            report.state.locked += usize::from(t.sync & concurrency::LOCKED != 0);
            report.state.unsafe_ += usize::from(t.sync & concurrency::UNSAFE != 0);
        }
        match e.relation() {
            "reads" => report.state.reads += 1,
            "writes" => report.state.writes += 1,
            concurrency::RELATION => report.state.spawns += 1,
            "http_calls" => report.http.http_calls_edges += 1,
            _ => {}
        }
    }
    report.id_collisions = assembled.id_collisions;
    report.resolution = resolution;
    if let Some(r) = report.resolution.remove("resources") {
        report.state.single_touch = r.unresolved;
    }
    if let Some(r) = report.resolution.remove("http") {
        let get = |k: &str| r.edges.get(k).copied().unwrap_or(0);
        report.http.client_calls = get("client_calls");
        report.http.linked = get("linked");
        report.http.unlinked = get("unlinked");
        report.http.external = get("external");
        report.http.dynamic = get("dynamic");
        report.http.test_calls = get("test_calls");
    }

    let languages: Map<String, Value> =
        report.languages.iter().map(|(k, v)| (k.clone(), json!(v.files))).collect();
    let mut top = Map::new();
    top.insert("directed".into(), json!(false));
    top.insert("multigraph".into(), json!(false));
    top.insert(
        "graph".into(),
        json!({
            "engine": "graphlore",
            "engine_version": VERSION,
            "schema_version": SCHEMA_VERSION,
            // a definition node says whether it is a span (`span: false`
            // when not) and a file hub lists its spans that are no node
            // (`unlisted_spans`): a reader has the spans without a parse
            "span_marks": true,
            // a source file's hub lists its functions' bodies' fingerprints
            // (`bodies`, Python's own read by `ast`): what an identical body
            // is found by without reading the file
            "body_digests": true,
            "languages": languages,
            "language_versions": language_versions,
            "documents": report.documents,
            "resolution": report.resolution,
            "communities": communities.header,
        }),
    );
    // (places for the nodes and the links, which `GraphOut` writes from
    // `assembled.nodes` and `links`)
    top.insert("nodes".into(), Value::Null);
    top.insert("links".into(), Value::Null);
    top.insert("hyperedges".into(), json!([]));
    if let Some(commit) = opts.commit.as_ref().filter(|c| !c.is_empty()) {
        top.insert("built_at_commit".into(), json!(commit));
    }
    if !found.repos.is_empty() {
        // a workspace: each repository's own commit, where the one
        // `built_at_commit` of a single repository cannot say it
        let repos: Map<String, Value> = found
            .repos
            .iter()
            .map(|r| (r.clone(), json!({ "commit": walk::repo_commit(&root, r) })))
            .collect();
        if let Some(Value::Object(g)) = top.get_mut("graph") {
            g.insert("repos".into(), Value::Object(repos));
        }
    }
    if let Some(out) = &opts.out {
        let nodes = &assembled.nodes;
        graph::write::write_atomic(
            out,
            &graph::links::GraphOut { top: &top, nodes, links: &links },
        )?;
        // (the communities just written, for the next build's `Previous`)
        let header = top.get("graph").and_then(|g| g.get("communities")).unwrap_or(&Value::Null);
        community::Previous::store(out, nodes, header);
        lap("write", &mut phases);
        if let (Some(path), Some(labels)) = (&labels_path, &communities.labels) {
            write_labels(path, labels)?;
        }
    }
    report.phases_ms = phases.into_iter().collect();
    report.memory_mb = memory;
    report.address_mb = address;
    report.elapsed_ms = started.elapsed().as_millis();
    let graph = if want_graph {
        let nodes = serde_json::to_value(&assembled.nodes).map_err(|e| e.to_string())?;
        drop(assembled);
        top.insert("nodes".into(), nodes);
        top.insert("links".into(), Value::Array(links.into_values()));
        Value::Object(top)
    } else {
        Value::Null
    };
    Ok((graph, report))
}

/// Each file's facts hash (`cache::facts_hash`), the cache's where it had one.
fn facts_hashes(facts: &[FileFacts], known: &[Option<u64>]) -> Vec<u64> {
    facts
        .par_iter()
        .zip(known)
        .map(|(f, known)| known.unwrap_or_else(|| cache::facts_hash(f)))
        .collect()
}

/// The facts cache, written from the facts themselves; whether it was (a
/// cache that cannot be written costs the next update its speed, nothing else).
fn store_facts(
    path: &std::path::Path,
    key: cache::Key,
    facts: Vec<FileFacts>,
    stamps: Vec<cache::Stamp>,
    shadows: Vec<Vec<String>>,
    content: Vec<u64>,
) -> bool {
    let entries: Vec<cache::Entry> = facts
        .into_iter()
        .zip(stamps)
        .zip(shadows)
        .zip(content)
        .map(|(((facts, stamp), shadowed), facts_hash)| cache::Entry {
            stamp,
            facts,
            shadowed,
            facts_hash,
        })
        .collect();
    cache::store(path, key, entries).is_ok()
}

/// The report of a build `GRAPHLORE_STOP_AFTER` ended (a measurement).
fn stopped(
    mut report: BuildReport,
    step: measure::Stop,
    phases: Vec<(&'static str, u128)>,
    memory: BTreeMap<&'static str, [u64; 2]>,
    address: BTreeMap<&'static str, [u64; 2]>,
    started: Instant,
) -> (Value, BuildReport) {
    report.stopped_after = Some(step.name());
    report.phases_ms = phases.into_iter().collect();
    report.memory_mb = memory;
    report.address_mb = address;
    report.elapsed_ms = started.elapsed().as_millis();
    (Value::Null, report)
}

/// The process's resident memory and its peak so far, in MB: `VmRSS` and
/// `VmHWM` of /proc/self/status (Linux; None elsewhere).
pub(crate) fn memory_mb() -> Option<[u64; 2]> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| {
        status.lines().find_map(|l| {
            let kb: u64 =
                l.strip_prefix(name)?.trim().trim_end_matches("kB").trim().parse().ok()?;
            Some(kb / 1024)
        })
    };
    Some([field("VmRSS:")?, field("VmHWM:")?])
}

/// The memory the process can still take, in MB: the system's
/// `MemAvailable`, or less when its control group's limit leaves less
/// (cgroup v2 `memory.max` less `memory.current`, v1 `limit_in_bytes` less
/// `usage_in_bytes`, the files' pages in either taken back out: the group's
/// usage counts the page cache, which the kernel reclaims before it kills).
/// Linux only; None elsewhere.
pub(crate) fn available_mb() -> Option<u64> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    let system: u64 = meminfo.lines().find_map(|l| {
        l.strip_prefix("MemAvailable:")?.trim().trim_end_matches("kB").trim().parse().ok()
    })?;
    let read = |p: &std::path::Path| -> Option<u64> {
        std::fs::read_to_string(p).ok()?.trim().parse().ok()
    };
    // (the group this process is in, then the root of the mount)
    let own = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let mut room: Option<u64> = None;
    for line in own.lines() {
        let mut parts = line.splitn(3, ':');
        let (Some(_), Some(controllers), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = path.trim_start_matches('/');
        let (dir, limit, usage) = if controllers.is_empty() {
            ("/sys/fs/cgroup", "memory.max", "memory.current")
        } else if controllers.split(',').any(|c| c == "memory") {
            ("/sys/fs/cgroup/memory", "memory.limit_in_bytes", "memory.usage_in_bytes")
        } else {
            continue;
        };
        for base in [std::path::Path::new(dir).join(path), std::path::PathBuf::from(dir)] {
            // ("max", or v1's near 2^63: no limit)
            if let (Some(l), Some(u)) = (read(&base.join(limit)), read(&base.join(usage))) {
                if l < 1 << 60 {
                    let free = l.saturating_sub(u.saturating_sub(page_cache(&base))) / (1 << 20);
                    room = Some(room.map_or(free, |r| r.min(free)));
                }
                break;
            }
        }
    }
    Some(room.map_or(system / 1024, |r| r.min(system / 1024)))
}

/// The bytes of file pages a control group's usage counts (`memory.stat`:
/// `active_file` and `inactive_file`, v1's hierarchical `total_` ones when
/// it has them).
fn page_cache(group: &std::path::Path) -> u64 {
    let stat = std::fs::read_to_string(group.join("memory.stat")).unwrap_or_default();
    let field = |name: &str| {
        stat.lines().find_map(|l| {
            let (key, value) = l.split_once(' ')?;
            (key == name).then(|| value.trim().parse::<u64>().ok()).flatten()
        })
    };
    let pages = |name: &str| field(&format!("total_{name}")).or_else(|| field(name)).unwrap_or(0);
    pages("active_file") + pages("inactive_file")
}

/// The output directory a build writes into by default, beside the sources.
pub const OUT_DIR_NAME: &str = "graphlore-out";
/// The output directory graphify and graphlore before 0.9.0 wrote: still left
/// out of the walk, and graphlore moves it to [`OUT_DIR_NAME`] before a build.
pub const LEGACY_OUT_DIR_NAME: &str = "graphify-out";
/// Where graphlore keeps the names given to communities.
pub const LABELS_FILE: &str = ".graphlore_labels.json";
/// The name graphify gave that file, read when the new one is not there.
pub const LEGACY_LABELS_FILE: &str = ".graphify_labels.json";

fn read_json(path: &std::path::Path) -> Option<Value> {
    let text = std::fs::read(path).ok()?;
    serde_json::from_slice(&text).ok()
}

/// `{community id: name}`; anything else in the file is left out.
fn read_labels(path: &std::path::Path) -> Option<std::collections::BTreeMap<String, String>> {
    let v = read_json(path)?;
    Some(
        v.as_object()?
            .iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
            .collect(),
    )
}

/// The saved names at `path` (a [`LABELS_FILE`]), else in the
/// [`LEGACY_LABELS_FILE`] beside it.
fn read_saved_labels(path: &std::path::Path) -> Option<std::collections::BTreeMap<String, String>> {
    if path.exists() {
        return read_labels(path);
    }
    read_labels(&path.with_file_name(LEGACY_LABELS_FILE))
}

fn write_labels(
    path: &std::path::Path,
    labels: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    graph::write::write_atomic(path, &json!(labels))
}

/// Build and write the graph; the report says what was read and left out.
pub fn build(opts: &BuildOptions) -> Result<BuildReport, String> {
    let built = build_inner(opts, false).map(|(_, r)| r);
    // (the build's memory, all let go, handed back: the process that asked
    // for the build goes on without it)
    measure::trim();
    built
}

/// Detect the communities of the graph.json at `path` again and rewrite it, as
/// `build` would (ids kept from the graph's own, stale saved names dropped),
/// with `resolution`, or the one the graph was detected with.
pub fn cluster(
    path: &std::path::Path,
    resolution: Option<f64>,
) -> Result<community::CommunityReport, String> {
    community::resolution(resolution, None)?;
    let mut graph = read_json(path).ok_or_else(|| format!("cannot read {}", path.display()))?;
    let prev = community::Previous::from_graph(&graph);
    let resolution = community::resolution(resolution, Some(&prev))?;
    let labels_path = path.parent().map(|d| d.join(LABELS_FILE));
    let saved = labels_path.as_deref().and_then(read_saved_labels);
    let obj = graph.as_object_mut().ok_or("graph.json is not an object")?;
    let links = obj.get("links").or_else(|| obj.get("edges")).cloned().unwrap_or(json!([]));
    let links = links.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut nodes = match obj.remove("nodes") {
        Some(Value::Array(nodes)) => nodes,
        _ => return Err("graph.json has no node list".into()),
    };
    let out = community::detect(&mut nodes, links, &prev, saved.as_ref(), resolution);
    obj.insert("nodes".into(), Value::Array(nodes));
    let meta = obj.entry("graph").or_insert_with(|| json!({}));
    if let Some(meta) = meta.as_object_mut() {
        meta.insert("communities".into(), out.header);
        if meta.get("engine").and_then(Value::as_str) == Some("graphlore") {
            meta.insert("schema_version".into(), json!(SCHEMA_VERSION));
        }
    }
    graph::write::write_atomic(path, &graph)?;
    if let (Some(lp), Some(labels)) = (&labels_path, &out.labels) {
        write_labels(lp, labels)?;
    }
    Ok(out.report)
}

/// The facts of one file, its language detected from `rel`.
pub fn file_facts(src: &[u8], rel: &str) -> FileFacts {
    parse::facts_for_source(rel, src, Some(DEFAULT_PARSE_TIMEOUT))
}

/// `file_facts` with the Cargo features of the file's crate on (a Rust
/// file read as a build does, `rust_features`): what a caller that has the
/// crate's `Cargo.toml` at hand reads.
pub fn file_facts_with_features(src: &[u8], rel: &str, features: &[String]) -> FileFacts {
    if features.is_empty() {
        return file_facts(src, rel);
    }
    let set = features.iter().map(|f| format!("{}{f}", lang::rust::FEATURE_PREFIX)).collect();
    parse::with_shadowed(std::sync::Arc::new(set), || file_facts(src, rel))
}

/// The features a build of the crate with no flags turns on, from its
/// `Cargo.toml` (`default` and what it lists).
pub fn cargo_default_features(cargo_toml: &str) -> Vec<String> {
    lang::rust::default_features(cargo_toml)
}

/// `spans._spans_treesitter`'s answer for one file:
/// `(region_start, end_line, def_line, qualname)` per definition, source order.
pub fn file_spans(src: &[u8], rel: &str) -> Vec<(u32, u32, u32, String)> {
    file_facts(src, rel)
        .defs
        .into_iter()
        // (a block is a scope of the resolver's, no definition; nor is a
        // variable only this grammar took for a function's declaration)
        .filter(|d| !d.extra && !d.block && !d.unspanned)
        .map(|d| (d.region_start, d.end_line, d.def_line, d.qualname))
        .collect()
}

/// `file_spans`'s answer without the rest of the file's facts: the same
/// spans, for a caller that wants only them (graphlore's span engine).
pub fn definition_spans(src: &[u8], rel: &str) -> Vec<(u32, u32, u32, String)> {
    parse::defs_for_source(rel, src, Some(DEFAULT_PARSE_TIMEOUT))
        .into_iter()
        .filter(|d| !d.extra && !d.block && !d.unspanned)
        .map(|d| (d.region_start, d.end_line, d.def_line, d.qualname))
        .collect()
}

/// `review._treesitter_bodies`'s answer for one file, the hub's `bodies`:
/// `(def line, sha1 of the body's skeleton in hex, body lines)`, by line.
pub fn body_fingerprints(src: &[u8], rel: &str) -> Vec<(u32, String, u32)> {
    parse::bodies_for_source(rel, src, Some(DEFAULT_PARSE_TIMEOUT))
        .into_iter()
        .map(|(line, digest, lines)| (line, bodies::hex(&digest), lines))
        .collect()
}

/// `(language, extensions)` for every language a module reads.
pub fn languages() -> Vec<(&'static str, Vec<&'static str>)> {
    lang::SPECS.iter().map(|s| (s.name, s.extensions.to_vec())).collect()
}

#[cfg(test)]
mod memory_tests {
    /// Cutting the facts' vectors back to their contents changes nothing
    /// they say: the cache's bytes are the same, and no room is left over.
    #[test]
    fn shrunk_facts_say_what_they_said() {
        let src = b"class A {\n  void f(int a, String b) { g(a); h(b, a); int x = 1; int y = x; }\n  void g(int a) {}\n  void h(String s, int n) { f(n, s); }\n}\n";
        let mut facts =
            super::parse::file_facts("A.java", src, Some(super::Lang::Java), None, None);
        assert!(!facts.refs.is_empty() && !facts.locals.is_empty());
        let before = super::cache::facts_hash(&facts);
        let bytes = bincode::serialize(&facts).unwrap();
        facts.shrink();
        assert_eq!(super::cache::facts_hash(&facts), before);
        assert_eq!(bincode::serialize(&facts).unwrap(), bytes);
        assert_eq!(facts.refs.capacity(), facts.refs.len());
        assert_eq!(facts.locals.capacity(), facts.locals.len());
        assert_eq!(facts.defs.capacity(), facts.defs.len());
    }

    /// A control group's file pages, v1's hierarchical counters first.
    #[test]
    fn the_page_cache_is_read_from_the_groups_stat() {
        let dir = std::env::temp_dir().join(format!("graphlore-cgroup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stat = dir.join("memory.stat");
        // cgroup v2
        std::fs::write(&stat, "anon 900\nfile 300\nactive_file 100\ninactive_file 200\n").unwrap();
        assert_eq!(super::page_cache(&dir), 300);
        // cgroup v1: the group's own, then the hierarchy's
        std::fs::write(
            &stat,
            "cache 50\nactive_file 10\ninactive_file 20\ntotal_active_file 1000\ntotal_inactive_file 2000\n",
        )
        .unwrap();
        assert_eq!(super::page_cache(&dir), 3000);
        std::fs::remove_file(&stat).unwrap();
        assert_eq!(super::page_cache(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
