//! The generic definition rule, ported from graphlore's `spans.py`
//! (`_spans_treesitter` and its helpers). It walks any tree-sitter grammar: a
//! node is a definition when its type carries a hint word and it names itself —
//! a `name` field, a C/C++ declarator chain, or an identifier child in a grammar
//! without name fields. A type merely written in a signature is not a definition.
//!
//! Keep this in step with `spans.py`: the qualnames and line ranges it produces
//! are compared against that module by `tests/test_engine.py`.

use crate::parse::Fields;
use crate::parse::Kinds;
use tree_sitter::Node;

use crate::facts::{Def, DefKind, DefRare};
use crate::lang::{LanguageModule, Step};

/// Node-type hints of a definition (substring match).
const HINTS: &[&str] = &[
    "function",
    "method",
    "constructor",
    "class",
    "struct",
    "union",
    "interface",
    "enum",
    "trait",
    "module",
    "object",
    "type",
    "subroutine",
    "procedure",
    "package",
    "namespace",
    "record",
    "protocol",
];
/// Hints that must be a whole `_`-separated word: as substrings "impl" sits in
/// PHP's `simple_parameter` and "mod" in many names.
const WORD_HINTS: &[&str] = &["impl", "mod"];
/// Types that match a hint but name a use of a symbol, never its definition.
const NON_SYMBOL_SUFFIXES: &[&str] =
    &["_type", "_body", "_parameters", "_clause", "_identifier", "_annotation", "_parameter"];
/// Types that match a hint and carry a `name` field yet define nothing.
const CALL_TYPES: &[&str] = &[
    "template_function",
    "template_method",
    "call_expression",
    "function_declarator",
    "type_binding",
    "type_parameter",
    "constrained_type_parameter",
    "optional_type_parameter",
    "type_argument",
    "type_arguments",
    "type_parameter_declaration",
    "type_predicate",
    "tuple_type_item",
    "struct_expression",
    "macro_type_specifier",
];
/// Definitions whose grammar gives them a keyword, not a name.
const KEYWORD_NAMES: &[(&str, &str)] = &[
    ("init_declaration", "init"),
    ("deinit_declaration", "deinit"),
    ("subscript_declaration", "subscript"),
    ("secondary_constructor", "constructor"),
    ("indexer_declaration", "this[]"),
];
/// C# operators: named by the operator (`operator+`) or the type a conversion
/// gives (`operator string`), as C++'s `operator_name` is.
const OPERATOR_TYPES: &[&str] = &["operator_declaration", "conversion_operator_declaration"];
/// Definitions whose name is written with a mark the language calls them by:
/// a Rust macro is `name!` (and never answers a lookup of `name`).
const NAME_SUFFIX: &[(&str, &str)] = &[("macro_definition", "!")];
/// The child that names a declaration in a grammar without a `name` field.
const NAME_CHILD_TYPES: &[&str] = &["simple_identifier", "type_identifier", "identifier"];
/// C/C++ declarations with no body: spans only when they declare a function.
const PROTOTYPE_TYPES: &[&str] = &["declaration", "field_declaration"];
/// Callees that take a function to run later, not to wrap it.
const SCHEDULERS: &[&str] = &["setTimeout", "setInterval", "setImmediate", "queueMicrotask"];
const FUNCTION_VALUES: &[&str] =
    &["arrow_function", "function_expression", "function", "generator_function"];
/// Expressions whose value is the value they hold: `(f)`, `f as T`,
/// `f satisfies T`, `f!` (`_TS_TRANSPARENT_VALUES`).
const TRANSPARENT_VALUES: &[&str] =
    &["parenthesized_expression", "as_expression", "satisfies_expression", "non_null_expression"];
/// Nesting deeper than this is not walked (generated code); the walk uses an
/// explicit stack, so this bounds work, not the call stack.
const MAX_DEPTH: usize = 2000;

pub fn text(n: Node, src: &[u8]) -> String {
    String::from_utf8_lossy(&src[n.byte_range()]).into_owned()
}

/// The first `max` bytes of `s` at most, cut back to a char boundary so the
/// slice never falls inside a multibyte character (a byte index of `max` can
/// land inside one — a curly quote, an emoji — and slicing there panics).
/// Used to cap how much of a value the regex scanners read.
pub fn prefix(s: &str, max: usize) -> &str {
    let mut n = s.len().min(max);
    while n > 0 && !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

pub fn line(n: Node) -> u32 {
    n.start_position().row as u32 + 1
}

pub fn end_line(n: Node) -> u32 {
    n.end_position().row as u32 + 1
}

pub fn kids<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = n.walk();
    n.named_children(&mut cursor).collect()
}

