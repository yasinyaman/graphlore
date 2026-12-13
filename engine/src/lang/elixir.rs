//! Elixir: every definition is a macro call (`defmodule M do … end`, `def
//! f(x), do: …`), a `call` whose `target` is the definer's name; the
//! generic rule, which looks for a `name` field, sees none. `spans.py`'s
//! `_ex_definition` is the same rule, in the same order:
//!
//! - `defmodule`, `defprotocol`: a module named by its first argument, an
//!   alias as written (`MyApp.Accounts`; nested, under the module around it);
//!   `defimpl P, for: T` the module `P.T` (`P` alone without `for:`);
//! - `def`, `defp`, `defmacro`, `defmacrop`, `defguard`, `defguardp`,
//!   `defdelegate`: a function named by its head, `f(x)`, `f` (no
//!   parentheses), or the call left of a `when` guard. A head of another
//!   shape (`def unquote(name)(…)`, an operator `def a + b`) names nothing.
//!   Each clause of a function is a definition of its own.

use crate::parse::Fields;
use crate::parse::Kinds;
use tree_sitter::Node;

use super::{LanguageModule, Step};
use crate::facts::{DefKind, ImportFact, ImportForm, RefKind};
use crate::generic::{self, kids, text};

pub struct Elixir;

/// The definers of a module, and the kind of each.
const MODULES: &[(&str, DefKind)] = &[
    ("defmodule", DefKind::Module),
    ("defprotocol", DefKind::Interface),
    ("defimpl", DefKind::Module),
];

/// `_EX_DEF_ATTRIBUTES`: the module attributes of the definition below them.
const DEF_ATTRIBUTES: &[&str] = &["doc", "spec", "impl", "deprecated", "since"];

/// The definers of a function; the ones ending in `p` are private.
const FUNCTIONS: &[&str] =
    &["def", "defp", "defmacro", "defmacrop", "defguard", "defguardp", "defdelegate"];

