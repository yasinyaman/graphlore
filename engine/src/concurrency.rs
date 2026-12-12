//! Concurrency context: where in a file code runs on another thread, under a
//! lock, or in an unsafe block, read off the syntax alone.
//!
//! Go, Java, C# and Rust write each of these out: `go f()`, `new Thread(…)`,
//! `Task.Run(…)`, `thread::spawn(…)`; `mu.Lock()`, `synchronized`, `lock`,
//! `let g = m.lock()`; `unsafe { … }`. The walk keeps them as byte ranges of
//! the file (`FileFacts::sync_ranges`), and the resolver asks a use's byte:
//! a `reads` / `writes` edge says whether its sites run in a spawned closure
//! (`concurrent`), all under a lock (`locked`) or in unsafe code (`unsafe`),
//! and a call of a function handed to a spawn is also a `spawns` edge.
//!
//! What it does not know: which lock (only that one is held, as RacerD's
//! first abstraction), what a lock taken in a caller covers, a function run
//! by a library on another thread without a spawn written here, and aliases.
//! A state declared with a type that synchronizes itself (a mutex, an
//! atomic, a channel, a concurrent collection, a thread-local, `volatile`)
//! says so on its node (`sync`), and Java's `@GuardedBy("x")` as
//! `guarded_by`.

use tree_sitter::Node;

use crate::generic::{kids, prefix, text};
use crate::lang::Lang;
use crate::parse::{Fields, Kinds};

/// The edge from a definition to a function it runs on another thread,
/// goroutine or task: derived from the call beside it, so community
/// detection does not weigh it again.
pub const RELATION: &str = "spawns";

/// The range is the body of a closure that runs on another thread, goroutine
/// or task.
pub const SPAWNED: u8 = 1;
/// The range runs with a lock held.
pub const LOCKED: u8 = 2;
/// The range is unsafe code.
pub const UNSAFE: u8 = 4;
/// The range names a function handed to a spawn (`go worker()`,
/// `thread::spawn(worker)`, `Task.Run(Work)`).
pub const SPAWN_SITE: u8 = 8;
const CTX_SHIFT: u8 = 4;
const CTX_MASK: u8 = 0b11 << CTX_SHIFT;
pub const GOROUTINE: u8 = 1 << CTX_SHIFT;
pub const THREAD: u8 = 2 << CTX_SHIFT;
pub const TASK: u8 = 3 << CTX_SHIFT;

/// The languages whose concurrency the walk reads.
pub fn reads(lang: Option<Lang>) -> bool {
    matches!(lang, Some(Lang::Go | Lang::Java | Lang::CSharp | Lang::Rust))
}

/// What runs where: `goroutine`, `thread` or `task`, from a flag's bits.
pub fn ctx_name(bits: u8) -> Option<&'static str> {
    match bits & CTX_MASK {
        GOROUTINE => Some("goroutine"),
        THREAD => Some("thread"),
        TASK => Some("task"),
        _ => None,
    }
}

/// The flags of a use at `byte`: `SPAWNED` (with what runs it) when the
/// innermost spawned closure around holds it, `LOCKED` when a lock taken
/// inside that closure (or, with none, anywhere around) holds it, `UNSAFE`
/// when unsafe code holds it. A lock taken around a spawn does not cover
/// what the spawned closure does: it runs after.
pub fn flags_at(ranges: &[(usize, usize, u8)], byte: usize) -> u8 {
    let around = |&&(lo, hi, _): &&(usize, usize, u8)| lo <= byte && byte < hi;
    let spawned = ranges
        .iter()
        .filter(around)
        .filter(|(_, _, f)| f & SPAWNED != 0)
        .max_by_key(|(lo, _, _)| *lo);
    let from = spawned.map_or(0, |(lo, _, _)| *lo);
    let mut out = spawned.map_or(0, |(_, _, f)| SPAWNED | (f & CTX_MASK));
    if ranges.iter().filter(around).any(|(lo, _, f)| f & LOCKED != 0 && *lo >= from) {
        out |= LOCKED;
    }
    if ranges.iter().filter(around).any(|(_, _, f)| f & UNSAFE != 0) {
        out |= UNSAFE;
    }
    out
}