/// All children, anonymous tokens included (keywords such as `interface`).
pub fn all_kids<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = n.walk();
    n.children(&mut cursor).collect()
}

fn keyword_name(kind: &str) -> Option<&'static str> {
    KEYWORD_NAMES.iter().find(|(k, _)| *k == kind).map(|(_, v)| *v)
}

/// `_is_ts_symbol`: whether a node type can be a definition.
pub fn is_symbol(kind: &str) -> bool {
    let t = kind.to_ascii_lowercase();
    if CALL_TYPES.contains(&t.as_str()) || NON_SYMBOL_SUFFIXES.iter().any(|s| t.ends_with(s)) {
        return false;
    }
    if SYMBOL_TYPES.contains(&t.as_str()) {
        return true;
    }
    // calls expose the callee under `name` but define nothing
    if t.contains("invocation") || t.contains("call") {
        return false;
    }
    if HINTS.iter().any(|h| t.contains(h)) {
        return true;
    }
    t.split('_').any(|w| WORD_HINTS.contains(&w))
}

/// `_ts_def_line`: the line a definition is written on, past the annotations,
/// attributes and decorators its grammar puts inside its node (Java, Kotlin,
/// Scala, C#, PHP, Swift: `@Entity` / `[Serializable]` / `#[Attr]` above
/// `class X`), as a compiler and Python's `def` line give it. A `modifiers`
/// group of annotations only is passed over too; one with a word in it
/// (`public`) is where the definition starts. The region still starts at the
/// first annotation (`region_start`).
pub fn def_line(node: Node) -> u32 {
    let annotation = |k: &str| {
        let k = k.to_ascii_lowercase();
        ["comment", "decorator", "annotation", "attribute"].iter().any(|h| k.contains(h))
    };
    for c in all_kids(node) {
        let k = c.kind_str();
        if annotation(k) {
            continue;
        }
        if k.to_ascii_lowercase().contains("modifier") && c.child_count() > 0 {
            match all_kids(c).into_iter().find(|g| !annotation(g.kind_str())) {
                Some(g) => return line(g),
                None => continue,
            }
        }
        return line(c);
    }
    line(node)
}

/// `_ts_region_start`: extend upward over adjacent doc comments, decorators,
/// annotations and attributes; a blank line detaches them.
pub fn region_start(node: Node, def_line: u32) -> u32 {
    let mut start = def_line;
    let mut prev = node.prev_named_sibling();
    while let Some(p) = prev {
        let pt = p.kind_str().to_ascii_lowercase();
        if !["comment", "decorator", "annotation", "attribute"].iter().any(|h| pt.contains(h)) {
            break;
        }
        if end_line(p) + 1 < start {
            break;
        }
        start = line(p);
        prev = p.prev_named_sibling();
    }
    start
}

/// `_ts_receiver_type`: Go `(c *Client)` -> `Client`.
fn receiver_type(recv: Node, src: &[u8]) -> Option<String> {
    let mut queue: std::collections::VecDeque<Node> = kids(recv).into();
    while let Some(n) = queue.pop_front() {
        if n.kind_str() == "type_identifier" {
            return Some(text(n, src));
        }
        queue.extend(kids(n));
    }
    None
}

/// `_ts_wrapped_function`: the function in `wrap(async (req, res) => {…})`.
fn wrapped_function<'t>(call: Node<'t>, src: &[u8]) -> Option<Node<'t>> {
    let f = call.by_field("function")?;
    let args = call.by_field("arguments")?;
    if f.kind_str() != "identifier" || SCHEDULERS.contains(&text(f, src).as_str()) {
        return None;
    }
    let found: Vec<Node> =
        kids(args).into_iter().filter(|a| FUNCTION_VALUES.contains(&a.kind_str())).collect();
    if found.len() != 1 || found[0].by_field("name").is_some() {
        return None;
    }
    Some(found[0])
}

/// `_ts_transparent_value`: the value an expression holds when its own value
/// is that value: `((s) => …) as Make` is the arrow function.
pub fn transparent_value(mut v: Node) -> Node {
    while TRANSPARENT_VALUES.contains(&v.kind_str()) {
        match kids(v).into_iter().find(|c| c.kind_str() != "comment") {
            Some(inner) => v = inner,
            None => break,
        }
    }
    v
}

