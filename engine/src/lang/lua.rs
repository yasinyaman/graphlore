//! Lua: the generic rule reads its definitions as `spans.py` does. A
//! `function_declaration` is named by its `name` field as written (`helper`,
//! `M.add`, `M:method`), a `local name = function … end` by the name it is
//! bound to; a function assigned to a field (`M.mul = function … end`) is no
//! definition, as in `spans.py`.
//!
//! Imports are `require` calls whose argument is a string literal
//! (`require("a.b")`, `require "a.b"`, `require [[a.b]]`; Lua 5.4 §6.3): the
//! name a declaration binds to the call is the module's (`local m =
//! require("m")`), or one of its fields (`local add = require("m").add`). A
//! `require` of a computed name names no module and stays a call.

use crate::parse::Fields;
use crate::parse::Kinds;
use tree_sitter::Node;

use super::LanguageModule;
use crate::facts::{DefKind, ImportFact, ImportForm, RefKind};
use crate::generic::{kids, text};
use crate::refs::import;

pub struct Lua;

impl LanguageModule for Lua {
    /// A table a chunk binds a name to (`local M = {}`, `M = {}`): the
    /// module or class the functions written as its fields belong to
    /// (`function M.f()`, `function M:m()`), and what `return M` gives to
    /// the files that `require` it.
    fn state_defs<'t>(&self, n: Node<'t>, _src: &[u8]) -> Vec<(Node<'t>, Node<'t>, DefKind)> {
        if n.kind_str() != "chunk" {
            return Vec::new();
        }
        let mut out = Vec::new();
        for statement in kids(n) {
            let assignment = match statement.kind_str() {
                "variable_declaration" => {
                    match kids(statement)
                        .into_iter()
                        .find(|c| c.kind_str() == "assignment_statement")
                    {
                        Some(a) => a,
                        None => continue,
                    }
                }
                "assignment_statement" => statement,
                _ => continue,
            };
            // (`local a <const>, b = …`: an attribute is no name)
            let names: Vec<Node> = list(assignment, "variable_list")
                .into_iter()
                .filter(|x| x.kind_str() != "attribute")
                .collect();
            let values = list(assignment, "expression_list");
            for (name, value) in names.iter().zip(values.iter()) {
                if name.kind_str() == "identifier" && value.kind_str() == "table_constructor" {
                    out.push((statement, *name, DefKind::Module));
                }
            }
        }
        out
    }

    /// `return M` at the end of a chunk: what `require` gives (Lua 5.4
    /// §6.3), the module's `default`.
    fn exports_of(&self, n: Node, src: &[u8]) -> Vec<(String, String)> {
        if n.kind_str() != "chunk" {
            return Vec::new();
        }
        let Some(ret) = kids(n).into_iter().rfind(|c| c.kind_str() == "return_statement") else {
            return Vec::new();
        };
        match list(ret, "expression_list").as_slice() {
            [one] if one.kind_str() == "identifier" => vec![(text(*one, src), "default".into())],
            _ => Vec::new(),
        }
    }

    /// A call's whole path: `f()`, `M.f()`, `m:f()` (`M:f` is `M.f` with
    /// `self`), `M["f"]()`, `(f)()`. The generic rule reads only the head
    /// of a Lua callee (`M`), as a read.
    ///
    /// What a call is handed is a value: a function named there is handed
    /// over (`each(cb)`, `pcall(risky)`). So is what a table constructor
    /// holds, a bracket's key and what `return` gives (`{ run = work }`,
    /// `{ [keyfn] = 1, valfn }`, `t[helper]`, `return M.helper`); a field's
    /// name in a constructor, `{ helper = 1 }`, is a key and reads nothing.
    fn refs_of(&self, n: Node, src: &[u8]) -> Option<Vec<(RefKind, Vec<String>, &'static str)>> {
        match n.kind_str() {
            "function_call" => {
                let mut out = Vec::new();
                if let Some(path) = n.by_field("name").and_then(|c| callee_path(c, src)) {
                    out.push((RefKind::Call, path, "call"));
                }
                if let Some(args) = n.by_field("arguments") {
                    for a in kids(args) {
                        if let Some((kind, path)) = value(a, src) {
                            let kind = if kind == RefKind::Read { RefKind::Indirect } else { kind };
                            out.push((kind, path, "argument"));
                        }
                    }
                }
                Some(out)
            }
            "field" => {
                let mut out = Vec::new();
                // (`[k] = v`: the key is an expression; `name = v` names one)
                let bracket = n.child(0).is_some_and(|c| c.kind_str() == "[");
                let key = n.by_field("name").filter(|_| bracket);
                for x in key.into_iter().chain(n.by_field("value")) {
                    if let Some((kind, path)) = value(x, src) {
                        out.push((kind, path, "value"));
                    }
                }
                Some(out)
            }
            "bracket_index_expression" => {
                let key = n.by_field("field").and_then(|k| value(k, src));
                key.map(|(kind, path)| vec![(kind, path, "value")])
            }
            "return_statement" => Some(
                list(n, "expression_list")
                    .into_iter()
                    .filter_map(|v| value(v, src))
                    .map(|(kind, path)| (kind, path, "value"))
                    .collect(),
            ),
            _ => None,
        }
    }

    fn imports_of(&self, n: Node, src: &[u8]) -> Option<Vec<ImportFact>> {
        match n.kind_str() {
            "function_call" => required(n, src).map(|m| vec![import(n, ImportForm::Module, m)]),
            // `local a, b = require("a"), require("b").f`: every value a
            // `require` of a literal, or nothing is read here and each call
            // is met on its own (the other values' uses are read as usual)
            "assignment_statement" => {
                let names = list(n, "variable_list");
                let values = list(n, "expression_list");
                if values.is_empty() {
                    return None;
                }
                let mut out = Vec::new();
                for (i, v) in values.iter().enumerate() {
                    let (call, member) = match v.kind_str() {
                        "dot_index_expression" => {
                            (v.by_field("table")?, Some(text(v.by_field("field")?, src)))
                        }
                        _ => (*v, None),
                    };
                    let module = required(call, src)?;
                    let mut f = import(call, ImportForm::Module, module);
                    let local = names
                        .get(i)
                        .filter(|x| x.kind_str() == "identifier")
                        .map(|x| text(*x, src));
                    match (local, member) {
                        (Some(l), Some(m)) => {
                            f.form = ImportForm::From;
                            f.names.push((m, Some(l)));
                        }
                        (Some(l), None) => f.alias = Some(l),
                        _ => {}
                    }
                    out.push(f);
                }
                Some(out)
            }
            _ => None,
        }
    }
}

