//! Parsing one file: a per-thread parser per language, a deadline per parse,
//! and the facts the language module extracts.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use tree_sitter::{Node, ParseOptions, ParseState, Parser, Tree};

use crate::docs::{self, DocKind};
use crate::facts::FileFacts;
use crate::generic;
use crate::lang::{self, Lang};

thread_local! {
    static PARSERS: RefCell<HashMap<Lang, Parser>> = RefCell::new(HashMap::new());
    /// The language of the tree this thread parsed last: the one it reads.
    static CURRENT: Cell<Option<Lang>> = const { Cell::new(None) };
}

thread_local! {
    /// Names of library wrappers (`Optional`, `Future`, `Box`) that the file
    /// being read means as the project's own type of that name.
    static SHADOWED: RefCell<Option<std::sync::Arc<std::collections::HashSet<String>>>> =
        const { RefCell::new(None) };
}

/// Whether `name`, a library wrapper's, is the project's own type in the file
/// this thread is reading (`lib::reread_shadowed` says so).
pub fn shadowed(name: &str) -> bool {
    SHADOWED.with(|s| s.borrow().as_ref().is_some_and(|set| set.contains(name)))
}

/// Run `read` with `names` taken as the project's own types.
pub fn with_shadowed<T>(
    names: std::sync::Arc<std::collections::HashSet<String>>,
    read: impl FnOnce() -> T,
) -> T {
    SHADOWED.with(|s| *s.borrow_mut() = Some(names));
    let out = read();
    SHADOWED.with(|s| *s.borrow_mut() = None);
    out
}

/// The language of the tree this thread is reading (the last one it parsed).
/// A node does not say it: several grammars report no name.
pub fn current() -> Option<Lang> {
    CURRENT.with(Cell::get)
}

/// Parse `src` as `lang`, giving up after `deadline`. `Err(true)` when it timed
/// out, `Err(false)` when the grammar could not be loaded.
pub fn parse(lang: Lang, src: &[u8], deadline: Option<Duration>) -> Result<Tree, bool> {
    CURRENT.with(|c| c.set(Some(lang)));
    PARSERS.with(|cell| {
        let mut parsers = cell.borrow_mut();
        let parser = match parsers.entry(lang) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(v) => {
                let mut p = Parser::new();
                p.set_language(&(lang.spec().grammar)()).map_err(|_| false)?;
                v.insert(p)
            }
        };
        let start = Instant::now();
        let mut timed_out = false;
        let mut progress = |_: &ParseState| {
            if deadline.is_some_and(|d| start.elapsed() > d) {
                timed_out = true;
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let mut read = |i: usize, _| if i < src.len() { &src[i..] } else { &[][..] };
        let tree = parser.parse_with_options(
            &mut read,
            None,
            Some(ParseOptions::new().progress_callback(&mut progress)),
        );
        // a cancelled parse leaves the parser mid-document
        parser.reset();
        match tree {
            Some(t) => Ok(t),
            None => Err(timed_out),
        }
    })
}

/// The facts of one source file. `lang` is the detected language (or `None` for
/// a document, which `doc` then names).
/// A node's child by field name, with the name's field id worked out once
/// per language and thread: tree-sitter's own `child_by_field_name` looks the
/// name up among all the language's field names, by string, at every call
/// (a third of the time spent reading files went there).
pub trait Fields<'t> {
    fn by_field(&self, name: &str) -> Option<Node<'t>>;
}

impl<'t> Fields<'t> for Node<'t> {
    #[inline]
    fn by_field(&self, name: &str) -> Option<Node<'t>> {
        field_id(self, name).and_then(|id| self.child_by_field_id(id.get()))
    }
}

/// A node's kind, from a table of its language's kind names made once per
/// thread: tree-sitter's own `kind` measures the name and checks it is
/// UTF-8 at every call (a fifth of the time spent reading files).
pub trait Kinds<'t> {
    fn kind_str(&self) -> &'t str;
}

impl<'t> Kinds<'t> for Node<'t> {
    #[inline]
    fn kind_str(&self) -> &'t str {
        let id = self.kind_id() as usize;
        let lang = self.language();
        let at = &*lang as *const tree_sitter::Language as *const usize;
        let key = unsafe { *at };
        let (ptr, len) = KINDS.with(|kinds| {
            let mut kinds = kinds.borrow_mut();
            if kinds.0 != key {
                // (the names of a language's kinds, as tree-sitter keeps them:
                // they live as long as the language, which outlives its trees)
                let names = (0..lang.node_kind_count())
                    .map(|i| {
                        lang.node_kind_for_id(i as u16)
                            .map_or((std::ptr::null(), 0), |n| (n.as_ptr(), n.len()))
                    })
                    .collect();
                *kinds = (key, names);
            }
            kinds.1.get(id).copied().unwrap_or((std::ptr::null(), 0))
        });
        if ptr.is_null() {
            return self.kind();
        }
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(ptr, len)) }
    }
}