/// `_ts_bound_function`: an anonymous function bound to a name.
pub fn bound_function<'t>(node: Node<'t>, src: &[u8]) -> Option<(String, Node<'t>)> {
    let mut name = node
        .by_field("name")
        .or_else(|| node.by_field("key"))
        .or_else(|| node.by_field("property"));
    let mut value = node.by_field("value");
    if name.is_none() && value.is_none() {
        let mut left = node.by_field("left");
        if let Some(l) = left {
            if l.kind_str() == "member_expression" {
                left = l.by_field("property");
            }
        }
        name = left;
        value = node.by_field("right");
    }
    let name = name?;
    let mut value = transparent_value(value?);
    if !name.kind_str().ends_with("identifier") {
        return None;
    }
    if value.kind_str() == "call_expression" {
        value = wrapped_function(value, src)?;
    }
    let vt = value.kind_str().to_ascii_lowercase();
    // (JS / TS `const Maker = class { … }`: a class expression is bound the
    // same way by a declaration, unless it writes the type its value has:
    // `let c: I = class { … }` is a value of `I`; an object's property is no
    // name of the module)
    if vt == "class"
        && (node.kind_str() != "variable_declarator" || node.by_field("type").is_some())
    {
        return None;
    }
    if vt != "class"
        && !["function", "arrow", "lambda", "closure", "func"].iter().any(|h| vt.contains(h))
    {
        return None;
    }
    if vt.ends_with("_type") {
        // a type written out (Go `map[string]func() int`), not a function
        return None;
    }
    if value.by_field("name").is_some() {
        return None;
    }
    Some((text(name, src), value))
}