/// The entries of an assignment's `variable_list` or `expression_list`, in
/// order, comments left out.
fn list<'a>(n: Node<'a>, kind: &str) -> Vec<Node<'a>> {
    kids(n)
        .into_iter()
        .find(|c| c.kind_str() == kind)
        .map(|l| kids(l).into_iter().filter(|x| x.kind_str() != "comment").collect())
        .unwrap_or_default()
}

/// The module a `require` call names, when its argument is a string literal.
fn required(n: Node, src: &[u8]) -> Option<String> {
    if n.kind_str() != "function_call"
        || n.by_field("name")
            .is_none_or(|f| f.kind_str() != "identifier" || text(f, src) != "require")
    {
        return None;
    }
    let args = n.by_field("arguments")?;
    // (`require "m"`: the string is the arguments node itself in some
    // grammar versions)
    let lit = if args.kind_str() == "string" {
        args
    } else {
        let ks = kids(args);
        match ks.as_slice() {
            [one] if one.kind_str() == "string" => *one,
            _ => return None,
        }
    };
    let module = text(lit.by_field("content")?, src);
    (!module.is_empty()).then_some(module)
}

/// A name or a field read as a value: `cb` (a read), `M.helper` (a field
/// read).
fn value(v: Node, src: &[u8]) -> Option<(RefKind, Vec<String>)> {
    match v.kind_str() {
        "identifier" => Some((RefKind::Read, vec![text(v, src)])),
        "dot_index_expression" => Some((RefKind::Attr, callee_path(v, src)?)),
        _ => None,
    }
}

