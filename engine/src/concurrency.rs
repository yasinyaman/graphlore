//! Concurrency context: where in a file code runs on another thread, under a
//! lock, or in an unsafe block, read off the syntax alone.
//!
//! Go, Java, C# and Rust write each of these out: `go f()`, `new Thread(…)`,
//! `Task.Run(…)`, `thread::spawn(…)`; `mu.Lock()`, `synchronized`, `lock`,
//! `let g = m.lock()`; `unsafe { … }`. C and C++ write them as library
//! calls: `pthread_create(&t, 0, worker, arg)`, `std::thread t(worker)`;
//! `pthread_mutex_lock(&m)` … `pthread_mutex_unlock(&m)`,
//! `std::lock_guard<std::mutex> g(m)`. Python, Kotlin, Scala, Swift, Ruby,
//! JavaScript and PHP hand a closure to a library call:
//! `threading.Thread(target=f)`, `thread { … }`, `Future { … }`,
//! `queue.async { … }`, `Thread.new { … }`; `with lock:`, `lock.withLock {
//! … }`, `m.synchronize { … }` (`Walk::calls`). The walk keeps them as byte ranges of
//! the file (`FileFacts::sync_ranges`), and the resolver asks a use's byte:
//! a `reads` / `writes` edge says whether its sites run in a spawned closure
//! (`concurrent`), all under a lock (`locked`) or in unsafe code (`unsafe`),
//! and a call of a function handed to a spawn is also a `spawns` edge.
//!
//! What it does not know: which lock (only that one is held, as RacerD's
//! first abstraction), what a lock taken in a caller covers, a function run
//! by a library on another thread without a spawn written here, and aliases.
//! A state declared with a type that synchronizes itself (a mutex, an
//! atomic, a channel, a concurrent collection, a thread-local, `volatile`,
//! a Swift actor) says so on its node (`sync`), and Java's `@GuardedBy("x")`
//! and clang's `GUARDED_BY(mu)` as `guarded_by`.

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
/// The range is a local that holds an object made in its function and not
/// yet handed anywhere (`h := new(Host)`, `var h = new Host()`): a write
/// through it touches what no other thread sees yet.
pub const FRESH: u8 = 64;
/// On a `calls` edge: the method is called on an object made just before
/// it (`Builder().parse(…)`, a fresh local), which no other thread sees yet.
pub const RECEIVER_NEW: u8 = FRESH;
/// On a `calls` edge: the method is called on its caller's own object
/// (`this.host(s)`). A call edge holds no spawn site, whose bit this is.
pub const RECEIVER_SELF: u8 = SPAWN_SITE;
const CTX_SHIFT: u8 = 4;
const CTX_MASK: u8 = (0b11 << CTX_SHIFT) | 128;
pub const GOROUTINE: u8 = 1 << CTX_SHIFT;
pub const THREAD: u8 = 2 << CTX_SHIFT;
pub const TASK: u8 = 3 << CTX_SHIFT;
/// Tasks one thread runs in turn (Python's asyncio, trio and anyio, PHP's
/// Swoole coroutines and fibers): a write is interleaved with another
/// task's only where the task waits. The high bit of the context, beside
/// `FRESH`.
pub const COROUTINE: u8 = 128;

/// The languages whose concurrency the walk reads.
pub fn reads(lang: Option<Lang>) -> bool {
    lang.is_some()
}

/// What runs where: `goroutine`, `thread`, `task` or `coroutine`, from a
/// flag's bits.
pub fn ctx_name(bits: u8) -> Option<&'static str> {
    match bits & CTX_MASK {
        GOROUTINE => Some("goroutine"),
        THREAD => Some("thread"),
        TASK => Some("task"),
        COROUTINE => Some("coroutine"),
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
    if ranges.iter().filter(around).any(|(_, _, f)| f & FRESH != 0) {
        out |= FRESH;
    }
    out
}

/// Whether `byte` names a function handed to a spawn (`go worker()`,
/// `pthread_create(&t, 0, worker, 0)`): the thread it starts holds no lock
/// taken around it.
pub fn spawn_site_at(ranges: &[(usize, usize, u8)], byte: usize) -> bool {
    ranges.iter().any(|&(lo, hi, f)| f & SPAWN_SITE != 0 && lo <= byte && byte < hi)
}