/// `_ts_anonymous_class`: Java `new Callback() { … }`, Kotlin
/// `object : Callback<T> { … }`, Ruby `Request = Struct.new(:a) do … end`.
pub fn anonymous_class(node: Node, src: &[u8]) -> Option<String> {
    match node.kind_str() {
        "object_creation_expression" => {
            if !kids(node).iter().any(|c| c.kind_str() == "class_body") {
                return None;
            }
            node.by_field("type").map(|t| text(t, src))
        }
        "object_literal" => {
            let ks = kids(node);
            if !ks.iter().any(|c| c.kind_str() == "class_body") {
                return None;
            }
            // `object { … }`: no supertype written, the one it has is `Any`
            let Some(spec) = ks.iter().find(|c| c.kind_str() == "delegation_specifier") else {
                return Some("Any".to_string());
            };
            // `object : Base() { … }`: the type is in the constructor call
            let user = kids(*spec).into_iter().find_map(|c| match c.kind_str() {
                "user_type" => Some(c),
                "constructor_invocation" => {
                    kids(c).into_iter().find(|u| u.kind_str() == "user_type")
                }
                _ => None,
            })?;
            Some(text(user, src).split('<').next().unwrap_or_default().to_string())
        }
        "assignment" => {
            let left = node.by_field("left")?;
            let right = node.by_field("right")?;
            if left.kind_str() == "constant"
                && right.kind_str() == "call"
                && right.by_field("block").is_some()
            {
                Some(text(left, src))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn next_declarator<'t>(d: Node<'t>, also_qualified: bool) -> Option<Node<'t>> {
    d.by_field("declarator").or_else(|| {
        kids(d).into_iter().find(|c| {
            c.kind_str().ends_with("declarator")
                || (also_qualified && c.kind_str() == "qualified_identifier")
        })
    })
}

/// `_ts_declarator_name`: C/C++ `Session::Get` -> `Session.Get`.
fn declarator_name_node(node: Node) -> Option<Node> {
    let mut decl = node.by_field("declarator");
    for _ in 0..8 {
        let d = decl?;
        match d.kind_str() {
            "identifier"
            | "field_identifier"
            | "destructor_name"
            | "type_identifier"
            | "operator_name"
            | "qualified_identifier" => return Some(d),
            _ => {}
        }
        decl = next_declarator(d, true).or_else(|| {
            // (`typedef void (Cb)(int);`: the name in parentheses)
            (d.kind_str() == "parenthesized_declarator")
                .then(|| kids(d).into_iter().next())
                .flatten()
        });
    }
    None
}

fn declarator_name(node: Node, src: &[u8]) -> Option<String> {
    declarator_name_node(node).map(|d| text(d, src).replace("::", "."))
}

/// `_ts_braced_initializer`: a `function_definition` whose declarator is a
/// bare name (no parameter list) and whose "body" is one function, the
/// lambda of `std::function<R(T)> f{[…](T x) { … }};`: a variable with a brace
/// initializer. A real function the parser misread keeps its body of
/// statements.
fn braced_initializer(node: Node) -> bool {
    let (Some(decl), Some(body)) = (node.by_field("declarator"), node.by_field("body")) else {
        return false;
    };
    if decl.kind_str() != "identifier" {
        return false;
    }
    let stmts: Vec<Node> =
        kids(body).into_iter().filter(|c| !c.kind_str().contains("comment")).collect();
    stmts.len() == 1 && matches!(stmts[0].kind_str(), "function_definition" | "lambda_expression")
}

/// `_ts_macro_statement`: a `declaration` whose type is a macro call the
/// parser could not read (`TEST_ASSERT_EQUAL(p0, p1, 4);` followed by another
/// in a function the parser lost): two statements, no declaration.
fn macro_statement(node: Node) -> bool {
    node.by_field("type").is_some_and(|t| t.kind_str() == "macro_type_specifier" && t.has_error())
}

/// `_ts_test_macro_name`: C++ `TEST(Suite, Name) { … }`, `TEST_F(Fixture,
/// Name) { … }`: a function with no return type, named in capitals, given two
/// bare names. The test is `Suite.Name`, a method of the fixture when the
/// file defines one.
fn test_macro_name(node: Node, src: &[u8]) -> Option<String> {
    if node.kind_str() != "function_definition" || node.by_field("type").is_some() {
        return None;
    }
    let decl = node.by_field("declarator").filter(|d| d.kind_str() == "function_declarator")?;
    let name = decl.by_field("declarator").filter(|n| n.kind_str() == "identifier")?;
    let macro_name = text(name, src);
    let capitals = macro_name.len() >= 3
        && macro_name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && macro_name.as_bytes()[0].is_ascii_uppercase();
    if !capitals {
        return None;
    }
    let params = kids(decl.by_field("parameters")?);
    let bare = |p: &Node| {
        let inner = kids(*p);
        (p.kind_str() == "parameter_declaration"
            && inner.len() == 1
            && inner[0].kind_str() == "type_identifier")
            .then(|| text(inner[0], src))
    };
    match params.as_slice() {
        [a, b] => Some(format!("{}.{}", bare(a)?, bare(b)?)),
        _ => None,
    }
}

/// `_ts_declares_function`: `int f(void);`, not a variable or a field.
/// The name of `int (*fp)(void)` is behind a pointer, so `fp` is a variable;
/// in `int *f(void)` and `int (*f(void))(int)` it meets the function first.
fn declares_function(node: Node) -> bool {
    // A function-pointer field is the struct's callable slot: dispatch and
    // `o->read()` use that definition, unlike a file-scope pointer variable.
    if node.kind_str() == "field_declaration" {
        let mut decl = node.by_field("declarator");
        for _ in 0..8 {
            let Some(d) = decl else { return false };
            if d.kind_str() == "function_declarator" {
                return true;
            }
            decl = next_declarator(d, false);
        }
        return false;
    }
    let mut cur = declarator_name_node(node);
    while let Some(d) = cur.filter(|d| d.id() != node.id()) {
        match d.kind_str() {
            "function_declarator" => return true,
            "pointer_declarator" | "reference_declarator" | "array_declarator" => return false,
            _ => cur = d.parent(),
        }
    }
    false
}

/// `_ts_child_name`: a keyword (Swift `init`) or the first identifier child
/// (Kotlin).
fn child_name(node: Node, src: &[u8]) -> Option<String> {
    if let Some(k) = keyword_name(node.kind_str()) {
        return Some(k.to_string());
    }
    if OPERATOR_TYPES.contains(&node.kind_str()) {
        return operator_name(node, src);
    }
    let t = node.kind_str().to_ascii_lowercase();
    if !(t.ends_with("_declaration") || t.ends_with("_entry") || t.ends_with("type_alias"))
        || t.contains("package")
    {
        return None;
    }
    kids(node).into_iter().find(|c| NAME_CHILD_TYPES.contains(&c.kind_str())).map(|c| text(c, src))
}

/// `_ts_operator_name`: C# `operator +` -> `operator+`, `implicit operator
/// string(…)` -> `operator string`.
fn operator_name(node: Node, src: &[u8]) -> Option<String> {
    if node.kind_str() == "conversion_operator_declaration" {
        return node.by_field("type").map(|t| format!("operator {}", text(t, src)));
    }
    // (`operator +` is `operator+`; a word after `operator` keeps its
    // space, and what follows it: `operator true`, `operator checked +`)
    let all = all_kids(node);
    let at = all.iter().position(|c| c.kind_str() == "operator")?;
    let first = text(*all.get(at + 1)?, src);
    if !first.starts_with(|c: char| c.is_ascii_alphabetic()) {
        // (C# 14 `void operator +=(T x)`: the grammar reads `+` and leaves
        // the `=` as an error)
        let assigning =
            all.get(at + 2).is_some_and(|c| c.kind_str() == "ERROR" && text(*c, src).trim() == "=");
        return Some(format!("operator{first}{}", if assigning { "=" } else { "" }));
    }
    let words: Vec<String> = all[at + 1..]
        .iter()
        .take_while(|c| c.kind_str() != "parameter_list")
        .map(|c| text(*c, src))
        .collect();
    Some(format!("operator {}", words.join(" ")))
}

/// The other names of a definition that declares several (Swift `case a, b,
/// c`): every `name` field after the first, in an enum's node.
pub fn more_names<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    if !node.kind_str().contains("enum") {
        return Vec::new();
    }
    let mut cursor = node.walk();
    node.children_by_field_name("name", &mut cursor).skip(1).collect()
}

/// The generic classification of one node, in `spans.py`'s order.
pub fn classify<'t, M: LanguageModule + ?Sized>(m: &M, node: Node<'t>, src: &[u8]) -> Step<'t> {
    let kind = node.kind_str();
    let is_sym = m.is_symbol(kind) || keyword_name(kind).is_some();
    let def = |name: String| Step::Def {
        name,
        node,
        descend: node,
        region_start: None,
        owner: None,
        kind: None,
    };
    if let Some(k) = keyword_name(kind) {
        // a keyword-named definition (Swift `subscript`, whose `name` field is
        // its result type)
        return def(k.to_string());
    }
    if is_sym {
        if let Some(name_node) = node.by_field("name") {
            if kind.ends_with("_specifier") && node.by_field("body").is_none() {
                // C `struct config cfg` in a signature, or a forward declaration
                return Step::Descend;
            }
            if kind == "mod_item" && node.by_field("body").is_none() {
                return Step::Skip; // Rust `mod foo;` names a file
            }
            let owner = node.by_field("receiver").and_then(|r| receiver_type(r, src));
            let suffix = NAME_SUFFIX.iter().find(|(k, _)| *k == kind).map_or("", |(_, v)| *v);
            // (C# 14: an operator in an `extension` block is read as a local
            // function named `operator`, its symbol left as an error)
            let symbol = (kind == "local_function_statement" && text(name_node, src) == "operator")
                .then(|| name_node.next_sibling())
                .flatten()
                .filter(|e| e.kind_str() == "ERROR")
                .map(|e| text(e, src).trim().to_string())
                .unwrap_or_default();
            return Step::Def {
                name: format!("{}{symbol}{suffix}", text(name_node, src)),
                node,
                descend: node,
                region_start: None,
                owner,
                kind: None,
            };
        }
        if kind.to_ascii_lowercase().contains("impl") {
            if let Some(type_node) = node.by_field("type") {
                // Rust `impl Pool for Fixed`: a prefix, no span; generics stripped
                let base = type_node.by_field("type").unwrap_or(type_node);
                let t = text(base, src);
                return Step::Scope { prefix: t.clone(), owner: Some(t), descend: node };
            }
        }
    }
    if kind == "function_definition" && braced_initializer(node) {
        // C++ `std::function<R(T)> f{[…](T x) { … }};`: a variable whose
        // value is a lambda, read as a definition by `spans.py`'s grammar
        return Step::Descend;
    }
    let prototype =
        PROTOTYPE_TYPES.contains(&kind) && declares_function(node) && !macro_statement(node);
    if is_sym || prototype {
        if let Some(name) = test_macro_name(node, src).or_else(|| declarator_name(node, src)) {
            let kind = if prototype || kind == "function_definition" {
                Some(DefKind::Function)
            } else {
                None
            };
            return Step::Def { name, node, descend: node, region_start: None, owner: None, kind };
        }
    }
    if is_sym {
        if let Some(name) = child_name(node, src) {
            return def(name);
        }
    }
    if let Some(name) = anonymous_class(node, src) {
        return Step::Def {
            name,
            node,
            descend: node,
            region_start: None,
            owner: None,
            kind: Some(DefKind::Class),
        };
    }
    if m.bound_functions() {
        if let Some((name, f)) = bound_function(node, src) {
            let kind = if f.kind_str() == "class" { DefKind::Class } else { DefKind::Function };
            return Step::Def {
                name,
                node: f,
                descend: f,
                region_start: Some(line(f)),
                owner: None,
                kind: Some(kind),
            };
        }
    }
    Step::Descend
}

