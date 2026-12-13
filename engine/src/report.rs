//! What a build reports back: counts per language and everything it left out.

use std::collections::BTreeMap;

use serde::Serialize;

/// Lists in the report are cut to this many entries; the counts stay whole.
pub const SAMPLE: usize = 20;

#[derive(Default, Serialize)]
pub struct LangStats {
    pub files: usize,
    pub definitions: usize,
    /// Files with an ERROR or MISSING node, whether or not a definition was lost.
    pub parse_errors: usize,
    /// Source-level function definitions the parser did not recover.
    pub not_recovered: usize,
    pub not_recovered_files: usize,
}

#[derive(Serialize)]
pub struct NotRecovered {
    pub language: String,
    pub path: String,
    pub line: u32,
    pub name: String,
}

#[derive(Default, Serialize)]
pub struct BuildReport {
    pub engine: &'static str,
    pub engine_version: &'static str,
    pub schema_version: u32,
    pub root: String,
    pub out: String,
    pub nodes: usize,
    pub edges: usize,
    pub files: usize,
    pub documents: usize,
    pub definitions: usize,
    pub headings: usize,
    /// `documents` edges: a document naming one definition of the project.
    pub doc_links: usize,
    pub languages: BTreeMap<String, LangStats>,
    /// Every unrecovered definition, sorted by language, path and line. Unlike
    /// the diagnostic samples this is not truncated: verbose output lists all.
    pub not_recovered: Vec<NotRecovered>,
    /// Source files with an extension graphlore knows but no module reads.
    pub not_read: BTreeMap<String, usize>,
    pub too_large: Vec<String>,
    pub too_large_count: usize,
    /// Go `vendor/` directories left out (`read_vendor` reads them), and the
    /// source files in them.
    pub vendored_skipped: Vec<String>,
    pub vendored_skipped_count: usize,
    /// Source files and documents git tracks under a hidden path (a name
    /// that starts with a dot): the walk never enters one.
    pub hidden_skipped: Vec<String>,
    pub hidden_skipped_count: usize,
    pub unreadable: Vec<String>,
    pub unreadable_count: usize,
    pub timed_out: Vec<String>,
    pub timed_out_count: usize,
    pub non_utf8_paths: usize,
    pub id_collisions: usize,
    /// Edges by relation, inferred and unresolved counts, per language family.
    pub resolution: BTreeMap<String, crate::resolve::ResolveStats>,
    pub communities: crate::community::CommunityReport,
    pub incremental: Incremental,
    pub state: StateReport,
    pub http: HttpReport,
    /// The definitions that share state, paired up (`coupling.rs`).
    pub coupling: crate::coupling::CouplingReport,
    /// What the package manifests declare (`manifests.rs`).
    pub manifests: crate::manifests::ManifestReport,
    /// The comments that state a reason, and the records code cites.
    #[serde(default)]
    pub rationale: crate::rationale::RationaleReport,
    /// The tables and views the `.sql` files define (`sql.rs`).
    #[serde(default)]
    pub sql: crate::sql::SqlReport,
    /// Milliseconds per phase: walk, parse, assemble, resolve, communities, write, cache.
    pub phases_ms: BTreeMap<&'static str, u128>,
    /// After each phase, the process's resident memory and its peak so far,
    /// in MB (Linux only: read from /proc/self/status; empty elsewhere).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub memory_mb: BTreeMap<&'static str, [u64; 2]>,
    /// The address space after each phase and its peak (`VmSize`, `VmPeak`),
    /// in MB: what `prlimit --as` limits, more than is resident.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub address_mb: BTreeMap<&'static str, [u64; 2]>,
    /// How many files were read again with the names other files define
    /// (`reread_shadowed`).
    pub reread: usize,
    /// The step `GRAPHLORE_STOP_AFTER` ended the build at (a measurement:
    /// no graph was made).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_after: Option<&'static str>,
    /// How many workers resolved the files' references, and how many the
    /// cores and files allowed when the memory left took that down.
    pub resolve_workers: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolve_workers_wanted: Option<usize>,
    pub max_file_bytes: u64,
    pub elapsed_ms: u128,
}

/// Shared state: what definitions read and write besides calling each other.
#[derive(Default, Serialize)]
pub struct StateReport {
    /// Variables, fields and constants (nodes).
    pub state_nodes: usize,
    pub reads: usize,
    pub writes: usize,
    /// Resource nodes by kind: env, file, table, event, key.
    pub resources: BTreeMap<String, usize>,
    /// Resources only one definition touches: no coupling, so no node.
    pub single_touch: usize,
    /// `reads` / `writes` edges whose sites run on
    /// another thread (`concurrent`), all hold a lock (`locked`), or run in
    /// unsafe code; `spawns` edges; state declared with a synchronizing type.
    pub concurrent: usize,
    pub locked: usize,
    #[serde(rename = "unsafe")]
    pub unsafe_: usize,
    pub spawns: usize,
    pub sync_state: usize,
}

/// Web routes and the HTTP calls that reach them.
#[derive(Default, Serialize)]
pub struct HttpReport {
    /// Route nodes, one per method and full path.
    pub routes: usize,
    pub by_framework: BTreeMap<String, usize>,
    /// Routes with part of a prefix named something whose value is unknown.
    pub prefix_unresolved: usize,
    /// Requests production code makes (`fetch`, `axios`, a generated SDK,
    /// `requests`, `httpx`, …).
    pub client_calls: usize,
    /// Of those, linked to a route of the project by `http_calls`.
    pub linked: usize,
    /// To a path no route has.
    pub unlinked: usize,
    /// To another host.
    pub external: usize,
    /// To a URL the source does not spell out.
    pub dynamic: usize,
    /// Requests in test code: counted, never linked.
    pub test_calls: usize,
    pub http_calls_edges: usize,
}

/// What an update reused from the facts cache.
#[derive(Default, Serialize)]
pub struct Incremental {
    /// A cache for this engine version and these options was found.
    pub cache: bool,
    /// Files whose facts came from the cache.
    pub reused: usize,
    /// Files parsed.
    pub parsed: usize,
    /// Cached files this build did not find.
    pub removed: usize,
    pub cache_written: bool,
    /// The facts cache was already this build's: nothing parsed, read
    /// again or gone, so it was not written again.
    pub cache_kept: bool,
    /// Files whose resolution was taken from the last build (their reads
    /// unchanged), and whether the resolution cache was written.
    pub resolve_reused: usize,
    pub resolve_cache_written: bool,
    pub resolve_cache_kept: bool,
    /// The previous graph's communities came from the copy in `cache/`, not
    /// from reading graph.json.
    pub previous_cached: bool,
}

pub fn sample(mut v: Vec<String>) -> (Vec<String>, usize) {
    let n = v.len();
    v.truncate(SAMPLE);
    (v, n)
}