impl LanguageModule for Elixir {
    fn classify<'t>(&self, node: Node<'t>, src: &[u8]) -> Step<'t> {
        match definition(node, src) {
            Some((name, kind)) => Step::Def {
                name,
                node,
                descend: node,
                region_start: None,
                owner: None,
                kind: Some(kind),
            },
            None => generic::classify(self, node, src),
        }
    }

    /// `_ex_region_start`: the generic region, with the module attributes
    /// that speak of the definition below them (`@doc`, `@spec`, `@impl`,
    /// `@deprecated`, `@since`) read as its own, as a doc comment is.
    fn region_start_in(&self, node: Node, def_line: u32, src: &[u8]) -> u32 {
        let mut start = def_line;
        let mut prev = node.prev_named_sibling();
        while let Some(p) = prev {
            let own = if p.kind_str() == "unary_operator" {
                let operand = p.by_field("operand");
                let target = match operand {
                    Some(o) if o.kind_str() == "call" => o.by_field("target"),
                    o => o,
                };
                p.by_field("operator").is_some_and(|o| text(o, src) == "@")
                    && target.is_some_and(|t| {
                        t.kind_str() == "identifier"
                            && DEF_ATTRIBUTES.contains(&text(t, src).as_str())
                    })
            } else {
                p.kind_str().contains("comment")
            };
            if !own || generic::end_line(p) + 1 < start {
                break;
            }
            start = generic::line(p);
            prev = p.prev_named_sibling();
        }
        start
    }

    /// Elixir's references, in place of the generic call rule (which took
    /// every macro call for a call, a function's own head and `@spec`
    /// included): a call `f(x)` or `Mod.f(x)` (its module as written, an
    /// alias, `__MODULE__`), a capture `&f/1` / `&Mod.f/1` (a reference), and
    /// a struct `%Mod{}` and `@derive Mod` (references of the module), a
    /// sigil `~x"…"` (a call of `sigil_x`), `defdelegate … to:` (a call of
    /// its target), `defimpl Proto` and `@behaviour Mod` (implementations).
    /// A definer, a directive, a function's head, a module attribute and what
    /// a type spec writes are none; a call of a variable (`f.(x)`) or on a
    /// value (`map.key`) names nothing either.
    fn refs_of(&self, node: Node, src: &[u8]) -> Option<Vec<(RefKind, Vec<String>, &'static str)>> {
        let mut found: Vec<_> = references(node, src).into_iter().collect();
        found.extend(derived(node, src).into_iter().map(|p| (RefKind::Read, p, "derive")));
        Some(found)
    }

    /// `alias`, `import`, `require` and `use` of a module named as written
    /// (`MyApp.Accounts`, `MyApp.{Repo, Mailer}`, `__MODULE__.Helpers`): a
    /// name of the block they are written in, from where they are written
    /// on (`scope`), as Elixir's lexical scope has it.
    fn imports_of(&self, n: Node, src: &[u8]) -> Option<Vec<ImportFact>> {
        let word = directive(n, src)?;
        let args: Vec<Node> =
            kids(n).into_iter().find(|c| c.kind_str() == "arguments").map(kids).unwrap_or_default();
        let first = *args.first()?;
        let options = args.iter().find(|a| a.kind_str() == "keywords").copied();
        let option = |key: &str| -> Option<Node> {
            kids(options?).into_iter().find_map(|pair| {
                let k = pair.by_field("key").map(|k| text(k, src))?;
                (k.trim_end().trim_end_matches(':') == key)
                    .then(|| pair.by_field("value"))
                    .flatten()
            })
        };
        let scope = block_of(n).map(|b| (n.start_byte(), b.end_byte()));
        let mut out = Vec::new();
        for module in modules_named(first, n, src) {
            let mut f = crate::refs::import(n, ImportForm::Module, module.clone());
            f.scope = scope;
            match word {
                "alias" => {
                    // (`as:` names it; else its last segment does)
                    let local = option("as")
                        .filter(|v| v.kind_str() == "alias")
                        .map(|v| text(v, src))
                        .unwrap_or_else(|| last_segment(&module).to_string());
                    f.alias = Some(local);
                }
                "require" => {
                    f.alias =
                        option("as").filter(|v| v.kind_str() == "alias").map(|v| text(v, src));
                }
                "import" => {
                    // `only: [f: 1, g: 2]` the names listed; `only: :functions`,
                    // `except:` and none every public name (which of them the
                    // resolver reads from `only` and `except`)
                    let only = option("only");
                    match only.filter(|v| v.kind_str() == "list") {
                        Some(list) => {
                            f.form = ImportForm::From;
                            f.only = arities(list, src);
                            f.names = f.only.iter().map(|(n, _)| (n.clone(), None)).collect();
                            f.names.dedup();
                        }
                        None => {
                            f.form = ImportForm::Wildcard;
                            if let Some(kind) = only.filter(|v| v.kind_str() == "atom") {
                                f.only = vec![(text(kind, src).trim().to_string(), 0)];
                            }
                        }
                    }
                    if let Some(list) = option("except").filter(|v| v.kind_str() == "list") {
                        f.except = arities(list, src);
                    }
                }
                _ => {}
            }
            out.push(f);
        }
        Some(out)
    }

    /// `defp`, `defmacrop`, `defguardp`: callable from their module only.
    fn private_def(&self, node: Node, src: &[u8]) -> bool {
        definer(node, src).is_some_and(|d| d != "def" && d.ends_with('p'))
    }
}

/// The definer a call is written with (`def`, `defmodule`), if it is one.
fn definer(node: Node, src: &[u8]) -> Option<String> {
    if node.kind_str() != "call" {
        return None;
    }
    let target = node.by_field("target").filter(|t| t.kind_str() == "identifier")?;
    let word = text(target, src);
    (FUNCTIONS.contains(&word.as_str()) || MODULES.iter().any(|(m, _)| *m == word)).then_some(word)
}

/// `_ex_definition`: the name and kind of a definer's call.
pub fn definition(node: Node, src: &[u8]) -> Option<(String, DefKind)> {
    let word = definer(node, src)?;
    let args: Vec<Node> =
        kids(node).into_iter().find(|c| c.kind_str() == "arguments").map(kids).unwrap_or_default();
    let first = *args.first()?;
    if let Some((_, kind)) = MODULES.iter().find(|(m, _)| *m == word) {
        if first.kind_str() != "alias" {
            return None;
        }
        let mut name = text(first, src);
        if word == "defimpl" {
            // `defimpl Size, for: Map`: the module `Size.Map`
            if let Some(target) = for_target(&args, src) {
                name = format!("{name}.{target}");
            }
        }
        return Some((name, *kind));
    }
    head_name(first, src).map(|n| (n, DefKind::Function))
}