/// The path a callee names, `None` for one no path names (a call's result,
/// a computed key).
fn callee_path(n: Node, src: &[u8]) -> Option<Vec<String>> {
    match n.kind_str() {
        "identifier" => Some(vec![text(n, src)]),
        "dot_index_expression" => {
            let mut p = callee_path(n.by_field("table")?, src)?;
            p.push(text(n.by_field("field")?, src));
            Some(p)
        }
        "method_index_expression" => {
            let mut p = callee_path(n.by_field("table")?, src)?;
            p.push(text(n.by_field("method")?, src));
            Some(p)
        }
        // `M["f"]`: the field of a string key
        "bracket_index_expression" => {
            let key = n.by_field("field")?;
            if key.kind_str() != "string" {
                return None;
            }
            let mut p = callee_path(n.by_field("table")?, src)?;
            p.push(text(key.by_field("content")?, src));
            Some(p)
        }
        "parenthesized_expression" => callee_path(*kids(n).first()?, src),
        _ => None,
    }
}

/// The bytes a local definition is a name in (Lua 5.4 §3.5): `local
/// function f` from the statement on (its body sees it: "local f; f =
/// function … end"), `local f = function … end` past the statement (its own
/// body sees the outer `f`); to the end of the innermost block, where a
/// `repeat … until` block reaches over its condition. `None` for a global
/// definition (`function f()`, `function M.f()`), which no block bounds.
pub(crate) fn local_scope(n: Node, src: &[u8]) -> Option<(usize, usize)> {
    let local_function =
        n.kind_str() == "function_declaration" && src[n.start_byte()..].starts_with(b"local");
    let from = if local_function {
        n.start_byte()
    } else {
        // (the definition is the value, its assignment or the declaration)
        let mut up = Some(n);
        let mut declaration = None;
        for _ in 0..4 {
            let Some(x) = up else { break };
            if x.kind_str() == "variable_declaration" {
                declaration = Some(x);
                break;
            }
            up = x.parent();
        }
        declaration?.end_byte()
    };
    let mut up = n.parent();
    while let Some(x) = up {
        match x.kind_str() {
            "chunk" => return Some((from, x.end_byte())),
            "block" => {
                let end = match x.parent() {
                    Some(p) if p.kind_str() == "repeat_statement" => p.end_byte(),
                    _ => x.end_byte(),
                };
                return Some((from, end));
            }
            _ => up = x.parent(),
        }
    }
    Some((from, usize::MAX))
}

/// The locals a statement declares (Lua 5.4 §3.3.5, §3.5), as `locals_of`
/// gives them: `(name, path, declared, field)`. `local a, b = x, M.f` names
/// what each value is when it is a name or a field (a call's result is
/// unknown: the local still hides the outer name); a generic or numeric
/// `for`'s variables are locals of the loop, read where the loop is. A
/// `local f = function … end` is a definition, no local.
pub(crate) fn locals_of(n: Node, src: &[u8]) -> Vec<(String, Vec<String>, bool, bool)> {
    match n.kind_str() {
        "variable_declaration" => {
            let Some(a) = kids(n).into_iter().find(|c| c.kind_str() == "assignment_statement")
            else {
                // (`local x`, `local x <close>`: declared with no value)
                return list(n, "variable_list")
                    .into_iter()
                    .filter(|c| c.kind_str() == "identifier")
                    .map(|c| (text(c, src), Vec::new(), false, false))
                    .collect();
            };
            let values = list(a, "expression_list");
            list(a, "variable_list")
                .into_iter()
                .filter(|x| x.kind_str() == "identifier")
                .enumerate()
                .filter(|(i, _)| {
                    values.get(*i).is_none_or(|v| v.kind_str() != "function_definition")
                })
                .map(|(i, x)| {
                    let path = values
                        .get(i)
                        .filter(|v| matches!(v.kind_str(), "identifier" | "dot_index_expression"))
                        .and_then(|v| callee_path(*v, src))
                        .unwrap_or_default();
                    (text(x, src), path, false, false)
                })
                .collect()
        }
        "for_statement" => {
            let Some(clause) = n.by_field("clause") else { return Vec::new() };
            let names = match clause.kind_str() {
                "for_generic_clause" => list(clause, "variable_list"),
                _ => clause.by_field("name").into_iter().collect(),
            };
            names
                .into_iter()
                .filter(|x| x.kind_str() == "identifier")
                .map(|x| (text(x, src), Vec::new(), false, false))
                .collect()
        }
        _ => Vec::new(),
    }
}