/// What a definition is, from its node type alone.
/// `spans._TS_SYMBOL_TYPES`: definitions whose node type has no hint word (C++
/// `using AsyncResponse = AsyncWrapper<Response>;`).
/// C# `delegate void Cb(…);`, Rust `macro_rules! name`, C# operators.
const SYMBOL_TYPES: &[&str] = &[
    "alias_declaration",
    "delegate_declaration",
    "macro_definition",
    "operator_declaration",
    "conversion_operator_declaration",
];

pub fn kind_of(kind: &str) -> DefKind {
    let t = kind.to_ascii_lowercase();
    let has = |h: &str| t.contains(h);
    let word = |w: &str| t.split('_').any(|p| p == w);
    if OPERATOR_TYPES.contains(&t.as_str())
        || t == "indexer_declaration"
        || t == "subscript_declaration"
    {
        DefKind::Method
    } else if t == "macro_definition" {
        DefKind::Function
    } else if t == "delegate_declaration" {
        DefKind::TypeAlias
    } else if has("enum")
        && ["variant", "member", "constant", "entry", "case", "assignment"].iter().any(|h| has(h))
    {
        DefKind::EnumMember
    } else if has("namespace") || has("package") || word("mod") {
        DefKind::Namespace
    } else if has("constructor") || t == "init_declaration" || t == "deinit_declaration" {
        DefKind::Constructor
    } else if has("method") {
        DefKind::Method
    } else if has("func")
        || has("subroutine")
        || has("procedure")
        || has("lambda")
        || has("arrow")
        || has("closure")
    {
        DefKind::Function
    } else if has("interface") || has("trait") || has("protocol") {
        DefKind::Interface
    } else if has("enum") {
        DefKind::Enum
    } else if has("struct") || has("union") {
        DefKind::Struct
    } else if has("class") || has("object") || has("record") {
        DefKind::Class
    } else if has("module") {
        DefKind::Module
    } else if has("type") || t == "alias_declaration" {
        DefKind::TypeAlias
    } else {
        DefKind::Other
    }
}