/// What runs a function called or named at `byte` on another thread: a
/// function handed to a spawn, or one called inside a spawned closure.
pub fn spawn_at(ranges: &[(usize, usize, u8)], byte: usize) -> Option<&'static str> {
    if let Some((_, _, f)) = ranges
        .iter()
        .filter(|(lo, hi, f)| *lo <= byte && byte < *hi && f & SPAWN_SITE != 0)
        .max_by_key(|(lo, _, _)| *lo)
    {
        return ctx_name(*f);
    }
    let f = flags_at(ranges, byte);
    (f & SPAWNED != 0).then(|| ctx_name(f)).flatten()
}

/// Edge flags of two sites of one edge: spawned or unsafe if either is,
/// locked only if both are (Eraser's lockset intersection, as a boolean).
pub fn merge(a: u8, b: u8) -> u8 {
    let ctx = if a & CTX_MASK != 0 { a & CTX_MASK } else { b & CTX_MASK };
    ((a | b) & (SPAWNED | UNSAFE)) | (a & b & LOCKED) | ctx
}

/// The ranges of one file, gathered node by node in the walk's order.
#[derive(Default)]
pub struct Walk {
    pub ranges: Vec<(usize, usize, u8)>,
}

impl Walk {
    pub fn visit(&mut self, n: Node, src: &[u8], lang: Option<Lang>) {
        match lang {
            Some(Lang::Go) => self.go(n, src),
            Some(Lang::Java) => self.java(n, src),
            Some(Lang::CSharp) => self.csharp(n, src),
            Some(Lang::Rust) => self.rust(n, src),
            _ => {}
        }
    }

    fn add(&mut self, n: Node, flags: u8) {
        self.ranges.push((n.start_byte(), n.end_byte(), flags));
    }

    fn go(&mut self, n: Node, src: &[u8]) {
        match n.kind_str() {
            // `go f(x)`, `go func() { … }()`
            "go_statement" => {
                let Some(call) = kids(n).into_iter().find(|c| c.kind_str() == "call_expression")
                else {
                    return;
                };
                let Some(func) = call.by_field("function") else { return };
                if func.kind_str() == "func_literal" {
                    if let Some(body) = func.by_field("body") {
                        self.add(body, SPAWNED | GOROUTINE);
                    }
                } else {
                    self.ranges.push((call.start_byte(), func.end_byte(), SPAWN_SITE | GOROUTINE));
                }
            }
            "statement_list" | "block" => self.paired_locks(n, src, Lang::Go),
            _ => {}
        }
    }

    fn java(&mut self, n: Node, src: &[u8]) {
        match n.kind_str() {
            "synchronized_statement" => {
                if let Some(body) = n.by_field("body") {
                    self.add(body, LOCKED);
                }
            }
            "method_declaration" => {
                let synchronized = kids(n).into_iter().any(|c| {
                    c.kind_str() == "modifiers"
                        && text(c, src).split_whitespace().any(|w| w == "synchronized")
                });
                if let (true, Some(body)) = (synchronized, n.by_field("body")) {
                    self.add(body, LOCKED);
                }
            }
            "object_creation_expression" => {
                let ty = n.by_field("type").map(|t| text(t, src)).unwrap_or_default();
                if ty == "Thread" || ty.ends_with(".Thread") {
                    self.java_args(n.by_field("arguments"), THREAD);
                }
            }
            "method_invocation" => {
                let name = n.by_field("name").map(|t| text(t, src)).unwrap_or_default();
                let object = n.by_field("object").map(|t| text(t, src)).unwrap_or_default();
                let ctx = match name.as_str() {
                    "runAsync" | "supplyAsync" if object.ends_with("CompletableFuture") => TASK,
                    "startVirtualThread" | "start" | "unstarted"
                        if object == "Thread" || object.starts_with("Thread.of") =>
                    {
                        THREAD
                    }
                    "submit"
                    | "execute"
                    | "schedule"
                    | "scheduleAtFixedRate"
                    | "scheduleWithFixedDelay"
                    | "invokeAll"
                    | "invokeAny"
                        if executor_like(&object) =>
                    {
                        TASK
                    }
                    _ => return,
                };
                self.java_args(n.by_field("arguments"), ctx);
            }
            "block" => self.paired_locks(n, src, Lang::Java),
            _ => {}
        }
    }