/// Whether a closure its callee runs under a lock (`held`) covers `byte`,
/// with no spawn between them: a closure spawned inside it does not hold it.
pub fn held_at(ranges: &[(usize, usize, u8)], held: &[(usize, usize)], byte: usize) -> bool {
    let from = ranges
        .iter()
        .filter(|&&(lo, hi, f)| f & SPAWNED != 0 && lo <= byte && byte < hi)
        .map(|&(lo, _, _)| lo)
        .max()
        .unwrap_or(0);
    held.iter().any(|&(lo, hi)| lo <= byte && byte < hi && lo >= from)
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
/// locked only if both are (Eraser's lockset intersection, as a boolean),
/// fresh only if both are, and a call's receiver only if both say it.
pub fn merge(a: u8, b: u8) -> u8 {
    let ctx = if a & CTX_MASK != 0 { a & CTX_MASK } else { b & CTX_MASK };
    ((a | b) & (SPAWNED | UNSAFE)) | (a & b & (LOCKED | FRESH | RECEIVER_SELF)) | ctx
}

/// The ranges of one file, gathered node by node in the walk's order.
#[derive(Default)]
pub struct Walk {
    pub ranges: Vec<(usize, usize, u8)>,
    /// Locals by `(from, to, name, fresh)`: from the end of the statement
    /// that declares one to the end of its block, and whether it still
    /// holds an object nothing else has been handed.
    locals: Vec<(usize, usize, String, bool)>,
    /// The names of the file's own classes, structs, interfaces, enums and
    /// modules: a call of one makes a new object (`Box()` in Kotlin, Swift,
    /// Python).
    pub types: std::collections::HashSet<String>,
    /// The closures handed to a call: `(call start, call end, closure start,
    /// closure end)` (`FileFacts::closure_args`).
    pub closure_args: Vec<(usize, usize, usize, usize)>,
    /// Where a function calls a closure it takes: `(call start, the
    /// function's start)`; `locks_closure` reads which are under a lock.
    pub param_calls: Vec<(usize, usize)>,
    /// What each return gives back: `(the function's start, a new object)`;
    /// `returns_new` reads which functions give back only new objects.
    returns: Vec<(usize, bool)>,
}

impl Walk {
    pub fn visit<'t>(&mut self, n: Node<'t>, src: &[u8], anc: &[Node<'t>], lang: Option<Lang>) {
        // (Ruby: a field is written only by its own object's methods, so
        // `b.n = 1` is a call of `n=`, never a write through `b`)
        if let Some(l) = lang {
            if !matches!(l, Lang::Rust | Lang::C | Lang::Cpp | Lang::Ruby) {
                // (before the local it returns is read as handed on)
                self.returns(n, src, anc, l);
                self.locals(n, src, anc, l);
            }
            if !matches!(l, Lang::C | Lang::Cpp) {
                self.closures(n, src, anc, l);
            }
        }
        match lang {
            Some(Lang::Go) => self.go(n, src),
            Some(Lang::Java) => self.java(n, src),
            Some(Lang::CSharp) => self.csharp(n, src),
            Some(Lang::Rust) => self.rust(n, src),
            Some(l @ (Lang::C | Lang::Cpp)) => self.c_family(n, src, l),
            Some(l) => self.calls(n, src, l),
            None => {}
        }
    }

    /// Fresh locals: a declaration binds one to a new object, and a use of
    /// it as the object of a member access (`h.x = 1`) is marked `FRESH`
    /// until it escapes: used as a value (an argument, stored, returned) or
    /// in a spawn after its declaration.
    fn locals<'t>(&mut self, n: Node<'t>, src: &[u8], anc: &[Node<'t>], lang: Lang) {
        let parent = anc.last().copied();
        let block_end = || {
            anc.iter()
                .rev()
                .find(|a| {
                    matches!(a.kind_str(), "block" | "statement_list")
                        || is_block(lang, a.kind_str())
                })
                .map(|a| a.end_byte())
        };
        // (Python, PHP, JavaScript: a block at the top level is no
        // function's, and what it binds is no local)
        let in_function = || {
            anc.iter().any(|a| {
                let k = a.kind_str();
                match lang {
                    Lang::Python => matches!(k, "function_definition" | "lambda"),
                    Lang::Php => matches!(
                        k,
                        "function_definition"
                            | "method_declaration"
                            | "anonymous_function"
                            | "arrow_function"
                    ),
                    _ => matches!(
                        k,
                        "function_declaration"
                            | "function_expression"
                            | "function"
                            | "arrow_function"
                            | "method_definition"
                            | "generator_function"
                            | "generator_function_declaration"
                    ),
                }
            })
        };
        let mut binds: Vec<(Node, Option<Node>)> = Vec::new();
        let mut stmt = n;
        match (lang, n.kind_str()) {
            (Lang::Go, "short_var_declaration") => {
                let left = n.by_field("left").map(kids).unwrap_or_default();
                let right = n.by_field("right").map(kids).unwrap_or_default();
                let paired = left.len() == right.len();
                for (i, l) in left.into_iter().enumerate() {
                    binds.push((l, if paired { right.get(i).copied() } else { None }));
                }
            }
            (Lang::Go, "var_spec") => {
                let names: Vec<Node> =
                    kids(n).into_iter().filter(|c| c.kind_str() == "identifier").collect();
                let values = n.by_field("value").map(kids).unwrap_or_default();
                let paired = names.len() == values.len();
                for (i, l) in names.into_iter().enumerate() {
                    binds.push((l, if paired { values.get(i).copied() } else { None }));
                }
            }
            (Lang::Java, "variable_declarator")
                if parent.is_some_and(|p| p.kind_str() == "local_variable_declaration") =>
            {
                stmt = parent.unwrap_or(n);
                if let Some(name) = n.by_field("name") {
                    binds.push((name, n.by_field("value")));
                }
            }
            (Lang::CSharp, "variable_declarator")
                if anc.len() >= 2
                    && anc[anc.len() - 2].kind_str() == "local_declaration_statement" =>
            {
                stmt = anc[anc.len() - 2];
                if let Some(name) = n.by_field("name") {
                    let value = kids(n).into_iter().rfind(|c| c.id() != name.id());
                    binds.push((name, value));
                }
            }
            // `b = Box()`
            (Lang::Python, "assignment")
                if parent.is_some_and(|p| p.kind_str() == "expression_statement")
                    && in_function() =>
            {
                stmt = parent.unwrap_or(n);
                if let Some(l) = n.by_field("left").filter(|l| l.kind_str() == "identifier") {
                    binds.push((l, n.by_field("right")));
                }
            }
            // `val b = Box()`, `var b = Box()`
            (Lang::Kotlin, "property_declaration")
                if parent.is_some_and(|p| p.kind_str() == "statements") =>
            {
                let cs = kids(n);
                let name =
                    cs.iter().find(|c| c.kind_str() == "variable_declaration").and_then(|v| {
                        kids(*v).into_iter().find(|c| c.kind_str() == "simple_identifier")
                    });
                if let Some(name) = name {
                    let value = cs.iter().rev().find(|c| {
                        !matches!(
                            c.kind_str(),
                            "variable_declaration" | "binding_pattern_kind" | "modifiers"
                        )
                    });
                    binds.push((name, value.copied()));
                }
            }
            (Lang::Swift, "property_declaration")
                if parent.is_some_and(|p| p.kind_str() == "statements") =>
            {
                let name = n.by_field("name").and_then(|p| {
                    p.by_field("bound_identifier").or_else(|| {
                        kids(p).into_iter().find(|c| c.kind_str() == "simple_identifier")
                    })
                });
                if let Some(name) = name {
                    binds.push((name, n.by_field("value")));
                }
            }
            (Lang::Scala, "val_definition" | "var_definition")
                if parent.is_some_and(|p| p.kind_str() == "block") =>
            {
                if let Some(name) = n.by_field("pattern").filter(|p| p.kind_str() == "identifier") {
                    binds.push((name, n.by_field("value")));
                }
            }
            (Lang::JavaScript | Lang::TypeScript | Lang::Tsx, "variable_declarator")
                if parent.is_some_and(|p| {
                    matches!(p.kind_str(), "lexical_declaration" | "variable_declaration")
                }) && in_function() =>
            {
                stmt = parent.unwrap_or(n);
                if let Some(name) = n.by_field("name").filter(|x| x.kind_str() == "identifier") {
                    binds.push((name, n.by_field("value")));
                }
            }
            // `$b = new Box();`
            (Lang::Php, "assignment_expression")
                if parent.is_some_and(|p| p.kind_str() == "expression_statement")
                    && in_function() =>
            {
                stmt = parent.unwrap_or(n);
                if let Some(l) = n.by_field("left").filter(|l| l.kind_str() == "variable_name") {
                    binds.push((l, n.by_field("right")));
                }
            }
            (_, "identifier")
            | (Lang::Kotlin | Lang::Swift, "simple_identifier")
            | (Lang::Php, "variable_name") => {
                self.local_use(n, src, parent, anc, lang);
                return;
            }
            _ => return,
        }
        let Some(to) = block_end() else { return };
        for (name, value) in binds {
            let fresh = value.is_some_and(|v| fresh_value(v, src, lang, &self.types));
            self.locals.push((stmt.end_byte(), to, text(name, src), fresh));
        }
    }

    fn local_use<'t>(
        &mut self,
        n: Node<'t>,
        src: &[u8],
        parent: Option<Node<'t>>,
        anc: &[Node<'t>],
        lang: Lang,
    ) {
        let at = n.start_byte();
        let name = text(n, src);
        let Some(i) = self
            .locals
            .iter()
            .enumerate()
            .filter(|(_, (lo, hi, nm, _))| *lo <= at && at < *hi && *nm == name)
            .max_by_key(|(_, (lo, _, _, _))| *lo)
            .map(|(i, _)| i)
        else {
            return;
        };
        let (from, _, _, fresh) = self.locals[i];
        if !fresh {
            return;
        }
        let in_spawn = self.ranges.iter().any(|&(lo, hi, f)| {
            f & (SPAWNED | SPAWN_SITE) != 0 && lo >= from && lo <= at && at < hi
        });
        // A closure written after the declaration holds the local: it can be
        // stored and run once the object has been handed on (Swift
        // `monitor.didCreateTask = { _ in interceptor.credential = c }`)
        let in_closure = anc.iter().enumerate().any(|(i, a)| {
            a.start_byte() >= from
                && a.start_byte() <= at
                && lambda(lang, a.kind_str())
                && !in_place(lang, &anc[..i], src)
        });
        let field = |k: &str| parent.and_then(|p| p.by_field(k)).is_some_and(|o| o.id() == n.id());
        // (Kotlin `b.n`, read as `navigation_expression` and, as an
        // assignment's target, `directly_assignable_expression`: the local and
        // the suffix after it)
        let first_of = |p: Node| {
            let cs = kids(p);
            cs.first().is_some_and(|c| c.id() == n.id())
                && cs.get(1).is_some_and(|c| c.kind_str() == "navigation_suffix")
        };
        let member_object = match (lang, parent.map(|p| p.kind_str())) {
            (Lang::Go, Some("selector_expression")) => field("operand"),
            (Lang::Java, Some("field_access" | "method_invocation")) => field("object"),
            (Lang::CSharp, Some("member_access_expression")) => field("expression"),
            (Lang::Python, Some("attribute")) => field("object"),
            (Lang::Kotlin, Some("navigation_expression" | "directly_assignable_expression")) => {
                parent.is_some_and(first_of)
            }
            (Lang::Swift, Some("navigation_expression")) => field("target"),
            (Lang::Scala, Some("field_expression")) => field("value"),
            (Lang::JavaScript | Lang::TypeScript | Lang::Tsx, Some("member_expression")) => {
                field("object")
            }
            (Lang::Php, Some("member_access_expression")) => field("object"),
            _ => false,
        };
        // (Go `*h = *other`: written through, handed nowhere)
        let deref = lang == Lang::Go
            && parent.is_some_and(|p| p.kind_str() == "unary_expression")
            && parent.is_some_and(|p| text(p, src).starts_with('*'));
        if in_spawn || in_closure || !(member_object || deref) {
            self.locals[i].3 = false;
        } else if member_object {
            self.add(n, FRESH);
        }
    }

    /// A closure handed to a call, and a call of a closure a function takes
    /// as a parameter (`f()`, `block.call`, Ruby `yield`).
    fn closures<'t>(&mut self, n: Node<'t>, src: &[u8], anc: &[Node<'t>], lang: Lang) {
        let k = n.kind_str();
        let closure = lambda(lang, k) || (lang == Lang::Ruby && matches!(k, "block" | "do_block"));
        if closure {
            // (the closure an argument, or a trailing block, of the call
            // around it: `write { … }`, `f(x -> …)`, `run(argument(lambda))`)
            if let Some(c) = anc.iter().rev().take(3).find(|a| is_call(a.kind_str())) {
                if c.start_byte() < n.start_byte() {
                    self.closure_args.push((
                        c.start_byte(),
                        c.end_byte(),
                        n.start_byte(),
                        n.end_byte(),
                    ));
                }
            }
            return;
        }
        let called: Option<Option<String>> = if lang == Lang::Ruby && k == "yield" {
            Some(None)
        } else if is_call(k) {
            invoked(n, src, lang).map(Some)
        } else {
            None
        };
        let Some(name) = called else { return };
        // the function around, past the closures written inside it
        let Some(func) = anc.iter().rev().find(|a| function_decl(lang, a.kind_str())) else {
            return;
        };
        let takes = match name {
            // (Ruby: every method takes a block)
            None => true,
            Some(name) => param_names(*func, src).contains(&name),
        };
        if takes {
            self.param_calls.push((n.start_byte(), func.start_byte()));
        }
    }

    /// A value a function gives back (`return x`, Kotlin's and Scala's
    /// `= x` body), and whether it is a new object: one made there, or a
    /// fresh local not yet handed anywhere.
    fn returns<'t>(&mut self, n: Node<'t>, src: &[u8], anc: &[Node<'t>], lang: Lang) {
        let k = n.kind_str();
        let (func, value) = match (lang, k) {
            // `fun newBuilder(): Builder = Builder(this)`
            (Lang::Kotlin, "function_body") if text(n, src).starts_with('=') => {
                let Some(f) = anc.last().filter(|a| function_decl(lang, a.kind_str())) else {
                    return;
                };
                (*f, kids(n).into_iter().find(|c| c.is_named()))
            }
            // `def newBuilder = new Builder(this)`
            (Lang::Scala, "function_definition") => {
                match n.by_field("body").filter(|b| b.kind_str() != "block") {
                    Some(b) => (n, Some(b)),
                    None => return,
                }
            }
            (_, "return_statement" | "return_expression")
            | (Lang::Kotlin, "jump_expression")
            | (Lang::Swift, "control_transfer_statement") => {
                let t = text(n, src);
                if !t.starts_with("return") || t.starts_with("return@") {
                    return;
                }
                // the function the return leaves: a closure's own is not
                // its function's (a Kotlin `return` in an inline closure
                // leaves the function, with what it gives back unread)
                let Some(owner) = anc
                    .iter()
                    .rev()
                    .find(|a| function_decl(lang, a.kind_str()) || lambda(lang, a.kind_str()))
                else {
                    return;
                };
                if lambda(lang, owner.kind_str()) {
                    if lang == Lang::Kotlin {
                        if let Some(f) =
                            anc.iter().rev().find(|a| function_decl(lang, a.kind_str()))
                        {
                            self.returns.push((f.start_byte(), false));
                        }
                    }
                    return;
                }
                let mut vals: Vec<Node> = kids(n).into_iter().filter(|c| c.is_named()).collect();
                // (Go `return a, b`)
                if vals.len() == 1 && vals[0].kind_str() == "expression_list" {
                    vals = kids(vals[0]).into_iter().filter(|c| c.is_named()).collect();
                }
                match vals.as_slice() {
                    [] => return,
                    [v] => (*owner, Some(*v)),
                    _ => (*owner, None),
                }
            }
            _ => return,
        };
        let mut v = value;
        while let Some(p) = v.filter(|p| p.kind_str() == "parenthesized_expression") {
            v = kids(p).into_iter().find(|c| c.is_named());
        }
        let new = v.is_some_and(|v| {
            fresh_value(v, src, lang, &self.types)
                || (matches!(v.kind_str(), "identifier" | "simple_identifier" | "variable_name")
                    && self.fresh_local(&text(v, src), v.start_byte()))
        });
        self.returns.push((func.start_byte(), new));
    }

    /// Whether the local `name` holds, at `at`, an object nothing else has
    /// been handed.
    fn fresh_local(&self, name: &str, at: usize) -> bool {
        self.locals
            .iter()
            .filter(|(lo, hi, nm, _)| *lo <= at && at < *hi && nm == name)
            .max_by_key(|(lo, _, _, _)| *lo)
            .is_some_and(|l| l.3)
    }

    /// The functions whose every return gives back a new object, by their
    /// start byte.
    pub fn returns_new(&self) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for &(f, _) in &self.returns {
            if !out.contains(&f) && self.returns.iter().all(|&(g, new)| g != f || new) {
                out.push(f);
            }
        }
        out
    }

    /// The callables whose closure parameter runs under a lock they take,
    /// by their start byte, once the walk has every range.
    pub fn closure_lockers(&self) -> Vec<usize> {
        self.param_calls
            .iter()
            .filter(|&&(at, from)| {
                self.ranges
                    .iter()
                    .any(|&(lo, hi, f)| f & LOCKED != 0 && lo >= from && lo <= at && at < hi)
                    && !self.ranges.iter().any(|&(lo, hi, f)| {
                        f & (SPAWNED | SPAWN_SITE) != 0 && lo >= from && lo <= at && at < hi
                    })
            })
            .map(|&(_, from)| from)
            .collect()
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

    /// C, C++: a thread started by a library call (`pthread_create`,
    /// `thrd_create`, `CreateThread`, `_beginthreadex`, `std::thread(…)`,
    /// `std::async(…)`) or a `std::thread` / `std::jthread` declared with
    /// its function (`std::thread t(worker, 1)`, `new std::thread(…)`);
    /// locks paired in a block.
    fn c_family(&mut self, n: Node, src: &[u8], lang: Lang) {
        match n.kind_str() {
            "call_expression" => {
                let Some(func) = n.by_field("function") else { return };
                let name = text(func, src);
                let name = name.split('<').next().unwrap_or("").trim();
                let (ctx, at) = match name {
                    "pthread_create" | "CreateThread" | "_beginthreadex" => (THREAD, Some(2)),
                    "thrd_create" => (THREAD, Some(1)),
                    "_beginthread" => (THREAD, Some(0)),
                    _ if lang == Lang::Cpp && cpp_thread_type(name) => (THREAD, None),
                    "std::async" | "async" if lang == Lang::Cpp => (TASK, None),
                    _ => return,
                };
                self.c_args(n.by_field("arguments").map(kids).unwrap_or_default(), at, ctx, src);
            }
            "declaration" if lang == Lang::Cpp => {
                let ty = n.by_field("type").map(|t| text(t, src)).unwrap_or_default();
                if !cpp_thread_type(&ty) {
                    return;
                }
                for d in kids(n) {
                    match d.kind_str() {
                        "init_declarator" => {
                            if let Some(v) = d.by_field("value") {
                                self.c_args(kids(v), None, THREAD, src);
                            }
                        }
                        // `std::thread t(worker);`, which the grammar reads
                        // as a function declared with a parameter of type
                        // `worker`
                        "function_declarator" => {
                            let types = d
                                .by_field("parameters")
                                .map(kids)
                                .unwrap_or_default()
                                .into_iter()
                                .filter_map(|p| p.by_field("type"))
                                .collect();
                            self.c_args(types, None, THREAD, src);
                        }
                        _ => {}
                    }
                }
            }
            "new_expression" if lang == Lang::Cpp => {
                let ty = n.by_field("type").map(|t| text(t, src)).unwrap_or_default();
                if cpp_thread_type(&ty) {
                    let args = n.by_field("arguments").map(kids).unwrap_or_default();
                    self.c_args(args, None, THREAD, src);
                }
            }
            "compound_statement" => self.paired_locks(n, src, lang),
            _ => {}
        }
    }

    /// The function a C, C++ thread runs, among a call's arguments: the one
    /// at `at`, or (C++) the first lambda or function named, after a launch
    /// policy (`std::async(std::launch::async, f)`).
    fn c_args(&mut self, args: Vec<Node>, at: Option<usize>, ctx: u8, src: &[u8]) {
        let picked: Vec<Node> = match at {
            Some(i) => args.get(i).copied().into_iter().collect(),
            None => args
                .into_iter()
                .filter(|a| !text(*a, src).starts_with("std::launch"))
                .take(1)
                .collect(),
        };
        for a in picked {
            // (`(void *(*)(void *)) worker`, `&worker`, `&Worker::run`)
            let mut v = a;
            for _ in 0..4 {
                let inner = match v.kind_str() {
                    "cast_expression" => v.by_field("value"),
                    "pointer_expression" => v.by_field("argument"),
                    "parenthesized_expression" => kids(v).into_iter().next(),
                    _ => None,
                };
                match inner {
                    Some(i) => v = i,
                    None => break,
                }
            }
            match v.kind_str() {
                "lambda_expression" => {
                    if let Some(body) = v.by_field("body") {
                        self.add(body, SPAWNED | ctx);
                    }
                }
                "identifier" | "qualified_identifier" | "field_expression" | "type_identifier" => {
                    self.add(v, SPAWN_SITE | ctx)
                }
                _ => {}
            }
        }
    }

    /// Python, Kotlin, Scala, Swift, Ruby, JavaScript / TypeScript and PHP
    /// start threads and tasks and hold locks with library calls, and most
    /// hand them a closure: `threading.Thread(target=f)`, `thread { … }`,
    /// `Future { … }`, `DispatchQueue.global().async { … }`, `Thread.new
    /// { … }`, `$runtime->run(fn)`; `with lock:`, `synchronized(x) { … }`,
    /// `lock.withLock { … }`, `m.synchronize { … }`. (`Call` takes each
    /// grammar's call apart into the same receiver, name, arguments and
    /// trailing block.)
    fn calls(&mut self, n: Node, src: &[u8], lang: Lang) {
        match (lang, n.kind_str()) {
            // `with lock:`, `async with self._lock:`
            (Lang::Python, "with_statement") => {
                let items = kids(n)
                    .into_iter()
                    .filter(|c| c.kind_str() == "with_clause")
                    .flat_map(kids)
                    .filter_map(|i| i.by_field("value").or_else(|| kids(i).into_iter().next()));
                if items.into_iter().any(|v| lockish(&text(v, src))) {
                    if let Some(body) = n.by_field("body") {
                        self.add(body, LOCKED);
                    }
                }
                return;
            }
            // `@Synchronized fun f() { … }`
            (Lang::Kotlin, "function_declaration") => {
                let synchronized = kids(n)
                    .into_iter()
                    .any(|c| c.kind_str() == "modifiers" && text(c, src).contains("@Synchronized"));
                if let (true, Some(body)) =
                    (synchronized, kids(n).into_iter().find(|c| c.kind_str() == "function_body"))
                {
                    self.add(body, LOCKED);
                }
                return;
            }
            (_, k) if is_block(lang, k) => {
                self.paired_locks(n, src, lang);
                return;
            }
            _ => {}
        }
        let Some(c) = Call::of(n, src, lang) else { return };
        if let Some((ctx, handed)) = c.spawn(lang) {
            for a in handed {
                self.hand(a, ctx, src, lang);
            }
        }
        if c.holds_lock(lang) {
            let body = c
                .block
                .or_else(|| c.args.iter().rev().copied().find(|a| closure(*a, lang).is_some()));
            if let Some(b) = body.and_then(|b| closure(b, lang)) {
                self.add(b, LOCKED);
            }
        }
    }

    /// What a spawn is handed: a closure runs elsewhere, a function named
    /// runs elsewhere, a call (`asyncio.create_task(serve(conn))`) makes
    /// what runs elsewhere.
    fn hand(&mut self, a: Node, ctx: u8, src: &[u8], lang: Lang) {
        if let Some(body) = closure(a, lang) {
            self.add(body, SPAWNED | ctx);
            return;
        }
        match a.kind_str() {
            "identifier"
            | "attribute"
            | "simple_identifier"
            | "navigation_expression"
            | "callable_reference"
            | "field_expression"
            | "member_expression"
            | "name"
            | "qualified_name"
            | "scoped_identifier"
            | "stable_identifier" => self.add(a, SPAWN_SITE | ctx),
            _ => {
                if let Some(c) = Call::of(a, src, lang) {
                    self.ranges.push((a.start_byte(), c.callee_end, SPAWN_SITE | ctx));
                }
            }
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
            let mut deferred = false;
            for t in &stmts[i + 1..] {
                let t_text = text(*t, src);
                // (Go's `defer mu.Unlock()`, Swift's `defer { lock.unlock() }`:
                // held to the block's end)
                if (lang == Lang::Go && t.kind_str() == "defer_statement")
                    || (lang == Lang::Swift && t_text.starts_with("defer"))
                {
                    deferred |= release.iter().any(|r| t_text.contains(r.as_str()));
                    continue;
                }
                if release.iter().any(|r| t_text.contains(r.as_str())) {
                    // let go by this statement: up to it, or through it
                    // when the release is inside (`try { … } finally { … }`)
                    let direct =
                        release.iter().any(|r| t_text.trim_start().starts_with(r.as_str()));
                    // (`if (err) { unlock(&m); return; }`: let go only on a
                    // path that leaves the block; the statements after it
                    // still hold the lock)
                    if !direct && leaves_after(*t, &t_text, &release, src) {
                        continue;
                    }
                    end = Some(if direct { t.start_byte() } else { t.end_byte() });
                    break;
                }
            }
            if end.is_none() && needs_pair && !deferred {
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
        Lang::C | Lang::Cpp => c_taken(s, src),
        _ => call_taken(s, src, lang),
    }
}

/// Python, Kotlin, Scala, Swift, Ruby, PHP: `lock.lock()` … `lock.unlock()`,
/// `lock.acquire()` … `lock.release()`, `$lock->lock()` …
/// `$lock->unlock()`; Swift's `os_unfair_lock_lock(&l)` …
/// `os_unfair_lock_unlock(&l)` and `objc_sync_enter(x)` …
/// `objc_sync_exit(x)`. The names are common words, so a call counts only
/// when its release follows.
fn call_taken(s: Node, src: &[u8], lang: Lang) -> Option<(Vec<String>, bool)> {
    let e = match s.kind_str() {
        "expression_statement" => kids(s).into_iter().next()?,
        _ => s,
    };
    let e = if matches!(e.kind_str(), "await" | "await_expression") {
        kids(e).into_iter().next()?
    } else {
        e
    };
    let c = Call::of(e, src, lang)?;
    let sep = if lang == Lang::Php { "->" } else { "." };
    // (Ruby calls without parentheses: `@m.unlock`)
    let paren = if lang == Lang::Ruby { "" } else { "(" };
    if c.recv.is_empty() {
        let first = c.args.first().map(|a| text(*a, src)).unwrap_or_default();
        if lang != Lang::Swift || first.is_empty() {
            return None;
        }
        let releases = if c.name == "objc_sync_enter" {
            vec!["objc_sync_exit".to_string()]
        } else {
            c_lock_releases(&c.name)?
        };
        let out = releases
            .iter()
            .flat_map(|r| [format!("{r}({first})"), format!("{r}({first},")])
            .collect();
        return Some((out, true));
    }
    let release = match (lang, c.name.as_str()) {
        (Lang::Python | Lang::Php, "acquire") => "release",
        (Lang::JavaScript | Lang::TypeScript | Lang::Tsx, _) => return None,
        (_, "lock" | "lockInterruptibly") => "unlock",
        (Lang::Kotlin | Lang::Scala, "readLock" | "writeLock") => return None,
        _ => return None,
    };
    Some((vec![format!("{}{sep}{release}{paren}", c.recv)], true))
}

/// Whether `v`, a local's value, is an object made right there: a
/// construction or a literal. Where the grammar writes a construction as
/// any call (Kotlin, Swift, Python, Scala's `Box(1)`), a call of one of the
/// file's own types, or else of a name in CapWords, the convention of each
/// of those languages for a type (`Box()`; never `make()`).
fn fresh_value(v: Node, src: &[u8], lang: Lang, types: &std::collections::HashSet<String>) -> bool {
    let k = v.kind_str();
    let a_type = |name: &str| types.contains(name) || capwords(name);
    match lang {
        Lang::Go => match k {
            "composite_literal" => true,
            "unary_expression" => {
                text(v, src).starts_with('&')
                    && v.by_field("operand").is_some_and(|o| o.kind_str() == "composite_literal")
            }
            "call_expression" => v.by_field("function").is_some_and(|f| text(f, src) == "new"),
            _ => false,
        },
        Lang::Java => k == "object_creation_expression",
        Lang::CSharp => {
            matches!(k, "object_creation_expression" | "implicit_object_creation_expression")
        }
        Lang::Python => match k {
            "dictionary"
            | "list"
            | "set"
            | "list_comprehension"
            | "dictionary_comprehension"
            | "set_comprehension" => true,
            "call" => Call::of(v, src, lang).is_some_and(|c| {
                a_type(&c.name)
                    || (c.recv.is_empty()
                        && matches!(
                            c.name.as_str(),
                            "dict" | "list" | "set" | "object" | "bytearray"
                        ))
                    || matches!(c.name.as_str(), "deque" | "defaultdict")
            }),
            _ => false,
        },
        Lang::Kotlin | Lang::Swift => match k {
            "array_literal" | "dictionary_literal" => true,
            "call_expression" => Call::of(v, src, lang).is_some_and(|c| {
                // (`Box()`, `pkg.Box()`, a nested class's `Request.Builder()`;
                // not `box.make()` through a value nor `Box.shared()`)
                c.recv.split('.').all(|seg| {
                    !seg.is_empty() && seg.chars().all(|x| x.is_alphanumeric() || x == '_')
                }) || c.recv.is_empty()
            } && a_type(&c.name)),
            _ => false,
        },
        Lang::Scala => match k {
            "instance_expression" => true,
            "call_expression" => {
                Call::of(v, src, lang).is_some_and(|c| c.recv.is_empty() && a_type(&c.name))
            }
            _ => false,
        },
        Lang::JavaScript | Lang::TypeScript | Lang::Tsx => {
            matches!(k, "new_expression" | "object" | "array")
        }
        Lang::Php => matches!(k, "object_creation_expression" | "array_creation_expression"),
        _ => false,
    }
}

/// A name in CapWords: an uppercase first letter and a lowercase one after
/// (`Box`, `HttpClient`; not `make`, nor a `CONSTANT`).
fn capwords(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && name.chars().any(|c| c.is_ascii_lowercase())
}

/// A block whose statements `paired_locks` reads, by language.
fn is_block(lang: Lang, kind: &str) -> bool {
    match lang {
        Lang::Python | Lang::Scala => kind == "block",
        Lang::Kotlin | Lang::Swift => kind == "statements",
        Lang::Ruby => matches!(kind, "body_statement" | "block_body" | "then" | "else" | "do"),
        Lang::JavaScript | Lang::TypeScript | Lang::Tsx => kind == "statement_block",
        Lang::Php => kind == "compound_statement",
        _ => false,
    }
}

/// A name that holds a lock, as written in Python's `with` and in a lock
/// call's receiver: its last part ends in `lock` (not `block`, `clock`,
/// `flock`, `unlock`), or names a mutex, a semaphore or a condition
/// (`self._lock`, `threading.RLock()`, `mutex`, `self._cond`).
fn lockish(t: &str) -> bool {
    let t = t.split('(').next().unwrap_or("");
    let last =
        t.rsplit(['.', ':', '>']).next().unwrap_or(t).trim().trim_start_matches(['_', '@', '$']);
    let l = last.to_ascii_lowercase();
    (l.ends_with("lock") && !["block", "clock", "flock", "unlock"].iter().any(|w| l.ends_with(w)))
        || l.contains("mutex")
        || l.ends_with("semaphore")
        || l.ends_with("sem")
        || l == "cond"
        || l.ends_with("condition")
        || l.ends_with("_cv")
        || l == "cv"
}

/// The body of a closure written at `a`, by language: the code a spawn
/// runs or a lock holds.
/// A call, in the grammars the engine reads.
fn is_call(kind: &str) -> bool {
    matches!(
        kind,
        "call_expression"
            | "call"
            | "method_invocation"
            | "invocation_expression"
            | "function_call_expression"
            | "member_call_expression"
            | "scoped_call_expression"
    )
}

/// Kotlin's scope functions and `forEach`, which run the closure handed to
/// them in place, before they return (`x?.let { … }`, `b.apply { … }`): a
/// local used there is not held for later. `around` holds the closure's
/// ancestors, nearest last.
fn in_place(lang: Lang, around: &[Node], src: &[u8]) -> bool {
    if lang != Lang::Kotlin {
        return false;
    }
    let Some(call) = around.iter().rev().take(3).find(|a| a.kind_str() == "call_expression") else {
        return false;
    };
    let callee = kids(*call).first().map(|c| text(*c, src)).unwrap_or_default();
    let name = callee.rsplit(['.', '?']).next().unwrap_or("").trim();
    matches!(name, "let" | "also" | "apply" | "run" | "with" | "takeIf" | "takeUnless" | "forEach")
}

/// A named function or method, whose parameters a call in its body can call.
fn function_decl(lang: Lang, kind: &str) -> bool {
    match lang {
        Lang::Go => matches!(kind, "function_declaration" | "method_declaration"),
        Lang::Java => matches!(kind, "method_declaration" | "constructor_declaration"),
        Lang::CSharp => matches!(
            kind,
            "method_declaration" | "local_function_statement" | "constructor_declaration"
        ),
        Lang::Rust => kind == "function_item",
        Lang::Python | Lang::Php => matches!(kind, "function_definition" | "method_declaration"),
        Lang::Kotlin | Lang::Swift => kind == "function_declaration",
        Lang::Scala => kind == "function_definition",
        Lang::Ruby => matches!(kind, "method" | "singleton_method"),
        Lang::JavaScript | Lang::TypeScript | Lang::Tsx => matches!(
            kind,
            "function_declaration" | "method_definition" | "generator_function_declaration"
        ),
        _ => false,
    }
}

/// The names a function's parameters declare (and, where a parameter's type
/// is written, the names in it: no call of a closure is named so).
fn param_names(func: Node, src: &[u8]) -> Vec<String> {
    const LISTS: &[&str] = &[
        "parameters",
        "formal_parameters",
        "parameter_list",
        "function_value_parameters",
        "method_parameters",
        "parameter",
    ];
    let mut out = Vec::new();
    let mut stack: Vec<Node> = kids(func)
        .into_iter()
        .filter(|c| LISTS.contains(&c.kind_str()))
        .chain(func.by_field("parameters"))
        .collect();
    while let Some(x) = stack.pop() {
        match x.kind_str() {
            "identifier" | "simple_identifier" | "variable_name" => out.push(text(x, src)),
            _ => stack.extend(kids(x)),
        }
    }
    out
}

/// The parameter a call calls: `f(…)`, `$f(…)`, or `f.call` / `run` /
/// `invoke` / `apply` / `accept` / `get` on it (`block.call`, `r.run()`,
/// `fn.apply(this)`).
fn invoked(call: Node, src: &[u8], lang: Lang) -> Option<String> {
    const INVOKE: &[&str] = &["call", "run", "invoke", "apply", "accept", "get"];
    let bare =
        |x: Node| matches!(x.kind_str(), "identifier" | "simple_identifier" | "variable_name");
    match (lang, call.kind_str()) {
        (Lang::Java, "method_invocation") => {
            let obj = call.by_field("object").filter(|o| bare(*o))?;
            let name = call.by_field("name")?;
            INVOKE.contains(&text(name, src).as_str()).then(|| text(obj, src))
        }
        (Lang::Ruby, "call") => {
            let recv = call.by_field("receiver").filter(|o| bare(*o))?;
            let name = call.by_field("method")?;
            INVOKE.contains(&text(name, src).as_str()).then(|| text(recv, src))
        }
        (Lang::Php, "member_call_expression" | "scoped_call_expression") => None,
        _ => {
            let callee = call.by_field("function").or_else(|| kids(call).into_iter().next())?;
            if bare(callee) {
                return Some(text(callee, src));
            }
            // a member: the object written first, the member last
            let cs = kids(callee);
            let (first, last) = (cs.first()?, cs.last()?);
            let member = if last.kind_str() == "navigation_suffix" {
                kids(*last).into_iter().last()?
            } else {
                *last
            };
            (bare(*first) && INVOKE.contains(&text(member, src).as_str()))
                .then(|| text(*first, src))
        }
    }
}

/// A function written as an expression, which can run after the statements
/// around it.
fn lambda(lang: Lang, kind: &str) -> bool {
    match lang {
        Lang::Go => kind == "func_literal",
        Lang::Java => kind == "lambda_expression",
        Lang::CSharp => matches!(kind, "lambda_expression" | "anonymous_method_expression"),
        Lang::Python => kind == "lambda",
        Lang::Kotlin => matches!(kind, "lambda_literal" | "anonymous_function"),
        Lang::Scala => kind == "lambda_expression",
        Lang::Swift => kind == "lambda_literal",
        Lang::JavaScript | Lang::TypeScript | Lang::Tsx => {
            matches!(kind, "arrow_function" | "function_expression" | "function")
        }
        Lang::Php => matches!(
            kind,
            "anonymous_function" | "anonymous_function_creation_expression" | "arrow_function"
        ),
        _ => false,
    }
}

fn closure<'t>(a: Node<'t>, lang: Lang) -> Option<Node<'t>> {
    let k = a.kind_str();
    match lang {
        Lang::Python => (k == "lambda").then(|| a.by_field("body")).flatten(),
        Lang::Kotlin => match k {
            "lambda_literal" | "anonymous_function" => Some(a),
            "annotated_lambda" => kids(a).into_iter().find(|c| c.kind_str() == "lambda_literal"),
            _ => None,
        },
        Lang::Scala => matches!(k, "lambda_expression" | "block" | "case_block").then_some(a),
        Lang::Swift => (k == "lambda_literal").then_some(a),
        Lang::Ruby => matches!(k, "block" | "do_block" | "lambda").then_some(a),
        Lang::JavaScript | Lang::TypeScript | Lang::Tsx => {
            matches!(k, "arrow_function" | "function_expression" | "function")
                .then(|| a.by_field("body"))
                .flatten()
        }
        Lang::Php => matches!(
            k,
            "anonymous_function" | "anonymous_function_creation_expression" | "arrow_function"
        )
        .then(|| a.by_field("body").or(Some(a)))
        .flatten(),
        _ => None,
    }
}

/// A call of Python, Kotlin, Scala, Swift, Ruby, JavaScript / TypeScript or
/// PHP, taken apart: the receiver as written (`""` when none), the name
/// called (its last part), the arguments in order, keyword arguments by
/// name, a trailing block or lambda, and where the callee ends.
struct Call<'t> {
    recv: String,
    name: String,
    args: Vec<Node<'t>>,
    kw: Vec<(String, Node<'t>)>,
    block: Option<Node<'t>>,
    /// `new T(…)` (JavaScript, Scala, PHP)
    new: bool,
    callee_end: usize,
}

impl<'t> Call<'t> {
    fn of(n: Node<'t>, src: &[u8], lang: Lang) -> Option<Call<'t>> {
        let mut c = Call {
            recv: String::new(),
            name: String::new(),
            args: Vec::new(),
            kw: Vec::new(),
            block: None,
            new: false,
            callee_end: n.start_byte(),
        };
        let callee =
            |c: &mut Call<'t>, f: Node<'t>, recv: Option<Node<'t>>, name: Option<Node<'t>>| {
                c.callee_end = f.end_byte();
                match (recv, name) {
                    (Some(r), Some(m)) => {
                        c.recv = text(r, src);
                        c.name = text(m, src);
                    }
                    _ => c.name = text(f, src),
                }
            };
        match (lang, n.kind_str()) {
            (Lang::Python, "call") => {
                let f = n.by_field("function")?;
                callee(&mut c, f, f.by_field("object"), f.by_field("attribute"));
                for a in n.by_field("arguments").map(kids).unwrap_or_default() {
                    match a.kind_str() {
                        "keyword_argument" => {
                            if let (Some(k), Some(v)) = (a.by_field("name"), a.by_field("value")) {
                                c.kw.push((text(k, src), v));
                            }
                        }
                        "comment" => {}
                        _ => c.args.push(a),
                    }
                }
            }
            (Lang::Kotlin | Lang::Swift, "call_expression") => {
                let cs = kids(n);
                let f = *cs.first()?;
                if f.kind_str() == "navigation_expression" {
                    let parts = kids(f);
                    let suffix = parts.last().copied()?;
                    let name = kids(suffix).into_iter().last();
                    callee(&mut c, f, parts.first().copied(), name);
                } else {
                    callee(&mut c, f, None, None);
                }
                for s in cs.iter().filter(|s| s.kind_str() == "call_suffix") {
                    for p in kids(*s) {
                        match p.kind_str() {
                            "value_arguments" => {
                                for v in
                                    kids(p).into_iter().filter(|v| v.kind_str() == "value_argument")
                                {
                                    let parts = kids(v);
                                    let value =
                                        v.by_field("value").or_else(|| parts.last().copied());
                                    let label = v
                                        .by_field("name")
                                        .or_else(|| (parts.len() > 1).then(|| parts[0]))
                                        .map(|l| text(l, src));
                                    match (label, value) {
                                        (Some(l), Some(x)) => c.kw.push((l, x)),
                                        (None, Some(x)) => c.args.push(x),
                                        _ => {}
                                    }
                                }
                            }
                            "annotated_lambda" | "lambda_literal" => c.block = Some(p),
                            _ => {}
                        }
                    }
                }
            }
            (Lang::Scala, "call_expression") => {
                let f = n.by_field("function")?;
                callee(&mut c, f, f.by_field("value"), f.by_field("field"));
                let a = n.by_field("arguments")?;
                if a.kind_str() == "arguments" {
                    c.args = kids(a);
                } else {
                    c.block = Some(a);
                }
            }
            (Lang::Scala, "instance_expression") => {
                let cs = kids(n);
                let t = cs.iter().find(|x| {
                    x.kind_str().ends_with("type_identifier") || x.kind_str() == "generic_type"
                })?;
                callee(&mut c, *t, None, None);
                c.new = true;
                c.args = cs
                    .iter()
                    .filter(|x| x.kind_str() == "arguments")
                    .flat_map(|x| kids(*x))
                    .collect();
            }
            (Lang::Ruby, "call") => {
                let m = n.by_field("method")?;
                callee(&mut c, m, n.by_field("receiver"), Some(m));
                c.args = n.by_field("arguments").map(kids).unwrap_or_default();
                c.block = n.by_field("block");
            }
            (
                Lang::JavaScript | Lang::TypeScript | Lang::Tsx,
                "call_expression" | "new_expression",
            ) => {
                let f = n.by_field("function").or_else(|| n.by_field("constructor"))?;
                callee(&mut c, f, f.by_field("object"), f.by_field("property"));
                c.new = n.kind_str() == "new_expression";
                c.args = n.by_field("arguments").map(kids).unwrap_or_default();
            }
            (
                Lang::Php,
                k @ ("function_call_expression"
                | "member_call_expression"
                | "nullsafe_member_call_expression"
                | "scoped_call_expression"
                | "object_creation_expression"),
            ) => {
                if k == "function_call_expression" {
                    let f = n.by_field("function")?;
                    c.callee_end = f.end_byte();
                    let t = text(f, src);
                    let t = t.trim_start_matches('\\');
                    match t.rsplit_once('\\') {
                        Some((ns, name)) => {
                            c.recv = ns.to_string();
                            c.name = name.to_string();
                        }
                        None => c.name = t.to_string(),
                    }
                } else if k == "object_creation_expression" {
                    let t = kids(n)
                        .into_iter()
                        .find(|x| matches!(x.kind_str(), "name" | "qualified_name"))?;
                    callee(&mut c, t, None, None);
                    c.name = c.name.rsplit('\\').next().unwrap_or("").to_string();
                    c.new = true;
                } else {
                    let m = n.by_field("name")?;
                    let r = n.by_field("object").or_else(|| n.by_field("scope"));
                    callee(&mut c, m, r, Some(m));
                }
                let args = n
                    .by_field("arguments")
                    .or_else(|| kids(n).into_iter().find(|x| x.kind_str() == "arguments"));
                for a in args.map(kids).unwrap_or_default() {
                    let v = if a.kind_str() == "argument" { kids(a).pop() } else { Some(a) };
                    c.args.extend(v);
                }
            }
            _ => return None,
        }
        // (`Task.detached<Int> { … }`, `Future[Int] { … }`)
        let name = c.name.split(['<', '[']).next().unwrap_or("").trim().to_string();
        c.name = name;
        Some(c)
    }

    /// The last part of the receiver: `threading` of `threading`, `Thread`
    /// of `java.lang.Thread`, `Coroutine` of `Swoole\Coroutine`.
    fn recv_last(&self) -> &str {
        self.recv.rsplit(['.', ':', '\\']).next().unwrap_or("")
    }

    fn kw(&self, name: &str) -> Option<Node<'t>> {
        self.kw.iter().find(|(k, _)| k == name).map(|(_, v)| *v)
    }

    /// What this call runs elsewhere, and in which context: the closures
    /// and functions it is handed.
    fn spawn(&self, lang: Lang) -> Option<(u8, Vec<Node<'t>>)> {
        let n = self.name.as_str();
        let r = self.recv_last();
        let arg = |i: usize| self.args.get(i).copied().into_iter().collect::<Vec<_>>();
        let block_or = |v: Vec<Node<'t>>| match self.block {
            Some(b) => vec![b],
            None => v,
        };
        let out = match lang {
            Lang::Python => match n {
                "Thread" if r.is_empty() || r == "threading" => {
                    (THREAD, self.kw("target").map(|t| vec![t]).unwrap_or_else(|| arg(1)))
                }
                "Timer" if r.is_empty() || r == "threading" => {
                    (THREAD, self.kw("function").map(|t| vec![t]).unwrap_or_else(|| arg(1)))
                }
                "start_new_thread" | "start_new" => (THREAD, arg(0)),
                "run_in_executor" => (THREAD, arg(1)),
                "to_thread" => (THREAD, arg(0)),
                "run_sync" if r == "to_thread" => (THREAD, arg(0)),
                "submit" | "map" if executor_like(&self.recv) => (TASK, arg(0)),
                "create_task" | "ensure_future" | "start_soon" | "spawn" if r != "subprocess" => {
                    (COROUTINE, arg(0))
                }
                "gather" if r == "asyncio" => (COROUTINE, self.args.clone()),
                _ => return None,
            },
            Lang::Kotlin => match n {
                "thread" if self.recv.is_empty() || self.recv.ends_with("concurrent") => {
                    (THREAD, block_or(arg(0)))
                }
                "Thread" if self.recv.is_empty() || r == "lang" => (THREAD, block_or(arg(0))),
                "launch" | "async" | "future" | "produce" | "actor" if self.block.is_some() => {
                    (TASK, block_or(vec![]))
                }
                "runAsync" | "supplyAsync" if r == "CompletableFuture" => (TASK, block_or(arg(0))),
                "submit"
                | "execute"
                | "schedule"
                | "scheduleAtFixedRate"
                | "scheduleWithFixedDelay"
                | "invokeAll"
                    if executor_like(&self.recv) =>
                {
                    (TASK, block_or(arg(0)))
                }
                _ => return None,
            },
            Lang::Scala => match n {
                "Future" if self.recv.is_empty() || r == "concurrent" => (TASK, block_or(arg(0))),
                "apply" if r == "Future" => (TASK, block_or(arg(0))),
                "Thread" if self.new => (THREAD, arg(0)),
                "execute" | "submit" if executor_like(&self.recv) || r == "ec" => {
                    (TASK, block_or(arg(0)))
                }
                _ => return None,
            },
            Lang::Swift => {
                let queue = self.recv.to_ascii_lowercase().contains("queue");
                match n {
                    "async" | "asyncAfter" | "addOperation" | "addBarrierBlock" if queue => {
                        (THREAD, block_or(self.kw("execute").into_iter().collect()))
                    }
                    "concurrentPerform" => {
                        (THREAD, block_or(self.kw("execute").into_iter().collect()))
                    }
                    "Thread" if self.recv.is_empty() => {
                        (THREAD, block_or(self.kw("block").into_iter().collect()))
                    }
                    "detachNewThread" => (THREAD, block_or(arg(0))),
                    "Task" if self.recv.is_empty() => (TASK, block_or(arg(0))),
                    "detached" if r == "Task" => (TASK, block_or(arg(0))),
                    "addTask" | "addTaskUnlessCancelled" => (TASK, block_or(arg(0))),
                    _ => return None,
                }
            }
            Lang::Ruby => match n {
                "new" | "start" | "fork" if r == "Thread" => (THREAD, block_or(vec![])),
                "execute" | "future" | "post" | "new"
                    if self.recv.starts_with("Concurrent::") && self.block.is_some() =>
                {
                    (TASK, block_or(vec![]))
                }
                "post" if executor_like(&self.recv) => (TASK, block_or(vec![])),
                _ => return None,
            },
            Lang::Php => match n {
                "run" if self.recv.to_ascii_lowercase().contains("runtime") || r == "parallel" => {
                    (THREAD, arg(0))
                }
                "go" if self.recv.is_empty() || r == "Coroutine" || r == "Co" || r == "Swoole" => {
                    (COROUTINE, arg(0))
                }
                "create" if r == "Coroutine" || r == "Co" => (COROUTINE, arg(0)),
                "Fiber" if self.new => (COROUTINE, arg(0)),
                _ => return None,
            },
            // JavaScript: a `Worker` runs a file, never a function of this one
            _ => return None,
        };
        (!out.1.is_empty()).then_some(out)
    }

    /// Whether the closure this call is handed runs under a lock:
    /// `synchronized(x) { … }`, `lock.withLock { … }`, `x.synchronized { … }`,
    /// `queue.sync { … }`, `m.synchronize { … }`,
    /// `navigator.locks.request(name, cb)`.
    fn holds_lock(&self, lang: Lang) -> bool {
        let n = self.name.as_str();
        // a closure handed to a method of a lock (`lock.around { … }`,
        // `lock.read { … }`) or to one named after it (`with_mutex do … end`)
        let given = self.block.is_some() || self.args.iter().any(|a| closure(*a, lang).is_some());
        if given
            && matches!(lang, Lang::Kotlin | Lang::Scala | Lang::Swift | Lang::Ruby)
            && !n.to_ascii_lowercase().replace('_', "").starts_with("trylock")
            && (lockish(n) || lockish(&self.recv))
        {
            return true;
        }
        match lang {
            Lang::Kotlin => match n {
                "synchronized" => self.recv.is_empty(),
                "withLock" | "withReadLock" | "withWriteLock" | "withPermit" => true,
                "read" | "write" => lockish(&self.recv),
                _ => false,
            },
            Lang::Scala => n == "synchronized",
            Lang::Swift => match n {
                "withLock" | "withLockVoid" | "withCriticalRegion" | "withLockedValue" => true,
                "sync" => self.recv.to_ascii_lowercase().contains("queue"),
                _ => false,
            },
            Lang::Ruby => {
                matches!(
                    n,
                    "synchronize" | "mon_synchronize" | "with_read_lock" | "with_write_lock"
                )
            }
            Lang::JavaScript | Lang::TypeScript | Lang::Tsx => {
                (n == "request" && self.recv_last() == "locks") || n == "runExclusive"
            }
            _ => false,
        }
    }
}

