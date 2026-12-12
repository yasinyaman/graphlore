//! Measurements of a build's memory, behind environment variables: nothing
//! here changes what a build writes (`docs/internals.md`, "Measuring a
//! build's memory").
//!
//! - `GRAPHLORE_TRACE_STATS=1`: on stderr, the resident memory and the heap
//!   in use at each step (`rss`), and what the facts, the assembled graph and
//!   the resolver's tables hold (`facts`, `assembled`, `tables`).
//! - `GRAPHLORE_STOP_AFTER=parse|reread|assemble|indexes`: the build ends
//!   after that step with its report (no graph), having written the facts
//!   cache when it has an `out` (from `reread` on), so that the next attempt
//!   reads the facts from there.

use crate::facts::{Def, FileFacts, Local, ParamFact, RefFact};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// `GRAPHLORE_TRACE_STATS=1`.
pub(crate) fn on() -> bool {
    std::env::var("GRAPHLORE_TRACE_STATS").is_ok_and(|v| v == "1")
}

/// Where `GRAPHLORE_STOP_AFTER` ends a build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stop {
    Parse,
    Reread,
    Assemble,
    Indexes,
}

impl Stop {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Stop::Parse => "parse",
            Stop::Reread => "reread",
            Stop::Assemble => "assemble",
            Stop::Indexes => "indexes",
        }
    }
}

/// The step `GRAPHLORE_STOP_AFTER` names, if any.
pub(crate) fn stop_after() -> Option<Stop> {
    match std::env::var("GRAPHLORE_STOP_AFTER").ok()?.as_str() {
        "parse" => Some(Stop::Parse),
        "reread" => Some(Stop::Reread),
        "assemble" => Some(Stop::Assemble),
        "indexes" => Some(Stop::Indexes),
        _ => None,
    }
}

/// Whether the build ends after `step`.
pub(crate) fn stops_at(step: Stop) -> bool {
    stop_after() == Some(step)
}

/// The heap the allocator has handed out and not had back, in MB (glibc's
/// `mallinfo2`; None elsewhere). Resident memory less this is what the
/// allocator holds free.
pub(crate) fn heap_mb() -> Option<u64> {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        #[repr(C)]
        struct MallInfo2 {
            arena: usize,
            ordblks: usize,
            smblks: usize,
            hblks: usize,
            hblkhd: usize,
            usmblks: usize,
            fsmblks: usize,
            uordblks: usize,
            fordblks: usize,
            keepcost: usize,
        }
        extern "C" {
            fn mallinfo2() -> MallInfo2;
        }
        // SAFETY: mallinfo2 takes nothing and returns a plain struct
        let m = unsafe { mallinfo2() };
        Some(((m.uordblks + m.hblkhd) / (1 << 20)) as u64)
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        None
    }
}

/// Hands the heap glibc holds free back to the system (`malloc_trim(0)`:
/// every arena's free pages, not only the top of the main one). glibc keeps
/// what a thread freed in that thread's arena, and the reader threads' arenas
/// are no use to the thread that resolves: without this, what parsing and
/// the facts read again let go stays resident to the end of the build. Not a
/// measurement: called where a build has just let go of much. Nothing on
/// other targets.
pub(crate) fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> std::os::raw::c_int;
        }
        // SAFETY: malloc_trim takes a padding and touches only free memory
        unsafe {
            malloc_trim(0);
        }
    }
}

/// The process's address space and its peak, in MB: `VmSize` and `VmPeak`
/// (what `prlimit --as` limits, and more than is resident).
pub(crate) fn address_mb() -> Option<[u64; 2]> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| {
        status.lines().find_map(|l| {
            let kb: u64 =
                l.strip_prefix(name)?.trim().trim_end_matches("kB").trim().parse().ok()?;
            Some(kb / 1024)
        })
    };
    Some([field("VmSize:")?, field("VmPeak:")?])
}

/// Resident memory now, and the heap in use, in MB, on stderr with `what`.
pub(crate) fn rss(what: &str) {
    if !on() {
        return;
    }
    let rss = crate::memory_mb().map_or(0, |m| m[0]);
    match heap_mb() {
        Some(h) => eprintln!("rss {what}: {rss} MB (heap in use {h} MB)"),
        None => eprintln!("rss {what}: {rss} MB"),
    }
}

fn mb(bytes: usize) -> String {
    format!("{:.1} MB", bytes as f64 / (1 << 20) as f64)
}

/// One kind of fact: how many, their size in place and in their vectors'
/// spare room, and the bytes they serialize to (the strings and lists they
/// own, without the allocator's rounding).
#[derive(Default)]
struct Tally {
    count: usize,
    spare: usize,
    content: usize,
}

impl Tally {
    fn add<T: Serialize>(&mut self, items: &Vec<T>) {
        self.count += items.len();
        self.spare += (items.capacity() - items.len()) * std::mem::size_of::<T>();
        self.content += items.iter().map(|x| serialized(x)).sum::<usize>();
    }

    fn line<T>(&self, name: &str) -> String {
        let each = std::mem::size_of::<T>();
        format!(
            "{name:>8}: {:>10} x {each:>4} B in place = {:>10}, spare room {:>10}, serialized {:>10}",
            self.count,
            mb(self.count * each),
            mb(self.spare),
            mb(self.content),
        )
    }
}