    /// A lambda among `args` runs elsewhere; a method reference names what does.
    fn java_args(&mut self, args: Option<Node>, ctx: u8) {
        for a in args.map(kids).unwrap_or_default() {
            match a.kind_str() {
                "lambda_expression" => {
                    if let Some(body) = a.by_field("body") {
                        self.add(body, SPAWNED | ctx);
                    }
                }
                "method_reference" => self.add(a, SPAWN_SITE | ctx),
                _ => {}
            }
        }
    }

    fn csharp(&mut self, n: Node, src: &[u8]) {
        match n.kind_str() {
            "lock_statement" => {
                if let Some(body) = kids(n).into_iter().rfind(|c| c.kind_str() == "block") {
                    self.add(body, LOCKED);
                }
            }
            "unsafe_statement" => self.add(n, UNSAFE),
            "method_declaration" | "constructor_declaration" | "operator_declaration" => {
                let Some(body) = n.by_field("body") else { return };
                let cs = kids(n);
                if cs.iter().any(|c| c.kind_str() == "modifier" && text(*c, src) == "unsafe") {
                    self.add(body, UNSAFE);
                }
                if cs.iter().any(|c| {
                    c.kind_str() == "attribute_list"
                        && text(*c, src).contains("MethodImplOptions.Synchronized")
                }) {
                    self.add(body, LOCKED);
                }
            }
            "invocation_expression" => {
                let f = n.by_field("function").map(|t| text(t, src)).unwrap_or_default();
                // (`Task.Run<int>(…)`: the type arguments are no part of the name)
                let f = f.split('<').next().unwrap_or("").trim();
                let ctx = if ["Task.Run", "Task.Factory.StartNew", "Factory.StartNew"]
                    .iter()
                    .any(|s| f == *s || f.ends_with(&format!(".{s}")))
                    || f.starts_with("Parallel.")
                {
                    TASK
                } else if f.starts_with("ThreadPool.") && f.contains("QueueUserWorkItem") {
                    THREAD
                } else {
                    return;
                };
                self.csharp_args(n.by_field("arguments"), ctx);
            }
            "object_creation_expression" => {
                let ty = n.by_field("type").map(|t| text(t, src)).unwrap_or_default();
                if ty == "Thread" || ty.ends_with(".Thread") {
                    self.csharp_args(n.by_field("arguments"), THREAD);
                }
            }
            "block" => self.paired_locks(n, src, Lang::CSharp),
            _ => {}
        }
    }

    /// A lambda or anonymous method among `args` runs elsewhere; a method
    /// group names what does.
    fn csharp_args(&mut self, args: Option<Node>, ctx: u8) {
        for a in args.map(kids).unwrap_or_default() {
            let Some(v) = (if a.kind_str() == "argument" { kids(a).pop() } else { Some(a) }) else {
                continue;
            };
            match v.kind_str() {
                "lambda_expression" => {
                    if let Some(body) = v.by_field("body") {
                        self.add(body, SPAWNED | ctx);
                    }
                }
                "anonymous_method_expression" => {
                    if let Some(body) = kids(v).into_iter().rfind(|c| c.kind_str() == "block") {
                        self.add(body, SPAWNED | ctx);
                    }
                }
                "identifier" | "member_access_expression" => self.add(v, SPAWN_SITE | ctx),
                _ => {}
            }
        }
    }