/// The name of a function head: `f(x)`, `f`, `f(x) when g(x)`.
fn head_name(head: Node, src: &[u8]) -> Option<String> {
    match head.kind_str() {
        "identifier" => Some(text(head, src)),
        "call" => {
            head.by_field("target").filter(|t| t.kind_str() == "identifier").map(|t| text(t, src))
        }
        "binary_operator" => {
            let op = head.by_field("operator").map(|o| text(o, src));
            if op.as_deref() != Some("when") {
                return None;
            }
            head_name(head.by_field("left")?, src)
        }
        _ => None,
    }
}

/// The alias of a `for:` keyword among a call's arguments.
fn for_target(args: &[Node], src: &[u8]) -> Option<String> {
    let keywords = args.iter().find(|a| a.kind_str() == "keywords")?;
    kids(*keywords).into_iter().find_map(|pair| {
        let key = pair.by_field("key").map(|k| text(k, src))?;
        let value = pair.by_field("value").filter(|v| v.kind_str() == "alias")?;
        (key.trim_end().trim_end_matches(':') == "for").then(|| text(value, src))
    })
}

/// The directives that name a module: `alias`, `import`, `require`, `use`.
fn directive(node: Node, src: &[u8]) -> Option<&'static str> {
    if node.kind_str() != "call" {
        return None;
    }
    let target = node.by_field("target").filter(|t| t.kind_str() == "identifier")?;
    let word = text(target, src);
    ["alias", "import", "require", "use"].into_iter().find(|w| *w == word)
}