/// C, C++: a lock taken by a call, to the call that lets the same lock go
/// in the same block (`pthread_mutex_lock(&m)` … `pthread_mutex_unlock(&m)`,
/// `ngx_shmtx_lock(&p->mutex)` … `ngx_shmtx_unlock(&p->mutex)`,
/// `m.lock()` … `m.unlock()`, `EnterCriticalSection(&cs)` …
/// `LeaveCriticalSection(&cs)`); a C++ guard declared in a block
/// (`std::lock_guard<std::mutex> g(m)`, `std::scoped_lock l{a, b}`,
/// `MutexLock l(&mu_)`) holds its lock to the block's end or `g.unlock()`.
/// A call names a lock by its spelling only, so it counts only when the
/// release follows.
fn c_taken(s: Node, src: &[u8]) -> Option<(Vec<String>, bool)> {
    if s.kind_str() == "declaration" {
        return cpp_guard(s, src);
    }
    // `if (!ngx_trylock(&l)) { return; }`, `if (ngx_thread_mutex_lock(&m,
    // log) != NGX_OK) { return NULL; }`: past it the lock is held
    if s.kind_str() == "if_statement" && s.by_field("alternative").is_none() {
        let then = s.by_field("consequence")?;
        let exits = |n: Node| {
            matches!(
                n.kind_str(),
                "return_statement" | "goto_statement" | "break_statement" | "continue_statement"
            )
        };
        let body = if then.kind_str() == "compound_statement" { kids(then).pop()? } else { then };
        if !exits(body) {
            return None;
        }
        let mut st = vec![s.by_field("condition")?];
        while let Some(n) = st.pop() {
            if n.kind_str() == "call_expression" {
                let name = n.by_field("function").map(|f| text(f, src)).unwrap_or_default();
                let locked = match name.strip_suffix("trylock") {
                    Some(p) => format!("{p}lock"),
                    None => name.clone(),
                };
                if let Some(releases) = c_lock_releases(&locked) {
                    let args = n.by_field("arguments").map(kids).unwrap_or_default();
                    let first = text(*args.first()?, src);
                    let out = releases
                        .iter()
                        .flat_map(|r| [format!("{r}({first})"), format!("{r}({first},")])
                        .collect();
                    return Some((out, true));
                }
            }
            st.extend(kids(n));
        }
        return None;
    }
    let mut c = call_of(s)?;
    // (`(void) pthread_mutex_lock(&m);`)
    if c.kind_str() == "cast_expression" {
        c = c.by_field("value")?;
    }
    if c.kind_str() != "call_expression" {
        return None;
    }
    let f = c.by_field("function")?;
    let args = c.by_field("arguments").map(kids).unwrap_or_default();
    if f.kind_str() == "field_expression" {
        let recv = text(f.by_field("argument")?, src);
        let op = text(f.by_field("operator")?, src);
        let release = match text(f.by_field("field")?, src).as_str() {
            "lock" => "unlock()",
            "lock_shared" => "unlock_shared()",
            _ => return None,
        };
        return Some((vec![format!("{recv}{op}{release}")], true));
    }
    let name = text(f, src);
    let first = text(*args.first()?, src);
    let releases: Vec<String> = match name.as_str() {
        "EnterCriticalSection" => vec!["LeaveCriticalSection".into()],
        "AcquireSRWLockExclusive" => vec!["ReleaseSRWLockExclusive".into()],
        "AcquireSRWLockShared" => vec!["ReleaseSRWLockShared".into()],
        _ => c_lock_releases(&name)?,
    };
    let out =
        releases.iter().flat_map(|r| [format!("{r}({first})"), format!("{r}({first},")]).collect();
    Some((out, true))
}