fn serialized<T: Serialize>(x: &T) -> usize {
    bincode::serialized_size(x).map_or(0, |n| n as usize)
}

/// For each field of a kind of fact, how many of a sample hold a value that
/// is not the empty one (None, false, 0, "", []).
#[derive(Default)]
struct Fields {
    seen: usize,
    set: BTreeMap<String, usize>,
}

impl Fields {
    fn add<T: Serialize>(&mut self, x: &T) {
        let Ok(Value::Object(m)) = serde_json::to_value(x) else { return };
        self.seen += 1;
        for (k, v) in m {
            let empty = match &v {
                Value::Null => true,
                Value::Bool(b) => !b,
                Value::Number(n) => n.as_f64() == Some(0.0),
                Value::String(s) => s.is_empty(),
                Value::Array(a) => a.is_empty(),
                Value::Object(o) => o.is_empty(),
            };
            *self.set.entry(k).or_default() += usize::from(!empty);
        }
    }

    fn line(&self, name: &str) -> String {
        let mut rows: Vec<(&String, &usize)> = self.set.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let rows: Vec<String> = rows
            .iter()
            .map(|(k, n)| format!("{k} {:.1}%", 100.0 * **n as f64 / self.seen.max(1) as f64))
            .collect();
        format!("{name} fields set (of {} sampled): {}", self.seen, rows.join(", "))
    }
}

/// What the files' facts hold, on stderr: per kind of fact, the count, the
/// bytes in place, the vectors' spare room and the serialized bytes; every
/// 16th file's facts for how often each field is set.
pub(crate) fn facts(files: &[FileFacts], when: &str) {
    if !on() {
        return;
    }
    let (mut defs, mut refs, mut locals, mut params, mut hints, mut imports) = (
        Tally::default(),
        Tally::default(),
        Tally::default(),
        Tally::default(),
        Tally::default(),
        Tally::default(),
    );
    let (mut def_f, mut ref_f, mut local_f, mut param_f) =
        (Fields::default(), Fields::default(), Fields::default(), Fields::default());
    let mut all = 0usize;
    for (i, f) in files.iter().enumerate() {
        all += serialized(f);
        defs.add(&f.defs);
        refs.add(&f.refs);
        locals.add(&f.locals);
        imports.add(&f.imports);
        for d in &f.defs {
            params.add(&d.plist);
        }
        for r in &f.refs {
            hints.add(&r.hints);
        }
        if i % 16 == 0 {
            f.defs.iter().for_each(|d| def_f.add(d));
            f.refs.iter().for_each(|r| ref_f.add(r));
            f.locals.iter().for_each(|l| local_f.add(l));
            f.defs.iter().flat_map(|d| &d.plist).for_each(|p| param_f.add(p));
        }
    }
    eprintln!(
        "facts {when}: {} files, {} each in place ({}), {} serialized",
        files.len(),
        std::mem::size_of::<FileFacts>(),
        mb(std::mem::size_of_val(files)),
        mb(all),
    );
    eprintln!("facts {when}: {}", defs.line::<Def>("defs"));
    eprintln!("facts {when}: {}", refs.line::<RefFact>("refs"));
    eprintln!("facts {when}: {}", locals.line::<Local>("locals"));
    eprintln!("facts {when}: {}", params.line::<ParamFact>("params"));
    eprintln!("facts {when}: {}", hints.line::<crate::facts::ArgFact>("hints"));
    eprintln!("facts {when}: {}", imports.line::<crate::facts::ImportFact>("imports"));
    eprintln!("facts {when}: {}", def_f.line("Def"));
    eprintln!("facts {when}: {}", ref_f.line("RefFact"));
    eprintln!("facts {when}: {}", local_f.line("Local"));
    eprintln!("facts {when}: {}", param_f.line("ParamFact"));
}

/// What the assembled graph holds, on stderr: nodes and links, and the
/// bytes of the ids the files' hubs and definitions keep.
pub(crate) fn assembled(asm: &crate::graph::assemble::Assembled) {
    if !on() {
        return;
    }
    let ids: usize = asm.hubs.iter().map(|id| id.len()).sum::<usize>()
        + asm.def_ids.iter().flatten().flatten().map(|id| id.len()).sum::<usize>();
    let named = asm.hubs.len() + asm.def_ids.iter().flatten().flatten().count();
    let link_bytes: usize = asm.links.iter().map(|l| l.source.len() + l.target.len()).sum();
    eprintln!(
        "assembled: {} nodes, {} containment links ({} of ids), {named} ids of files and definitions ({} of text, {:.0} B each)",
        asm.nodes.len(),
        asm.links.len(),
        mb(link_bytes),
        mb(ids),
        ids as f64 / named.max(1) as f64,
    );
}

/// The sizes of a table, for `tables`.
pub(crate) fn table(name: &str, len: usize) -> String {
    format!("{name} {len}")
}

/// The resolver's tables after its main loop, on stderr.
pub(crate) fn tables(rows: &[String]) {
    if on() {
        eprintln!("resolver tables: {}", rows.join(", "));
    }
}

/// How many edges the resolver gave before one was kept per (source,
/// target, relation), and after; the bytes of their ids.
pub(crate) fn edges(before: usize, after: usize, id_bytes: usize) {
    if on() {
        eprintln!("resolved edges: {before} given, {after} kept, {} of ids kept", mb(id_bytes));
    }
}
