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

    /// No reference is read yet: the generic call rule takes every macro
    /// call for a call, a function's head (`def get(id)`) and `@spec get(…)`
    /// included, and gives each function a call of itself. Elixir's calls are
    /// a phase of their own (the rule sweep), which replaces this.
    fn refs_of(
        &self,
        _node: Node,
        _src: &[u8],
    ) -> Option<Vec<(RefKind, Vec<String>, &'static str)>> {
        Some(Vec::new())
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
                    // `except:` and none every public name
                    let only = option("only").filter(|v| v.kind_str() == "list");
                    match only {
                        Some(list) => {
                            f.form = ImportForm::From;
                            for pairs in
                                kids(list).into_iter().filter(|k| k.kind_str() == "keywords")
                            {
                                for pair in kids(pairs) {
                                    if let Some(k) = pair.by_field("key") {
                                        let name = text(k, src);
                                        let name = name.trim_end().trim_end_matches(':');
                                        if !name.is_empty() {
                                            f.names.push((name.to_string(), None));
                                        }
                                    }
                                }
                            }
                        }
                        None => f.form = ImportForm::Wildcard,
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