/// Whether a release inside the statement `t` (not the statement itself)
/// happens on a path that then leaves the block: an `if` whose text goes on
/// to `return`, `goto`, `break`, `continue` or `throw` after the release, or
/// a loop or `switch` whose text goes on to `return`, `goto` or `throw` (its
/// `break` and `continue` stay in the block). A release in an `if`'s
/// condition runs on every path.
fn leaves_after(t: Node, t_text: &str, release: &[String], src: &[u8]) -> bool {
    let exits: &[&str] = match t.kind_str() {
        "if_statement" | "if_expression" => &["return", "goto", "break", "continue", "throw"],
        "while_statement" | "for_statement" | "do_statement" | "switch_statement"
        | "for_range_loop" => &["return", "goto", "throw"],
        _ => return false,
    };
    let cond = t.by_field("condition").map(|c| text(c, src)).unwrap_or_default();
    if t.kind_str().starts_with("if") && release.iter().any(|r| cond.contains(r.as_str())) {
        return false;
    }
    let Some(at) = release.iter().filter_map(|r| t_text.find(r.as_str())).min() else {
        return false;
    };
    t_text[at..].split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| exits.contains(&w))
}

/// The names that may let go of what a call named `name` locks: its last
/// `lock` turned `unlock` (`uv_rwlock_rdlock` → `uv_rwlock_rdunlock`), and
/// the prefix to its last `_` with `unlock` (`pthread_rwlock_wrlock` →
/// `pthread_rwlock_unlock`, `ngx_spinlock` → `ngx_unlock`). Not a lock:
/// `unlock`, `trylock` (it may fail), `block`, `clock`, `flock`.
fn c_lock_releases(name: &str) -> Option<Vec<String>> {
    let last = name.rsplit(['_', ':']).next().unwrap_or(name);
    if !last.ends_with("lock")
        || ["unlock", "trylock", "block", "clock", "flock"].iter().any(|w| last.ends_with(w))
    {
        return None;
    }
    let stem = &name[..name.len() - "lock".len()];
    let mut out = vec![format!("{stem}unlock")];
    if let Some(i) = name.rfind('_') {
        let p = format!("{}unlock", &name[..=i]);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    Some(out)
}

/// A C++ lock guard declared in a block: its type's name has `lock` or
/// `mutex` in it and ends in `lock` or `guard` (`std::lock_guard`,
/// `std::unique_lock`, `std::scoped_lock`, `std::shared_lock`,
/// `absl::MutexLock`, `SpinLockGuard`), with what it locks given; one made
/// with `std::defer_lock` or `std::try_to_lock` holds nothing yet.
fn cpp_guard(s: Node, src: &[u8]) -> Option<(Vec<String>, bool)> {
    let ty = text(s.by_field("type")?, src);
    let base = ty.split('<').next().unwrap_or("").trim();
    let last = base.rsplit("::").next().unwrap_or(base).to_ascii_lowercase();
    if !(last.contains("lock") || last.contains("mutex"))
        || !(last.ends_with("lock") || last.ends_with("guard"))
    {
        return None;
    }
    let d = kids(s)
        .into_iter()
        .find(|d| matches!(d.kind_str(), "init_declarator" | "function_declarator"))?;
    let all = text(d, src);
    if all.contains("defer_lock") || all.contains("try_to_lock") {
        return None;
    }
    let name = text(d.by_field("declarator")?, src);
    Some((vec![format!("{name}.unlock()")], false))
}

/// `std::thread`, `std::jthread`, `boost::thread`, or `thread` / `jthread`
/// written bare (under `using namespace std`).
fn cpp_thread_type(ty: &str) -> bool {
    let base = ty.split('<').next().unwrap_or("").trim();
    matches!(base, "std::thread" | "std::jthread" | "boost::thread" | "thread" | "jthread")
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
    let kinds = KINDS.get_or_init(|| {
        [
            (
                "thread_local",
                r"thread_local!|\bThreadLocal\b|\[\s*ThreadStatic\s*\]|\bAsyncLocal<|\bThreadLocal<|\bthread_local\b|\b_Thread_local\b|\b__thread\b|__declspec\(\s*thread\s*\)|\bthreading\.local\b|\bContextVar\(|\bThread\.current\[|@TaskLocal\b|\bDynamicVariable\b",
            ),
            (
                "atomic",
                r"\batomic\.\w+|\bAtomic[A-Z]\w*|\bInterlocked\b|\bstd::atomic\w*|\b_Atomic\b|\batomic_(int|uint|long|ulong|llong|ullong|bool|flag|size_t|intptr_t|uintptr_t|char)\b|\b\w+_atomic(_u?int)?_t\b|\b(Managed|Unsafe)?Atomic<|\bConcurrent::Atomic\w+|\bSwoole\\Atomic\b",
            ),
            (
                "channel",
                r"\bchan\b|\bChannel<|\bmpsc::|\bSyncSender<|\bBlockingQueue\b|\bBlockingCollection<|\b\w+BlockingQueue\b|\bcrossbeam|\b(queue|asyncio|multiprocessing)\.(Simple|Lifo|Priority|Joinable)?Queue\b|\bThread::(Sized)?Queue\b|\b(Sized)?Queue\.new\b|\bChannel\(|\bSwoole\\(Coroutine\\)?Channel\b",
            ),
            (
                "mutex",
                r"\bsync\.(RW)?Mutex\b|\bsync\.WaitGroup\b|\bsync\.Cond\b|\bMutex\b|\bRwLock\b|\bReentrant(ReadWrite)?Lock\b|\bStampedLock\b|\bReaderWriterLockSlim\b|\bSemaphoreSlim\b|\bSemaphore\b|\bCountDownLatch\b|\bCyclicBarrier\b|\bLock\b|\b\w+_(mutex|rwlock|spinlock|cond|barrier|shmtx)_t\b|\b(spinlock_t|mtx_t|cnd_t|sem_t|CRITICAL_SECTION|SRWLOCK)\b|\b(std|boost|absl)::(recursive_|timed_|recursive_timed_|shared_|shared_timed_)?mutex\b|\b(std|boost)::condition_variable(_any)?\b|\bstd::(counting|binary)_semaphore\b|\bstd::(latch|barrier)\b|\babsl::Mutex\b|\bport::Mutex\b|\bRLock\b|\bBoundedSemaphore\b|\b(threading|asyncio)\.(Condition|Event|Barrier)\b|\bNS(Recursive|Conditional)?Lock\b|\bNSCondition\b|\bos_unfair_lock\b|\bOSAllocatedUnfairLock\b|\bDispatchSemaphore\b|\bMonitor\.new\b|\bSwoole\\Lock\b",
            ),
            (
                "concurrent",
                r"\bConcurrent[A-Z]\w*|\bsync\.Map\b|\bDashMap\b|\bCopyOnWrite[A-Z]\w*|\bCollections\.synchronized\w+|\bConcurrent::(Map|Array|Hash|Set)\b|\bTrieMap\b|\bMutableStateFlow\b|\bSwoole\\Table\b",
            ),
            (
                "once",
                r"\bsync\.Once\b|\bOnceLock\b|\bOnceCell\b|\bLazyLock\b|\bLazy<|lazy_static!|\bpthread_once_t\b|\bonce_flag\b|\bby\s+lazy\b|\blazy\s+val\b",
            ),
            ("volatile", r"\bvolatile\b|@Volatile\b"),
        ]
        .into_iter()
        .map(|(k, re)| (k, regex::Regex::new(re).unwrap()))
        .collect()
    });
    let t = text(decl, src);
    let t = prefix(&t, 400);
    let guard = sync_of_guard()
        .captures(t)
        .and_then(|c| c.get(1).or_else(|| c.get(2)))
        .map(|m| m.as_str().to_string());
    (kinds.iter().find(|(_, re)| re.is_match(t)).map(|(k, _)| *k), guard)
}

/// C, C++: the lock clang's `GUARDED_BY(mu)` (or `ABSL_GUARDED_BY`) names
/// in a declaration as written, before the annotation was blanked for the
/// grammar.
pub fn guarded_in(written: &[u8]) -> Option<String> {
    let t = String::from_utf8_lossy(prefix_bytes(written, 400));
    sync_of_guard().captures(&t).and_then(|c| c.get(2)).map(|m| m.as_str().to_string())
}

fn prefix_bytes(b: &[u8], n: usize) -> &[u8] {
    &b[..b.len().min(n)]
}

fn sync_of_guard() -> &'static regex::Regex {
    use std::sync::OnceLock;
    static GUARD: OnceLock<regex::Regex> = OnceLock::new();
    GUARD.get_or_init(|| {
        regex::Regex::new(
            r#"@GuardedBy\(\s*"([^"]+)"\s*\)|\b(?:ABSL_)?GUARDED_BY\(\s*([^()]+?)\s*\)"#,
        )
        .unwrap()
    })
}

/// Swift: a property of an `actor`, or one isolated to the main actor
/// (`@MainActor`, on it or on its type): one task at a time touches it.
pub fn actor_isolated(n: Node, src: &[u8]) -> bool {
    let mut at = Some(n);
    for _ in 0..8 {
        let Some(x) = at else { break };
        if x.kind_str() == "property_declaration"
            && prefix(&text(x, src), 400).contains("@MainActor")
        {
            return true;
        }
        if matches!(x.kind_str(), "class_declaration" | "protocol_declaration") {
            let kind = x.by_field("declaration_kind").map(|k| text(k, src)).unwrap_or_default();
            let head = text(x, src);
            let head = head.split('{').next().unwrap_or("");
            return kind == "actor" || head.contains("@MainActor");
        }
        at = x.parent();
    }
    false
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
        // C, C++: a variable declared at file scope
        "declaration",
        // Scala, Python, Ruby, JavaScript / TypeScript
        "val_definition",
        "var_definition",
        "assignment",
        "lexical_declaration",
        "field_definition",
        "public_field_definition",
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