type KindNames = (usize, Vec<(*const u8, usize)>);

thread_local! {
    static KINDS: std::cell::RefCell<KindNames> = const { std::cell::RefCell::new((0, Vec::new())) };
}

/// A hasher for keys that are already spread out (pointers, lengths).
#[derive(Default)]
struct PtrHasher(u64);

impl std::hash::Hasher for PtrHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn write_usize(&mut self, n: usize) {
        self.0 = (self.0.rotate_left(5) ^ n as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// (language, name's address, name's length) -> the name and its field id.
type FieldIds = std::collections::HashMap<
    (usize, usize, usize),
    (Box<str>, Option<std::num::NonZeroU16>),
    std::hash::BuildHasherDefault<PtrHasher>,
>;

fn field_id(n: &Node, name: &str) -> Option<std::num::NonZeroU16> {
    thread_local! {
        static IDS: std::cell::RefCell<FieldIds> = std::cell::RefCell::new(FieldIds::default());
    }
    let lang = n.language();
    // (a language is a pointer to its tables: that pointer names it)
    let at = &*lang as *const tree_sitter::Language as *const usize;
    let key = (unsafe { *at }, name.as_ptr() as usize, name.len());
    IDS.with(|ids| {
        let mut ids = ids.borrow_mut();
        // (most names are literals, at one address each; another name at an
        // address a known one had is looked up again)
        if let Some((known, id)) = ids.get(&key) {
            if **known == *name {
                return *id;
            }
        }
        let id = lang.field_id_for_name(name);
        ids.insert(key, (name.into(), id));
        id
    })
}

/// Nanoseconds spent in each step of `file_facts`, summed over the threads
/// that read files (a measurement: `GRAPHLORE_TRACE_STATS=1`).
pub static STEP_NS: [std::sync::atomic::AtomicU64; 6] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];
pub const STEPS: [&str; 6] =
    ["prepare", "tree-sitter", "definitions", "test regions", "references", "http"];

fn step(i: usize, since: &mut std::time::Instant) {
    let now = std::time::Instant::now();
    STEP_NS[i].fetch_add((now - *since).as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
    *since = now;
}

pub fn file_facts(
    rel: &str,
    src: &[u8],
    lang: Option<Lang>,
    doc: Option<DocKind>,
    deadline: Option<Duration>,
) -> FileFacts {
    if let Some(kind) = doc {
        let mut facts = FileFacts::new(rel.to_string(), None, true, src);
        facts.headings = docs::headings(kind, src);
        facts.doc_mentions = docs::mentions(kind, src);
        return facts;
    }
    let mut facts = FileFacts::new(rel.to_string(), lang, false, src);
    let Some(lang) = lang else { return facts };
    let original = src;
    let mut at = std::time::Instant::now();
    let prepared = prepare(lang, src);
    let src = &prepared[..];
    step(0, &mut at);
    match parse(lang, src, deadline) {
        Ok(tree) => {
            step(1, &mut at);
            let root = tree.root_node();
            let module = lang.module();
            facts.parse.has_error = root.has_error();
            facts.defs = generic::walk_defs(module, root, src);
            if lang == Lang::C && rel.ends_with(".c") && facts.parse.has_error {
                facts.parse.not_recovered = unrecovered_c_definitions(original, &facts.defs);
            }
            if lang == Lang::Rust {
                let mut nodes = vec![(root, Vec::new())];
                while let Some((n, inline)) = nodes.pop() {
                    if !module.enabled(n, src) {
                        continue;
                    }
                    let outlined = n.kind_str() == "mod_item" && n.by_field("body").is_none();
                    if outlined {
                        if let Some(name) = n.by_field("name") {
                            let name = generic::text(name, src);
                            facts.local_modules.push(name.clone());
                            if let Some(path) = crate::lang::rust::module_path(n, src) {
                                facts.module_paths.push((inline.clone(), name, path));
                            }
                        }
                    }
                    for child in generic::kids(n) {
                        let mut nested = inline.clone();
                        if n.kind_str() == "mod_item" && n.by_field("body").is_some() {
                            if let Some(name) = n.by_field("name") {
                                nested.push(generic::text(name, src));
                            }
                        }
                        nodes.push((child, nested));
                    }
                }
            }
            step(2, &mut at);
            facts.test_regions = module.test_regions(root, src);
            step(3, &mut at);
            crate::refs::read(module, root, src, &mut facts);
            step(4, &mut at);
            crate::http::read(lang, root, src, &mut facts);
            step(5, &mut at);
            for d in facts.defs.iter_mut() {
                d.is_test = facts
                    .test_regions
                    .iter()
                    .any(|(lo, hi)| *lo <= d.def_line && d.def_line <= *hi);
            }
        }
        Err(timed_out) => facts.parse.timed_out = timed_out,
    }
    facts
}

/// A deliberately narrow, lower-bound C definition scan for the build report:
/// a name and `(` at column zero, a `{` at column zero within twelve lines and
/// a later `}` at column zero. It runs only on a file whose tree has an error.
/// An all-capital header is a macro, not a function candidate. Two conditional
/// headers of one body both match the definition's name and closing line.
fn unrecovered_c_definitions(src: &[u8], defs: &[crate::Def]) -> Vec<crate::facts::UnrecoveredDef> {
    let lines: Vec<&[u8]> = src.split(|b| *b == b'\n').collect();
    // `closing[i]` is the next column-zero `}` at or after line `i`. Computing
    // it backwards keeps this scan linear even for generated source files.
    let mut closing = vec![None; lines.len()];
    let mut next = None;
    for i in (0..lines.len()).rev() {
        if lines[i].first() == Some(&b'}') {
            next = Some(i);
        }
        closing[i] = next;
    }
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let n = line.iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
        if n == 0 || line.get(n) != Some(&b'(') {
            continue;
        }
        let name = &line[..n];
        if !name.iter().any(|b| b.is_ascii_lowercase()) {
            continue;
        }
        let Some(open) =
            (i + 1..(i + 13).min(lines.len())).find(|&j| lines[j].first() == Some(&b'{'))
        else {
            continue;
        };
        let Some(close) = closing[open] else { continue };
        let line_no = (i + 1) as u32;
        let end_line = (close + 1) as u32;
        let recovered = defs.iter().any(|d| {
            d.kind.is_callable()
                && !d.decl_only
                && d.name.as_bytes() == name
                && d.end_line == end_line
        });
        if !recovered {
            out.push(crate::facts::UnrecoveredDef {
                name: String::from_utf8_lossy(name).into_owned(),
                line: line_no,
            });
        }
    }
    out
}

/// The facts of a file given only its path and contents (detects the language).
/// The source as the parser is given it: unchanged, or with what would
/// mislead the grammar blanked.
fn prepare(lang: Lang, src: &[u8]) -> Cow<'_, [u8]> {
    // C, C++: the branches of an `#if` that each leave a brace open are one
    // piece of code written twice; the parser is given the first
    // (C#: an `#if` in the middle of an expression is parsed once)
    // (C, C++: `class EXPORT_MACRO Name {` is read without the macro)
    let mut out = Cow::Borrowed(src);
    if matches!(lang, Lang::C | Lang::Cpp) {
        if let Some(b) = blank_class_macros(&out) {
            out = Cow::Owned(b);
        }
        // (and `int n GUARDED_BY(mu);` without the macro)
        if let Some(b) = blank_annotation_macros(&out) {
            out = Cow::Owned(b);
        }
        // (`u_char * ngx_cdecl` above a function name: a calling-convention
        // macro the grammar cannot read before preprocessing)
        if let Some(b) = blank_declarator_macros(&out) {
            out = Cow::Owned(b);
        }
    }
    let blanked = match lang {
        Lang::C | Lang::Cpp => blank_duplicate_branches(&out),
        Lang::CSharp => blank_expression_branches(&out),
        // (Kotlin: `internal external interface A { … }` without `external`)
        Lang::Kotlin => blank_kotlin_external(&out),
        _ => None,
    };
    if let Some(b) = blanked {
        out = Cow::Owned(b);
    }
    out
}