/// The modules a directive's first argument names: `A.B`, `A.{B, C.D}`,
/// `__MODULE__` and `__MODULE__.B` (the module the directive is written in).
fn modules_named(arg: Node, at: Node, src: &[u8]) -> Vec<String> {
    match arg.kind_str() {
        "alias" => vec![text(arg, src)],
        "identifier" if text(arg, src) == "__MODULE__" => {
            enclosing_module(at, src).into_iter().collect()
        }
        "dot" => {
            let (Some(left), Some(right)) = (arg.by_field("left"), arg.by_field("right")) else {
                return Vec::new();
            };
            let heads = modules_named(left, at, src);
            let Some(head) = heads.first() else { return Vec::new() };
            match right.kind_str() {
                "alias" => vec![format!("{head}.{}", text(right, src))],
                // `alias MyApp.{Repo, Accounts.User}`
                "tuple" => kids(right)
                    .into_iter()
                    .filter(|k| k.kind_str() == "alias")
                    .map(|k| format!("{head}.{}", text(k, src)))
                    .collect(),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

/// The last segment of a module's name: what `alias A.B.C` binds.
fn last_segment(module: &str) -> &str {
    module.rsplit('.').next().unwrap_or(module)
}

/// The full name of the module a node is written in: each `defmodule`
/// around it, outermost first (`defmodule A do defmodule B` is `A.B`).
fn enclosing_module(n: Node, src: &[u8]) -> Option<String> {
    let mut names = Vec::new();
    let mut cur = n.parent();
    while let Some(p) = cur {
        if let Some((name, DefKind::Module | DefKind::Interface)) = definition(p, src) {
            names.push(name);
        }
        cur = p.parent();
    }
    names.reverse();
    (!names.is_empty()).then(|| names.join("."))
}

/// The block a directive is written in: a `do` block, a clause of `fn`,
/// `case` and the like; a directive outside any is the file's.
fn block_of(n: Node) -> Option<Node> {
    let mut cur = n.parent();
    while let Some(p) = cur {
        if matches!(p.kind_str(), "do_block" | "stab_clause") {
            return Some(p);
        }
        cur = p.parent();
    }
    None
}

/// The macros that are no call of a function of the project: the definers,
/// the directives and the special forms that hold blocks.
const NOT_CALLS: &[&str] = &[
    "def",
    "defp",
    "defmacro",
    "defmacrop",
    "defguard",
    "defguardp",
    "defdelegate",
    "defmodule",
    "defprotocol",
    "defimpl",
    "defstruct",
    "defexception",
    "defoverridable",
    "alias",
    "import",
    "require",
    "use",
    "quote",
    "unquote",
    "unquote_splicing",
    "fn",
    "case",
    "cond",
    "if",
    "unless",
    "with",
    "for",
    "receive",
    "try",
    "super",
    "__MODULE__",
    "__CALLER__",
    "__ENV__",
    "__DIR__",
    "__STACKTRACE__",
];

/// Module attributes whose arguments are types or documentation, never code
/// that runs: what they write calls nothing.
const TYPE_ATTRIBUTES: &[&str] = &[
    "spec",
    "type",
    "typep",
    "opaque",
    "callback",
    "macrocallback",
    "doc",
    "moduledoc",
    "typedoc",
    "impl",
    "deprecated",
    "since",
    "behaviour",
    "derive",
    "enforce_keys",
];

/// The reference a node is, if it is one (see `refs_of`).
fn references(n: Node, src: &[u8]) -> Option<(RefKind, Vec<String>, &'static str)> {
    match n.kind_str() {
        "call" => {
            if in_attribute(n, src) || is_head(n, src) || in_capture(n, src) {
                return None;
            }
            let target = n.by_field("target")?;
            match target.kind_str() {
                "identifier" => {
                    let name = text(target, src);
                    if name == "defdelegate" {
                        return delegated(n, src).map(|p| (RefKind::Call, p, "call"));
                    }
                    // `defimpl Proto, for: T`: an implementation of `Proto`
                    if name == "defimpl" {
                        let args = kids(n).into_iter().find(|c| c.kind_str() == "arguments")?;
                        let proto = kids(args).into_iter().next()?;
                        return module_path(proto, n, src)
                            .map(|p| (RefKind::Implements, p, "defimpl"));
                    }
                    (!NOT_CALLS.contains(&name.as_str()))
                        .then(|| (RefKind::Call, vec![name], "call"))
                }
                "dot" => remote(target, n, src).map(|p| (RefKind::Call, p, "call")),
                _ => None,
            }
        }
        // `&f/1`, `&Mod.f/1`: the function of that name and arity, named
        // without being called (`&f(&1, 2)` is a call, met as one)
        "unary_operator" => {
            let op = n.by_field("operator").map(|o| text(o, src));
            // `@behaviour Mod`: the module implements the behaviour `Mod`
            if op.as_deref() == Some("@") {
                let call = n.by_field("operand").filter(|o| o.kind_str() == "call")?;
                let word = call.by_field("target").map(|t| text(t, src))?;
                if word != "behaviour" {
                    return None;
                }
                let args = kids(call).into_iter().find(|c| c.kind_str() == "arguments")?;
                let module = kids(args).into_iter().next()?;
                return module_path(module, n, src).map(|p| (RefKind::Implements, p, "behaviour"));
            }
            if op.as_deref() != Some("&") || in_attribute(n, src) {
                return None;
            }
            let (fun, _) = captured(n, src)?;
            let path = match fun.kind_str() {
                "identifier" => vec![text(fun, src)],
                "call" => remote(fun.by_field("target")?, n, src)?,
                _ => return None,
            };
            Some((RefKind::Read, path, "capture"))
        }
        // `~x"…"`: a call of `sigil_x/2`
        "sigil" => {
            if in_attribute(n, src) {
                return None;
            }
            let name = kids(n).into_iter().find(|c| c.kind_str() == "sigil_name")?;
            Some((RefKind::Call, vec![format!("sigil_{}", text(name, src))], "sigil"))
        }
        // `%Mod{…}`: a struct of the module `Mod` (`%__MODULE__{}` its own)
        "struct" => {
            if in_attribute(n, src) {
                return None;
            }
            let name = kids(n).into_iter().next()?;
            let path = module_path(name, n, src)?;
            Some((RefKind::Read, path, "struct"))
        }
        _ => None,
    }
}

/// The protocols `@derive [Proto, …]` (or `@derive Proto`) names.
fn derived(n: Node, src: &[u8]) -> Vec<Vec<String>> {
    let call = (n.kind_str() == "unary_operator"
        && n.by_field("operator").is_some_and(|o| text(o, src) == "@"))
    .then(|| n.by_field("operand"))
    .flatten()
    .filter(|o| o.kind_str() == "call");
    let Some(call) = call else { return Vec::new() };
    if call.by_field("target").map(|t| text(t, src)).as_deref() != Some("derive") {
        return Vec::new();
    }
    let Some(args) = kids(call).into_iter().find(|c| c.kind_str() == "arguments") else {
        return Vec::new();
    };
    let Some(first) = kids(args).into_iter().next() else { return Vec::new() };
    let named = if first.kind_str() == "list" { kids(first) } else { vec![first] };
    named.into_iter().filter_map(|m| module_path(m, n, src)).collect()
}

/// What a `defdelegate f(x), to: Mod` calls: `Mod`'s function of the
/// name `as:` gives, else of its own name (`Kernel.defdelegate/2`).
fn delegated(n: Node, src: &[u8]) -> Option<Vec<String>> {
    let args: Vec<Node> = kids(n).into_iter().find(|c| c.kind_str() == "arguments").map(kids)?;
    let head = delegate_head(n, src)?;
    let options = args.iter().find(|a| a.kind_str() == "keywords").copied()?;
    let option = |key: &str| {
        kids(options).into_iter().find_map(|pair| {
            let k = pair.by_field("key").map(|k| text(k, src))?;
            (k.trim_end().trim_end_matches(':') == key).then(|| pair.by_field("value")).flatten()
        })
    };
    let mut path = module_path(option("to")?, n, src)?;
    let name = match option("as").filter(|v| v.kind_str() == "atom") {
        Some(a) => text(a, src).trim().trim_start_matches(':').to_string(),
        None => text(head.by_field("target")?, src),
    };
    path.push(name);
    Some(path)
}

/// The head of a `defdelegate` (`f(x)` of `defdelegate f(x), to: M`).
fn delegate_head<'t>(n: Node<'t>, src: &[u8]) -> Option<Node<'t>> {
    let target = n.by_field("target")?;
    if text(target, src) != "defdelegate" {
        return None;
    }
    let args = kids(n).into_iter().find(|c| c.kind_str() == "arguments")?;
    kids(args).into_iter().next().filter(|h| h.kind_str() == "call")
}

/// The `name: arity` pairs of an `only:` / `except:` list.
fn arities(list: Node, src: &[u8]) -> Vec<(String, u8)> {
    let mut out = Vec::new();
    for pairs in kids(list).into_iter().filter(|k| k.kind_str() == "keywords") {
        for pair in kids(pairs) {
            let Some(k) = pair.by_field("key") else { continue };
            let name = text(k, src);
            let name = name.trim_end().trim_end_matches(':').trim_matches('"');
            let arity = pair
                .by_field("value")
                .filter(|v| v.kind_str() == "integer")
                .and_then(|v| text(v, src).replace('_', "").parse().ok());
            if let (false, Some(a)) = (name.is_empty(), arity) {
                out.push((name.to_string(), a));
            }
        }
    }
    out
}

/// The path of a remote call's `Mod.f`: the module's segments, then the
/// function's name. A call on a value (`map.key`, `f.(x)`, `:lists.f`)
/// names no definition.
fn remote(dot: Node, at: Node, src: &[u8]) -> Option<Vec<String>> {
    if dot.kind_str() != "dot" {
        return None;
    }
    let right = dot.by_field("right").filter(|r| r.kind_str() == "identifier")?;
    let mut path = module_path(dot.by_field("left")?, at, src)?;
    path.push(text(right, src));
    Some(path)
}

/// The segments of a module written as an alias (`A.B`), `__MODULE__`
/// (the module around, every `defmodule` joined) or `__MODULE__.B`; a
/// leading `Elixir.` is kept, so that no alias expands it.
fn module_path(n: Node, at: Node, src: &[u8]) -> Option<Vec<String>> {
    let segs: Vec<String> = match n.kind_str() {
        "alias" => text(n, src).split('.').map(|s| s.trim().to_string()).collect(),
        "identifier" if text(n, src) == "__MODULE__" => {
            let mut v = vec!["Elixir".to_string()];
            v.extend(enclosing_module(at, src)?.split('.').map(String::from));
            v
        }
        "dot" => {
            let mut head = module_path(n.by_field("left")?, at, src)?;
            let right = n.by_field("right").filter(|r| r.kind_str() == "alias")?;
            head.extend(text(right, src).split('.').map(|s| s.trim().to_string()));
            head
        }
        _ => return None,
    };
    (!segs.is_empty() && segs.iter().all(|s| !s.is_empty())).then_some(segs)
}

/// The function and arity a capture names: `&f/1`, `&Mod.f/1`.
fn captured<'t>(amp: Node<'t>, src: &[u8]) -> Option<(Node<'t>, u8)> {
    let slash = amp.by_field("operand").filter(|o| o.kind_str() == "binary_operator")?;
    if slash.by_field("operator").map(|o| text(o, src)).as_deref() != Some("/") {
        return None;
    }
    let arity = slash.by_field("right").filter(|r| r.kind_str() == "integer")?;
    let arity: u8 = text(arity, src).replace('_', "").parse().ok()?;
    Some((slash.by_field("left")?, arity))
}

/// Whether a call is the function a capture names (`Mod.f` of `&Mod.f/1`),
/// which the capture reads: no call of its own.
fn in_capture(call: Node, src: &[u8]) -> bool {
    let Some(slash) = call.parent().filter(|p| p.kind_str() == "binary_operator") else {
        return false;
    };
    slash.parent().is_some_and(|amp| {
        amp.kind_str() == "unary_operator" && captured(amp, src).is_some_and(|(f, _)| f == call)
    })
}

/// Whether a call is the head of a definition (`get(id)` of `def get(id)`,
/// also left of a `when`), or a module attribute's own name (`limit` of
/// `@limit 10`).
fn is_head(call: Node, src: &[u8]) -> bool {
    let mut cur = call;
    // (`def f(x) when x > 0`: the head is left of the `when`)
    if let Some(p) = cur.parent().filter(|p| p.kind_str() == "binary_operator") {
        if p.by_field("operator").is_some_and(|o| text(o, src) == "when")
            && p.by_field("left") == Some(cur)
        {
            cur = p;
        }
    }
    let Some(args) = cur.parent() else { return false };
    if args.kind_str() == "unary_operator" {
        return args.by_field("operator").is_some_and(|o| text(o, src) == "@");
    }
    args.kind_str() == "arguments"
        && args.parent().is_some_and(|d| definer(d, src).is_some())
        && kids(args).first() == Some(&cur)
}

/// Whether a node is in what a type or documentation attribute writes
/// (`@spec get(id) :: User.t()`, `@doc "…"`).
fn in_attribute(n: Node, src: &[u8]) -> bool {
    let mut cur = n.parent();
    while let Some(p) = cur {
        match p.kind_str() {
            "unary_operator" if p.by_field("operator").is_some_and(|o| text(o, src) == "@") => {
                let name = match p.by_field("operand") {
                    Some(o) if o.kind_str() == "call" => o.by_field("target").map(|t| text(t, src)),
                    Some(o) if o.kind_str() == "identifier" => Some(text(o, src)),
                    _ => None,
                };
                return name.is_some_and(|w| TYPE_ATTRIBUTES.contains(&w.as_str()));
            }
            "do_block" | "stab_clause" | "source" => return false,
            _ => cur = p.parent(),
        }
    }
    false
}

/// How many arguments a reference passes or names: a call's own (a keyword
/// list at the end is one), one more on the right of `|>`; a capture's
/// written arity.
pub(crate) fn arity(n: Node, src: &[u8]) -> Option<u8> {
    match n.kind_str() {
        "call" => {
            // (a `defdelegate` calls with the arguments of its head)
            let n = delegate_head(n, src).unwrap_or(n);
            let args = kids(n).into_iter().find(|c| c.kind_str() == "arguments");
            let own = args.map_or(0, |a| kids(a).len());
            let piped = n.parent().is_some_and(|p| {
                p.kind_str() == "binary_operator"
                    && p.by_field("right") == Some(n)
                    && p.by_field("operator").is_some_and(|o| text(o, src) == "|>")
            });
            u8::try_from(own + usize::from(piped)).ok()
        }
        "unary_operator" => captured(n, src).map(|(_, a)| a),
        "sigil" => Some(2),
        _ => None,
    }
}

/// A function definition's parameters, from its head: one per argument, the
/// ones with a default (`x \\ 1`) optional; a head with no parentheses has
/// none.
pub(crate) fn params(def: Node, src: &[u8]) -> Vec<crate::facts::ParamFact> {
    let Some(args) = kids(def).into_iter().find(|c| c.kind_str() == "arguments") else {
        return Vec::new();
    };
    let Some(mut head) = kids(args).into_iter().next() else { return Vec::new() };
    if head.kind_str() == "binary_operator"
        && head.by_field("operator").is_some_and(|o| text(o, src) == "when")
    {
        match head.by_field("left") {
            Some(l) => head = l,
            None => return Vec::new(),
        }
    }
    if head.kind_str() != "call" {
        return Vec::new();
    }
    let Some(list) = kids(head).into_iter().find(|c| c.kind_str() == "arguments") else {
        return Vec::new();
    };
    kids(list)
        .into_iter()
        .map(|p| {
            let optional = p.kind_str() == "binary_operator"
                && p.by_field("operator").is_some_and(|o| text(o, src) == "\\\\");
            let name = if optional { p.by_field("left").unwrap_or(p) } else { p };
            crate::facts::ParamFact { name: text(name, src), optional, ..Default::default() }
        })
        .collect()
}