/// Split a possibly qualified name into (owner, bare name): `Session.Get`,
/// `Foo::Bar`, `Shop\Stack`, Lua's `M:method`.
fn split_qualified(name: &str) -> (Option<String>, String) {
    // (an Objective-C selector's colons are its own: `foo::` is one name)
    if crate::parse::current() == Some(crate::lang::Lang::ObjC) {
        return (None, name.to_string());
    }
    let mut normalized = name.replace("::", ".").replace('\\', ".");
    if crate::parse::current() == Some(crate::lang::Lang::Lua) {
        // `function M:method()` is `M.method` with an implicit `self`
        normalized = normalized.replace(':', ".");
    }
    let trimmed = normalized.trim_matches('.');
    match trimmed.rsplit_once('.') {
        Some((owner, bare)) if !owner.is_empty() && !bare.is_empty() => {
            (Some(owner.to_string()), bare.to_string())
        }
        _ => (None, trimmed.to_string()),
    }
}

struct Item<'t> {
    node: Node<'t>,
    prefix: String,
    parent: Option<usize>,
    owner: Option<String>,
    depth: usize,
}

fn push_children<'t>(
    stack: &mut Vec<Item<'t>>,
    of: Node<'t>,
    prefix: &str,
    parent: Option<usize>,
    owner: &Option<String>,
    depth: usize,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    let children = kids(of);
    for child in children.into_iter().rev() {
        stack.push(Item {
            node: child,
            prefix: prefix.to_string(),
            parent,
            owner: owner.clone(),
            depth: depth + 1,
        });
    }
}