    fn rust(&mut self, n: Node, src: &[u8]) {
        match n.kind_str() {
            "unsafe_block" => self.add(n, UNSAFE),
            "function_item" => {
                let unsafe_fn = kids(n).into_iter().any(|c| {
                    c.kind_str() == "function_modifiers"
                        && text(c, src).split_whitespace().any(|w| w == "unsafe")
                });
                if let (true, Some(body)) = (unsafe_fn, n.by_field("body")) {
                    self.add(body, UNSAFE);
                }
            }
            "call_expression" => {
                let Some(func) = n.by_field("function") else { return };
                let name = text(func, src);
                let ctx = if func.kind_str() == "field_expression" {
                    // `s.spawn(|| …)` of a thread scope, `builder.spawn(…)`
                    match func.by_field("field").map(|f| text(f, src)) {
                        Some(f) if f == "spawn" => THREAD,
                        _ => return,
                    }
                } else {
                    let path: Vec<&str> = name.split("::").map(str::trim).collect();
                    match path.as_slice() {
                        [.., "thread", "spawn"] => THREAD,
                        ["rayon", "spawn"] | ["rayon", "spawn_fifo"] => THREAD,
                        [.., "spawn" | "spawn_blocking" | "spawn_local"] => TASK,
                        _ => return,
                    }
                };
                for a in n.by_field("arguments").map(kids).unwrap_or_default() {
                    match a.kind_str() {
                        "closure_expression" => {
                            if let Some(body) = a.by_field("body") {
                                self.add(body, SPAWNED | ctx);
                            }
                        }
                        "async_block" => self.add(a, SPAWNED | ctx),
                        "identifier" | "scoped_identifier" => self.add(a, SPAWN_SITE | ctx),
                        // `tokio::spawn(serve(conn))`: the future the call makes
                        "call_expression" => {
                            if let Some(f) = a.by_field("function") {
                                self.ranges.push((a.start_byte(), f.end_byte(), SPAWN_SITE | ctx));
                            }
                        }
                        _ => {}
                    }
                }
            }
            "block" => self.paired_locks(n, src, Lang::Rust),
            _ => {}
        }
    }

    /// The statements of a block between a lock taken and the same lock let
    /// go: `mu.Lock()` … `mu.Unlock()` (Go), `l.lock()` … a `try` whose
    /// `finally` calls `l.unlock()` (Java), `Monitor.Enter(o)` …
    /// `Monitor.Exit(o)` and `sem.Wait()` … `sem.Release()` (C#), `let g =
    /// m.lock()…;` to the end of the block or `drop(g)` (Rust). Go's `defer
    /// mu.Unlock()` holds it to the block's end.
    fn paired_locks(&mut self, n: Node, src: &[u8], lang: Lang) {
        let stmts = kids(n);
        for (i, s) in stmts.iter().enumerate() {
            let Some((release, needs_pair)) = taken(*s, src, lang) else { continue };
            let mut end = None;
            for t in &stmts[i + 1..] {
                let t_text = text(*t, src);
                if lang == Lang::Go && t.kind_str() == "defer_statement" {
                    continue;
                }
                if release.iter().any(|r| t_text.contains(r.as_str())) {
                    // let go by this statement: up to it, or through it
                    // when the release is inside (`try { … } finally { … }`)
                    let direct =
                        release.iter().any(|r| t_text.trim_start().starts_with(r.as_str()));
                    end = Some(if direct { t.start_byte() } else { t.end_byte() });
                    break;
                }
            }
            if end.is_none() && needs_pair {
                continue;
            }
            let lo = s.end_byte();
            let hi = end.unwrap_or(n.end_byte());
            if hi > lo {
                self.ranges.push((lo, hi, LOCKED));
            }
        }
    }
}