/// The definitions of one source file and nothing else: `file_facts`'s
/// `defs` without reading references, requests or tests. C++ reads them all,
/// because whether a declaration is a misread variable (`Def::unspanned`)
/// depends on the function's locals.
pub fn defs_for_source(rel: &str, src: &[u8], deadline: Option<Duration>) -> Vec<crate::Def> {
    if docs::detect(rel).is_some() {
        return Vec::new();
    }
    let Some(lang) = lang::detect(rel, Some(src)) else {
        return Vec::new();
    };
    if lang == Lang::Cpp {
        return file_facts(rel, src, Some(lang), None, deadline).defs;
    }
    let prepared = prepare(lang, src);
    match parse(lang, &prepared, deadline) {
        Ok(tree) => generic::walk_defs(lang.module(), tree.root_node(), &prepared),
        Err(_) => Vec::new(),
    }
}

pub fn facts_for_source(rel: &str, src: &[u8], deadline: Option<Duration>) -> FileFacts {
    if let Some(kind) = docs::detect(rel) {
        return file_facts(rel, src, None, Some(kind), deadline);
    }
    file_facts(rel, src, lang::detect(rel, Some(src)), None, deadline)
}

/// C#: an `#if` … `#else` … `#endif` that opens in the middle of an expression
/// or a declaration (the code line before it ends none: `? null` before
/// `#if NET` / `: new A(x)` / `#else` / `: new A()`) is one piece of code
/// written once per configuration; the parser, seeing every branch, loses the
/// type around. The source with the directive lines and every branch but the
/// first blanked, or `None` when no group is like that; of a group with one
/// branch only the two directive lines go, its lines being part of the
/// expression. A group whose first branch leaves a brace open or closes one
/// it did not open (`#if NET` / `if (!OperatingSystem.IsBrowser()) {` /
/// `#endif`, closed by a `}` in a later group) is treated the same: the
/// parser, pairing the brace inside the group, loses the members after it.
/// `spans.py`'s `_blank_expression_branches` is the same rule.
pub fn blank_expression_branches(src: &[u8]) -> Option<Vec<u8>> {
    if !src.windows(3).any(|w| w == b"#if") {
        return None;
    }
    let lines: Vec<&[u8]> = src.split(|b| *b == b'\n').collect();
    let trim = |l: &[u8]| -> (usize, usize) {
        let lo = l.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(l.len());
        let hi = l.iter().rposition(|c| !c.is_ascii_whitespace()).map_or(lo, |i| i + 1);
        (lo, hi)
    };
    let mut blank: Vec<(usize, usize)> = Vec::new(); // line ranges, inclusive
                                                     // (opened inside an expression, its directive lines, the braces its
                                                     // first branch leaves open)
    let mut stack: Vec<(bool, Vec<usize>, i64)> = Vec::new();
    let mut last: Option<u8> = None; // how the last line of code ends
    for (li, line) in lines.iter().enumerate() {
        let (lo, hi) = trim(line);
        let t = &line[lo..hi];
        if t.first() == Some(&b'#') {
            let rest = &t[1..];
            let i = rest.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(rest.len());
            let word: Vec<u8> =
                rest[i..].iter().take_while(|c| c.is_ascii_alphabetic()).copied().collect();
            match word.as_slice() {
                b"if" => {
                    let inside = last.is_some_and(|c| !b";{}],)".contains(&c));
                    stack.push((inside, vec![li], 0));
                }
                b"elif" | b"else" => {
                    if let Some(g) = stack.last_mut() {
                        g.1.push(li);
                    }
                }
                b"endif" => {
                    if let Some((inside, directives, open)) = stack.pop() {
                        if inside || open != 0 {
                            blank.push((directives[0], directives[0]));
                            blank.push((directives.get(1).copied().unwrap_or(li), li));
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let cut = t.windows(2).position(|w| w == b"//").unwrap_or(t.len());
        let (_, end) = trim(&t[..cut]);
        if end > 0 {
            last = Some(t[end - 1]);
            let code = &t[..end];
            let open = code.iter().filter(|c| **c == b'{').count() as i64
                - code.iter().filter(|c| **c == b'}').count() as i64;
            for g in stack.iter_mut().filter(|g| g.1.len() == 1) {
                g.2 += open;
            }
        }
    }
    if blank.is_empty() {
        return None;
    }
    let mut out = src.to_vec();
    let mut starts = Vec::with_capacity(lines.len());
    let mut at = 0;
    for l in &lines {
        starts.push(at);
        at += l.len() + 1;
    }
    for (lo, hi) in blank {
        for li in lo..=hi {
            for b in &mut out[starts[li]..starts[li] + lines[li].len()] {
                if *b != b'\r' {
                    *b = b' ';
                }
            }
        }
    }
    Some(out)
}

/// Kotlin: `internal external interface RegExpMatch { … }`. `external` says
/// the declaration is implemented outside Kotlin (JavaScript, Wasm) and
/// nothing about its name or members, but the engine's grammar
/// (tree-sitter-kotlin-sg 0.4) reads `internal external interface A { … }`
/// followed by another such declaration as infix expressions, and loses the
/// type. The source with every `external` among a declaration's modifiers
/// blanked (each byte a space), or `None` when there is none. `spans.py`'s
/// `_blank_kotlin_external` is the same rule.
pub fn blank_kotlin_external(src: &[u8]) -> Option<Vec<u8>> {
    if !src.windows(8).any(|w| w == b"external") {
        return None;
    }
    static PATTERN: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        regex::bytes::Regex::new(
            r"(?m)^[ \t]*(?:@[A-Za-z_][A-Za-z0-9_.]*(?:\([^()\n]*\))?[ \t]+)*(?:(?:public|private|internal|protected|abstract|open|final|sealed|data|inline|value|expect|actual|annotation|enum|inner|override|lateinit|const|suspend|operator|infix|tailrec|companion)[ \t]+)*(external)[ \t]+(?:(?:public|private|internal|protected|abstract|open|final|sealed|data|inline|value|expect|actual|annotation|enum|inner|override|lateinit|const|suspend|operator|infix|tailrec|companion|fun)[ \t]+)*(?:class|interface|object|fun|val|var|typealias)\b",
        )
        .expect("a valid pattern")
    });
    let mut out: Option<Vec<u8>> = None;
    for found in pattern.captures_iter(src) {
        let Some(m) = found.get(1) else { continue };
        let buf = out.get_or_insert_with(|| src.to_vec());
        for b in &mut buf[m.start()..m.end()] {
            *b = b' ';
        }
    }
    out
}

/// C, C++: `class LEVELDB_EXPORT Env {`, `struct API_EXPORT Options : Base {`.
/// A macro between the keyword and the name is nothing to the language once
/// expanded (an attribute, or nothing), but the parser, which sees no
/// expansion, takes it for the type's name and the rest for a function
/// (`Env { … }`), so the members belong to no class. The source with such a
/// macro blanked (each byte a space: bytes and lines stay where they were), or
/// `None` when there is none. A macro is a name in capitals of three
/// characters at least, with another name after it and then `{`, a base list
/// or `final`. `spans.py`'s `_blank_class_macros` is the same rule.
pub fn blank_class_macros(src: &[u8]) -> Option<Vec<u8>> {
    static PATTERN: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
    let pattern = PATTERN.get_or_init(|| {
        regex::bytes::Regex::new(
            r"\b(?:class|struct|union)[ \t]+([A-Z][A-Z0-9_]{2,})[ \t]+[A-Za-z_][A-Za-z0-9_]*[ \t\r\n]*(?:\{|:[^:]|final\b)",
        )
        .expect("a valid pattern")
    });
    let mut out: Option<Vec<u8>> = None;
    for found in pattern.captures_iter(src) {
        let Some(m) = found.get(1) else { continue };
        let buf = out.get_or_insert_with(|| src.to_vec());
        for b in &mut buf[m.start()..m.end()] {
            *b = b' ';
        }
    }
    out
}

/// C, C++: `u_char * ngx_cdecl` on the line above `ngx_sprintf(…)`. A calling-
/// convention or export macro between a function's return type and its name is
/// not necessarily in capitals. Left in, the grammar reads an expression and
/// its error recovery can swallow several following definitions. Blank just
/// the extra identifier, keeping every byte and line in place. Requiring a
/// separate type word (and either whitespace or a pointer before the macro)
/// leaves the usual `static ngx_int_t\nngx_epoll_init(…)` header untouched.
pub fn blank_declarator_macros(src: &[u8]) -> Option<Vec<u8>> {
    static PATTERN: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
    // A simple header line followed by a function name. The header is checked
    // as words below: regex backtracking must not turn `static ngx_int_t` into
    // a type `static` plus a macro `ngx_int_t`.
    let pattern = PATTERN.get_or_init(|| {
        regex::bytes::Regex::new(r"(?m)^([^\n;{}()]*?)\r?\n[A-Za-z_][A-Za-z0-9_]*[ \t]*\(")
            .expect("a valid pattern")
    });
    const MODIFIERS: &[&str] = &[
        "static", "extern", "inline", "const", "volatile", "register", "typedef", "struct",
        "union", "enum",
    ];
    const WORDS: &[&str] = &[
        "static", "extern", "inline", "const", "volatile", "register", "typedef", "struct",
        "union", "enum", "unsigned", "signed", "long", "short", "int", "char", "void", "float",
        "double", "auto", "bool", "_Bool",
    ];
    let mut out: Option<Vec<u8>> = None;
    for found in pattern.captures_iter(src) {
        let Some(header) = found.get(1) else { continue };
        let bytes = header.as_bytes();
        let mut end = bytes.len();
        while end > 0 && bytes[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        let mut start = end;
        while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
            start -= 1;
        }
        if start == end || !(bytes[start].is_ascii_alphabetic() || bytes[start] == b'_') {
            continue;
        }
        let name = &bytes[start..end];
        if WORDS.iter().any(|w| w.as_bytes() == name) {
            continue;
        }
        let prefix = &bytes[..start];
        if !prefix.last().is_some_and(|b| b.is_ascii_whitespace() || *b == b'*')
            || prefix.iter().any(|b| matches!(b, b'#' | b'/' | b'=' | b'\'' | b'"'))
        {
            continue;
        }
        let has_type = prefix
            .split(|b| !b.is_ascii_alphanumeric() && *b != b'_')
            .filter(|w| !w.is_empty())
            .any(|w| !MODIFIERS.iter().any(|m| m.as_bytes() == w));
        if !has_type {
            continue;
        }
        let buf = out.get_or_insert_with(|| src.to_vec());
        for b in &mut buf[header.start() + start..header.start() + end] {
            *b = b' ';
        }
    }
    out
}

/// Words a declarator name is never: what stands before a call statement
/// (`return FOO(x);`) and the words of a type (`static int ADD(int a);`).
const NOT_DECLARATOR: &[&str] = &[
    "return",
    "case",
    "throw",
    "else",
    "do",
    "goto",
    "co_return",
    "co_yield",
    "co_await",
    "sizeof",
    "alignof",
    "new",
    "delete",
    "typedef",
    "using",
    "namespace",
    "struct",
    "class",
    "union",
    "enum",
    "if",
    "while",
    "for",
    "switch",
    "catch",
    "int",
    "char",
    "void",
    "long",
    "short",
    "unsigned",
    "signed",
    "float",
    "double",
    "bool",
    "auto",
    "static",
    "inline",
    "extern",
    "volatile",
    "constexpr",
    "consteval",
    "constinit",
    "virtual",
    "explicit",
    "register",
    "mutable",
    "thread_local",
    "friend",
    "operator",
    "template",
    "typename",
    "public",
    "private",
    "protected",
    "const",
    "override",
    "final",
    "noexcept",
];
/// Of those, the words that end a function's declarator (`void g() const
/// LOCKS_EXCLUDED(mu)`).
const AFTER_PARAMS: &[&str] = &["const", "override", "final", "noexcept"];
/// How far back the `(` a parameter list opens with is looked for.
const LOOKBACK: usize = 2000;
const CONTROL: &[&str] = &[
    "if", "while", "for", "switch", "catch", "return", "sizeof", "alignof", "decltype", "typeof",
    "defined",
];

/// C, C++: `int count GUARDED_BY(mu);` and `void f() REQUIRES(mu);` with the
/// macro blanked. An all-capital macro written after a declaration's name or
/// parameters (clang's thread-safety annotations, `ABSL_GUARDED_BY`) expands
/// to an attribute, but the parser takes it for the declarator: the field is
/// lost and a function named after the macro is made up. A macro counts when
/// what stands before it is a declarator name (an identifier after a type, not
/// a keyword) or a parameter list (`)` not closing an `if`, a `while`, …),
/// optionally followed by `const` / `override` / `noexcept`, on its line or at
/// the start of the next, and when its
/// arguments declare no parameter (`ADD(int a)` is a function). Each byte of
/// the macro becomes a space, or `None` when there is none. So does a macro
/// alone on an indented line before a line that starts with a call (Unity's
/// `EXPECT_ABORT_BEGIN` / `TEST_ASSERT(0);`, Qt's `Q_OBJECT` / `Window(int
/// w);`): a statement or nothing once expanded, which the parser takes for
/// the type of a declaration the next line would be. `spans.py`'s
/// `_blank_annotation_macros` is the same rule.
pub fn blank_annotation_macros(src: &[u8]) -> Option<Vec<u8>> {
    static PATTERN: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
    static PARAM: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
    if !src.contains(&b'(') {
        return None;
    }
    let pattern = PATTERN.get_or_init(|| {
        regex::bytes::Regex::new(
            r"(?m)^([^#\n]*?)([A-Za-z_][A-Za-z0-9_]*|\)|\])(?:[ \t]+|[ \t]*\r?\n[ \t]*)([A-Z][A-Z0-9_]{2,}[ \t]*\(([^()\n]*)\))[ \t]*(?:;|\{|=|,|(:)(?:[^:]|$))",
        )
        .expect("a valid pattern")
    });
    let param = PARAM.get_or_init(|| {
        regex::bytes::Regex::new(r"[A-Za-z_][A-Za-z0-9_]*[ \t*&]+[A-Za-z_]")
            .expect("a valid pattern")
    });
    let trim_end = |b: &[u8]| -> usize {
        let mut k = b.len();
        while k > 0 && (b[k - 1] == b' ' || b[k - 1] == b'\t') {
            k -= 1;
        }
        k
    };
    static STATEMENT: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
    let statement = STATEMENT.get_or_init(|| {
        regex::bytes::Regex::new(
            r"(?m)^[ \t]+([A-Z][A-Z0-9_]{2,})[ \t]*\r?\n[ \t]*[A-Za-z_][A-Za-z0-9_]*[ \t]*\(",
        )
        .expect("a valid pattern")
    });
    let mut out: Option<Vec<u8>> = None;
    for found in statement.captures_iter(src) {
        let Some(m) = found.get(1) else { continue };
        let buf = out.get_or_insert_with(|| src.to_vec());
        for b in &mut buf[m.start()..m.end()] {
            *b = b' ';
        }
    }
    for found in pattern.captures_iter(src) {
        let (Some(g1), Some(g2), Some(g3), Some(g4)) =
            (found.get(1), found.get(2), found.get(3), found.get(4))
        else {
            continue;
        };
        if param.is_match(g4.as_bytes()) {
            continue;
        }
        let before = &g1.as_bytes()[..trim_end(g1.as_bytes())];
        let mut word = g2.as_bytes();
        // where the `)` of a parameter list is
        let mut close = g2.start();
        let is = |w: &[u8], set: &[&str]| set.iter().any(|s| s.as_bytes() == w);
        if is(word, AFTER_PARAMS) {
            if before.last() != Some(&b')') {
                continue;
            }
            word = b")";
            close = g1.start() + before.len() - 1;
        } else if word != b")" && word != b"]" {
            // (`]`: an array's declarator, `int stats_[4] GUARDED_BY(mu);`)
            let typeish = before.last().is_some_and(|c| {
                c.is_ascii_alphanumeric() || matches!(c, b'_' | b'*' | b'&' | b'>')
            });
            if is(word, NOT_DECLARATOR) || !typeish {
                continue;
            }
        }
        // (`:` only after a parameter list: a constructor's mem-initializers,
        // `explicit MutexLock(Mutex* mu) EXCLUSIVE_LOCK_FUNCTION(mu) : mu_(mu)`)
        if found.get(5).is_some() && word != b")" {
            continue;
        }
        if word == b")" {
            // the word before the `(` this closes, on this line or one above
            // (`Status Recover(VersionEdit* edit,` / `bool* save)` / `REQUIRES(mu);`)
            let before = &src[close.saturating_sub(LOOKBACK)..close];
            let mut depth = 1;
            let mut i = before.len() as isize - 1;
            while i >= 0 && depth > 0 {
                match before[i as usize] {
                    b')' => depth += 1,
                    b'(' => depth -= 1,
                    _ => {}
                }
                i -= 1;
            }
            if depth > 0 {
                continue;
            }
            let head = &before[..(i + 1) as usize];
            let head = &head[..trim_end(head)];
            let mut k = head.len();
            while k > 0
                && (head[k - 1].is_ascii_alphanumeric()
                    || matches!(head[k - 1], b'_' | b':' | b'~'))
            {
                k -= 1;
            }
            let callee = head[k..].rsplit(|c| *c == b':').next().unwrap_or_default();
            if callee.is_empty() || is(callee, CONTROL) {
                continue;
            }
        }
        let buf = out.get_or_insert_with(|| src.to_vec());
        for b in &mut buf[g3.start()..g3.end()] {
            *b = b' ';
        }
    }
    out
}

/// C, C++: an `#if` group that splits a declaration, expression or brace is one
/// piece of code written once per configuration. Keep its first branch and
/// blank the directive lines and every later branch (each byte but a newline a
/// space, so source positions stay where they were). These shapes need this:
/// every branch opens the same brace; one branch opens or closes a brace its
/// group cannot balance (the matching brace can be in another `#if`); the first
/// branch begins/ends in an unfinished statement or continues it with an
/// operator; or a one-branch group holds only a label before the statement
/// after `#endif`. Ordinary conditional declarations and statements stay
/// untouched. `spans.py`'s
/// `_blank_duplicate_branches` covers the first shape.
pub fn blank_duplicate_branches(src: &[u8]) -> Option<Vec<u8>> {
    // the lines, as byte ranges without their newline
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    for (i, b) in src.iter().enumerate() {
        if *b == b'\n' {
            lines.push((start, i));
            start = i + 1;
        }
    }
    if start < src.len() {
        lines.push((start, src.len()));
    }
    // A branch remembers its open braces and first/last significant bytes. A
    // group also remembers whether its directive started in an unfinished
    // statement.
    struct Branch {
        braces: i64,
        first: Option<u8>,
        last: Option<u8>,
    }
    struct Group {
        directives: Vec<usize>,
        branches: Vec<Branch>,
        inside: bool,
    }
    let unfinished = |c| !b";{}],):".contains(&c);
    let continues = |c| matches!(c, b'&' | b'|' | b'+');
    let mut stack: Vec<Group> = Vec::new();
    let mut blank: Vec<(usize, usize)> = Vec::new(); // line ranges, inclusive
    let mut in_comment = false;
    let mut continued = false; // a directive line ending in `\`
    let mut last = None;
    for (li, &(lo, hi)) in lines.iter().enumerate() {
        let line = &src[lo..hi];
        let was_continued = continued;
        continued = line.last() == Some(&b'\\') || (line.ends_with(b"\\\r"));
        if was_continued {
            continue;
        }
        let trimmed: &[u8] = {
            let i = line.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(line.len());
            &line[i..]
        };
        if !in_comment && trimmed.first() == Some(&b'#') {
            let rest = &trimmed[1..];
            let i = rest.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(rest.len());
            let word: Vec<u8> =
                rest[i..].iter().take_while(|c| c.is_ascii_alphabetic()).copied().collect();
            match word.as_slice() {
                b"if" | b"ifdef" | b"ifndef" => {
                    stack.push(Group {
                        directives: vec![li],
                        branches: vec![Branch { braces: 0, first: None, last: None }],
                        inside: last.is_some_and(unfinished),
                    });
                }
                b"elif" | b"else" | b"elifdef" | b"elifndef" => {
                    if let Some(g) = stack.last_mut() {
                        g.directives.push(li);
                        g.branches.push(Branch { braces: 0, first: None, last: None });
                    }
                }
                b"endif" => {
                    if let Some(g) = stack.pop() {
                        let first = &g.branches[0];
                        let braces = first.braces;
                        let first_byte = first.first;
                        let last_first = first.last;
                        let alike = g.branches.len() >= 2
                            && braces != 0
                            && g.branches.iter().all(|b| b.braces == braces);
                        let split = g.branches.len() == 1 && braces != 0;
                        let label = g.branches.len() == 1 && last_first == Some(b':');
                        let expression = g.inside
                            || last_first.is_some_and(unfinished)
                            || first_byte.is_some_and(continues);
                        if alike || split || expression || label {
                            for &d in &g.directives {
                                blank.push((d, d));
                            }
                            blank.push((li, li));
                            // Keep the first branch: the first window is the
                            // source between #if and the first #elif/#else.
                            for w in g.directives.windows(2).skip(1) {
                                blank.push((w[0] + 1, w[1] - 1));
                            }
                            if g.directives.len() >= 2 {
                                let last = g.directives[g.directives.len() - 1];
                                blank.push((last + 1, li - 1));
                            }
                        }
                        if let Some(parent) = stack.last_mut() {
                            if let Some(b) = parent.branches.last_mut() {
                                b.braces += braces;
                                if b.first.is_none() {
                                    b.first = first_byte;
                                }
                                if last_first.is_some() {
                                    b.last = last_first;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        // Braces and the first/last significant bytes outside comments,
        // strings and character literals. A comment's trailing `*/` is not an
        // expression.
        let mut delta = 0i64;
        let mut begin = None;
        let mut end = None;
        let mut i = 0;
        while i < line.len() {
            let c = line[i];
            if in_comment {
                if c == b'*' && line.get(i + 1) == Some(&b'/') {
                    in_comment = false;
                    i += 1;
                }
            } else if c == b'/' && line.get(i + 1) == Some(&b'/') {
                break;
            } else if c == b'/' && line.get(i + 1) == Some(&b'*') {
                in_comment = true;
                i += 1;
            } else if c == b'"' || c == b'\'' {
                if begin.is_none() {
                    begin = Some(c);
                }
                i += 1;
                while i < line.len() && line[i] != c {
                    if line[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                end = Some(c);
            } else if c == b'{' {
                delta += 1;
                if begin.is_none() {
                    begin = Some(c);
                }
                end = Some(c);
            } else if c == b'}' {
                delta -= 1;
                if begin.is_none() {
                    begin = Some(c);
                }
                end = Some(c);
            } else if !c.is_ascii_whitespace() {
                if begin.is_none() {
                    begin = Some(c);
                }
                end = Some(c);
            }
            i += 1;
        }
        if let Some(b) = stack.last_mut().and_then(|g| g.branches.last_mut()) {
            b.braces += delta;
            if b.first.is_none() {
                b.first = begin;
            }
            if end.is_some() {
                b.last = end;
            }
        }
        if end.is_some() {
            last = end;
        }
    }
    if blank.is_empty() {
        return None;
    }
    let mut out = src.to_vec();
    for (a, b) in blank {
        for &(lo, hi) in lines.get(a..=b.min(lines.len().saturating_sub(1))).unwrap_or(&[]) {
            for byte in &mut out[lo..hi] {
                if *byte != b'\r' {
                    *byte = b' ';
                }
            }
        }
    }
    Some(out)
}