/// Every definition under `root`, in source (pre-)order — the order and the
/// `(region_start, end_line, def_line, qualname)` values of `spans.py`.
pub fn walk_defs(m: &dyn LanguageModule, root: Node, src: &[u8]) -> Vec<Def> {
    let mut defs: Vec<Def> = Vec::new();
    let mut stack: Vec<Item> = Vec::new();
    push_children(&mut stack, root, "", None, &None, 0);
    let gated = m.may_disable(src);
    while let Some(item) = stack.pop() {
        if gated && !m.enabled(item.node, src) {
            continue;
        }
        match m.classify(item.node, src) {
            Step::Def { name, node, descend, region_start, owner, kind } => {
                // `namespace A::inline B`: `inline` qualifies how B is
                // opened; it is no part of B's name.
                let name = if crate::parse::current() == Some(crate::lang::Lang::Cpp)
                    && node.kind_str() == "namespace_definition"
                {
                    name.replace("::inline ", ".")
                } else {
                    name
                };
                let qual_name = if crate::parse::current() == Some(crate::lang::Lang::Cpp)
                    && node.kind_str() == "namespace_definition"
                {
                    name.replace("::", ".")
                } else {
                    name.clone()
                };
                let qual_base = match &owner {
                    Some(o) => format!("{o}.{qual_name}"),
                    None => qual_name,
                };
                let qualname = format!("{}{}", item.prefix, qual_base);
                let (name_owner, bare) = split_qualified(&name);
                let owner = owner.or(name_owner).or_else(|| item.owner.clone());
                let def_line = def_line(node);
                // a scope and no definition: its definitions are named as if
                // it were not there (C# 14 `extension(T x) { … }`)
                let scope_only = item.parent.is_some_and(|p| defs[p].kind.is_class_like())
                    && m.scope_only(node, src);
                let mut kind = if scope_only {
                    DefKind::Other
                } else {
                    kind.unwrap_or_else(|| m.kind_of(node, src))
                };
                let parent_class =
                    item.parent.map(|p| defs[p].kind.is_class_like()).unwrap_or(false);
                if kind == DefKind::Function && (parent_class || owner.is_some()) {
                    kind = DefKind::Method;
                }
                let children_owner =
                    if kind == DefKind::Extension { Some(bare.clone()) } else { None };
                defs.push(Def {
                    const_method: cpp_const_method(node, src),
                    blanket: false,
                    private: m.private_def(node, src),
                    explicit_interface: kids(node)
                        .into_iter()
                        .any(|c| c.kind_str() == "explicit_interface_specifier"),
                    is_override: m.override_def(node, src),
                    is_new: m.new_def(node, src),
                    is_static: m.static_def(node, src),
                    friend: node.parent().is_some_and(|p| p.kind_str() == "friend_declaration"),
                    deleted: kids(node).into_iter().any(|c| c.kind_str() == "delete_method_clause"),
                    enum_scoped: m.scoped_enum_def(node, src),
                    name: bare,
                    qualname: qualname.clone(),
                    kind,
                    region_start: region_start
                        .unwrap_or_else(|| m.region_start_in(node, line(node), src)),
                    def_line,
                    end_line: m.end_line(node),
                    parent: item.parent,
                    is_test: false,
                    extra: false,
                    // (Objective-C: a method an `@interface` or a
                    // `@protocol` declares, whose body an `@implementation`
                    // writes)
                    decl_only: PROTOTYPE_TYPES.contains(&node.kind_str())
                        || (node.kind_str() == "method_declaration"
                            && crate::parse::current() == Some(crate::lang::Lang::ObjC)),
                    container: false,
                    value_path: None,
                    declared_type: None,
                    written_head: None,
                    wraps: None,
                    keyed: false,
                    sealed: false,
                    rust_mut_self: false,
                    trait_impl: false,
                    anonymous: false,
                    misread: false,
                    block: false,
                    unspanned: false,
                    returned_out: false,
                    global: false,
                    field: false,
                    computed: false,
                    mutable: false,
                    operator: false,
                    params: None,
                    plist: Vec::new(),
                    returns: Vec::new(),
                    node_id: node.id(),
                    start_byte: node.start_byte(),
                    end_byte: node.end_byte(),
                    rare: DefRare {
                        indirect: false,
                        locks_closure: false,
                        returns_new: false,
                        owner_targs: Vec::new(),
                        owner,
                        object: None,
                        table: None,
                        value: None,
                        alias_args: Vec::new(),
                        property: None,
                        key: None,
                        returned_parts: Vec::new(),
                        returned_members: Vec::new(),
                        scope_lines: None,
                        scope_bytes: None,
                        targs: Vec::new(),
                        targ_elems: Vec::new(),
                        base_targs: Vec::new(),
                        rets: Vec::new(),
                        ret_names: Vec::new(),
                        part_sealed: Vec::new(),
                        elem: None,
                        receiver: None,
                        inline_body: None,
                        created_from: None,
                        metaclass: None,
                        match_args: Vec::new(),
                        companion: None,
                        model_name: None,
                        lambda_receiver: None,
                        self_params: Vec::new(),
                        attrs: Vec::new(),
                        type_params: Vec::new(),
                        type_bounds: Vec::new(),
                        type_bounds_all: Vec::new(),
                        type_defaults: Vec::new(),
                        where_bounds: Vec::new(),
                        sync: None,
                        guarded_by: None,
                    }
                    .boxed(),
                });
                let idx = defs.len() - 1;
                defs[idx].block = scope_only;
                for other in more_names(node) {
                    let mut d = defs[idx].clone();
                    d.name = text(other, src);
                    d.qualname = format!("{}{}", item.prefix, d.name);
                    defs.push(d);
                }
                let children_prefix =
                    if scope_only { item.prefix.clone() } else { format!("{qualname}.") };
                push_children(
                    &mut stack,
                    descend,
                    &children_prefix,
                    Some(idx),
                    &children_owner,
                    item.depth,
                );
            }
            Step::Scope { prefix, owner, descend } => {
                push_children(
                    &mut stack,
                    descend,
                    &format!("{}{}.", item.prefix, prefix),
                    item.parent,
                    &owner,
                    item.depth,
                );
            }
            Step::Skip => {}
            Step::Descend => {
                push_children(
                    &mut stack,
                    item.node,
                    &item.prefix,
                    item.parent,
                    &item.owner,
                    item.depth,
                );
            }
        }
    }
    defs
}