/// A statement that takes a lock: the texts that let it go, and whether it
/// counts only when one of those follows.
fn taken(s: Node, src: &[u8], lang: Lang) -> Option<(Vec<String>, bool)> {
    match lang {
        Lang::Go => {
            let c = call_of(s)?;
            let f = c.by_field("function").filter(|f| f.kind_str() == "selector_expression")?;
            let recv = text(f.by_field("operand")?, src);
            match text(f.by_field("field")?, src).as_str() {
                "Lock" => Some((vec![format!("{recv}.Unlock()")], false)),
                "RLock" => Some((vec![format!("{recv}.RUnlock()")], false)),
                _ => None,
            }
        }
        Lang::Java => {
            let c = call_of(s).filter(|c| c.kind_str() == "method_invocation")?;
            let name = text(c.by_field("name")?, src);
            let recv = text(c.by_field("object")?, src);
            matches!(name.as_str(), "lock" | "lockInterruptibly")
                .then(|| (vec![format!("{recv}.unlock()")], false))
        }
        Lang::CSharp => {
            let c = call_of(s).filter(|c| c.kind_str() == "invocation_expression")?;
            let f = text(c.by_field("function")?, src);
            if f == "Monitor.Enter" || f.ends_with(".Monitor.Enter") {
                let arg = c.by_field("arguments").and_then(|a| kids(a).into_iter().next())?;
                let recv = text(arg, src);
                return Some((vec![format!("Monitor.Exit({recv})")], false));
            }
            let (recv, method) = f.rsplit_once('.')?;
            matches!(method, "Wait" | "WaitAsync" | "WaitOne" | "EnterWriteLock" | "EnterReadLock")
                .then(|| {
                    let release = match method {
                        "EnterWriteLock" => "ExitWriteLock()",
                        "EnterReadLock" => "ExitReadLock()",
                        "WaitOne" => "ReleaseMutex()",
                        _ => "Release()",
                    };
                    (vec![format!("{recv}.{release}")], true)
                })
        }
        Lang::Rust => {
            if s.kind_str() != "let_declaration" {
                return None;
            }
            let value = text(s.by_field("value")?, src);
            regex_guard().find(prefix(&value, 400))?;
            let name = text(s.by_field("pattern")?, src);
            Some((vec![format!("drop({name})")], false))
        }
        _ => None,
    }
}

/// The call an expression statement makes (`mu.Lock();`, `await sem.WaitAsync();`).
fn call_of(s: Node<'_>) -> Option<Node<'_>> {
    if s.kind_str() != "expression_statement" {
        return None;
    }
    let e = kids(s).into_iter().next()?;
    if e.kind_str() == "await_expression" {
        return kids(e).into_iter().next();
    }
    Some(e)
}

fn regex_guard() -> &'static regex::Regex {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"\.(lock|write|read)\(\s*\)").unwrap())
}

/// A receiver that names an executor (`executor`, `pool`, `Executors.…`):
/// `submit` / `execute` on anything else (a `JdbcTemplate`, a transaction
/// template) runs its callback where it is called.
fn executor_like(object: &str) -> bool {
    let last = object.rsplit('.').next().unwrap_or(object).to_ascii_lowercase();
    object.starts_with("Executors.")
        || last.contains("executor")
        || last.contains("threadpool")
        || last.contains("scheduler")
        || last.ends_with("pool")
        || matches!(last.as_str(), "es" | "ses" | "ex" | "exec")
}