/// C++ `int Get() const`: a member function whose declarator writes `const`
/// after its parameters.
fn cpp_const_method(node: Node, src: &[u8]) -> bool {
    if crate::parse::current() != Some(crate::lang::Lang::Cpp) {
        return false;
    }
    let mut d = node.by_field("declarator");
    let mut hops = 0;
    while let Some(x) = d {
        hops += 1;
        if hops > 8 {
            return false;
        }
        if x.kind_str() == "function_declarator" {
            let mut cursor = x.walk();
            let found = x.children(&mut cursor).any(|c| {
                c.kind_str() == "type_qualifier" && c.utf8_text(src).is_ok_and(|t| t == "const")
            });
            return found;
        }
        // (`reference_declarator` holds its declarator with no field name)
        d = x.by_field("declarator").or_else(|| {
            let mut cursor = x.walk();
            let inner =
                x.named_children(&mut cursor).find(|c| c.kind_str().ends_with("declarator"));
            inner
        });
    }
    false
}

#[cfg(test)]
mod tests {
    use super::prefix;

    #[test]
    fn prefix_cuts_back_to_a_char_boundary() {
        // ASCII: an exact byte cut
        assert_eq!(prefix("hello world", 5), "hello");
        assert_eq!(prefix("hi", 200), "hi");
        assert_eq!(prefix("", 10), "");

        // a multibyte char straddling the cut must not panic and must be dropped
        // whole (the Django crash: byte 200 landed inside a 3-byte '”')
        let s = format!("{}{}", "a".repeat(199), '”'); // '”' occupies bytes 199..202
        assert_eq!(s.len(), 202);
        assert!(!s.is_char_boundary(200));
        let p = prefix(&s, 200);
        assert_eq!(p.len(), 199); // cut back to just before the quote
        assert_eq!(p, "a".repeat(199));

        // a cut exactly on a boundary keeps the char
        let s2 = "é".repeat(4); // 8 bytes, boundaries at 0,2,4,6,8
        assert_eq!(prefix(&s2, 4), "éé");
        assert_eq!(prefix(&s2, 5), "éé"); // 5 is mid-char -> back to 4
    }
}