/// The synchronization a state's declaration writes: its type or value (`sync.Mutex`,
/// `AtomicLong`, `chan int`, `new ConcurrentHashMap<>()`, `Mutex<T>`), a
/// thread-local, or `volatile`; and Java's `@GuardedBy("lock")`. `decl` is the
/// declaration's node: the definition's own node and its declaration around
/// (the field declaration that carries the modifiers).
pub fn sync_of(decl: Node, src: &[u8]) -> (Option<&'static str>, Option<String>) {
    use std::sync::OnceLock;
    static KINDS: OnceLock<Vec<(&'static str, regex::Regex)>> = OnceLock::new();
    static GUARD: OnceLock<regex::Regex> = OnceLock::new();
    let kinds = KINDS.get_or_init(|| {
        [
            (
                "thread_local",
                r"thread_local!|\bThreadLocal\b|\[\s*ThreadStatic\s*\]|\bAsyncLocal<|\bThreadLocal<",
            ),
            ("atomic", r"\batomic\.\w+|\bAtomic[A-Z]\w*|\bInterlocked\b"),
            (
                "channel",
                r"\bchan\b|\bChannel<|\bmpsc::|\bSyncSender<|\bBlockingQueue\b|\bBlockingCollection<|\b\w+BlockingQueue\b|\bcrossbeam",
            ),
            (
                "mutex",
                r"\bsync\.(RW)?Mutex\b|\bsync\.WaitGroup\b|\bsync\.Cond\b|\bMutex\b|\bRwLock\b|\bReentrant(ReadWrite)?Lock\b|\bStampedLock\b|\bReaderWriterLockSlim\b|\bSemaphoreSlim\b|\bSemaphore\b|\bCountDownLatch\b|\bCyclicBarrier\b|\bLock\b",
            ),
            (
                "concurrent",
                r"\bConcurrent[A-Z]\w*|\bsync\.Map\b|\bDashMap\b|\bCopyOnWrite[A-Z]\w*|\bCollections\.synchronized\w+",
            ),
            ("once", r"\bsync\.Once\b|\bOnceLock\b|\bOnceCell\b|\bLazyLock\b|\bLazy<|lazy_static!"),
            ("volatile", r"\bvolatile\b"),
        ]
        .into_iter()
        .map(|(k, re)| (k, regex::Regex::new(re).unwrap()))
        .collect()
    });
    let t = text(decl, src);
    let t = prefix(&t, 400);
    let guard = GUARD
        .get_or_init(|| regex::Regex::new(r#"@GuardedBy\(\s*"([^"]+)"\s*\)"#).unwrap())
        .captures(t)
        .map(|c| c[1].to_string());
    (kinds.iter().find(|(_, re)| re.is_match(t)).map(|(k, _)| *k), guard)
}

/// The declaration a state definition's node sits in: the field, static or
/// variable declaration that carries its modifiers and type.
pub fn declaration_of(n: Node) -> Node {
    const DECLS: &[&str] = &[
        "field_declaration",
        "static_item",
        "const_item",
        "var_declaration",
        "const_declaration",
        "var_spec",
        "property_declaration",
        "event_field_declaration",
        "variable_declaration",
        "local_variable_declaration",
    ];
    let mut best = n;
    let mut at = Some(n);
    for _ in 0..4 {
        let Some(x) = at else { break };
        if DECLS.contains(&x.kind_str()) {
            best = x;
        }
        at = x.parent();
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_around_a_spawn_does_not_hold_inside_it() {
        let ranges = vec![(0, 100, LOCKED), (10, 50, SPAWNED | GOROUTINE)];
        assert_eq!(flags_at(&ranges, 20), SPAWNED | GOROUTINE);
        assert_eq!(flags_at(&ranges, 60), LOCKED);
        let inner = vec![(10, 50, SPAWNED | THREAD), (20, 30, LOCKED)];
        assert_eq!(flags_at(&inner, 25), SPAWNED | THREAD | LOCKED);
    }

    #[test]
    fn locked_only_when_every_site_is() {
        assert_eq!(merge(LOCKED, LOCKED), LOCKED);
        assert_eq!(merge(LOCKED, 0), 0);
        assert_eq!(merge(SPAWNED | TASK, LOCKED), SPAWNED | TASK);
        assert_eq!(merge(UNSAFE | LOCKED, UNSAFE | LOCKED), UNSAFE | LOCKED);
    }

    #[test]
    fn names_of_what_runs() {
        assert_eq!(ctx_name(SPAWNED | GOROUTINE), Some("goroutine"));
        assert_eq!(ctx_name(SPAWN_SITE | TASK), Some("task"));
        assert_eq!(ctx_name(LOCKED), None);
    }

    #[test]
    fn executors_by_their_names() {
        assert!(executor_like("executor"));
        assert!(executor_like("this.executorService"));
        assert!(executor_like("pool"));
        assert!(executor_like("Executors.newCachedThreadPool()"));
        assert!(!executor_like("jdbcTemplate"));
        assert!(!executor_like("transactionTemplate"));
    }
}
