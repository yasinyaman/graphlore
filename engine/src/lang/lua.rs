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
    fn state_defs<'t>(&self, n: Node<'t>, src: &[u8]) -> Vec<(Node<'t>, Node<'t>, DefKind)> {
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
                // (`local Child = setmetatable({}, { __index = Base })`: a
                // table too)
                let table = value.kind_str() == "table_constructor"
                    || (metatable_of(*value, src).is_some()
                        && value
                            .by_field("arguments")
                            .and_then(|a| kids(a).into_iter().next())
                            .is_some_and(|t| t.kind_str() == "table_constructor"));
                if name.kind_str() == "identifier" && table {
                    out.push((statement, *name, DefKind::Module));
                }
            }
        }
        out
    }

    /// `local Child = setmetatable({}, { __index = Base })` in a chunk and
    /// `setmetatable(Child, Base)`: Child's metatable gives it Base's fields
    /// (§2.4 `__index`), as a base would.
    fn heritage_of(&self, n: Node, src: &[u8]) -> Vec<(RefKind, Vec<String>)> {
        inherited(n, src).map(|(_, b)| vec![(RefKind::Inherits, b)]).unwrap_or_default()
    }

    fn heritage_owner(&self, n: Node, src: &[u8]) -> Option<String> {
        inherited(n, src).map(|(owner, _)| owner)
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
                    // (`c(1)` on a table: its metatable's `__call`, §2.4,
                    // only where what `c` is says so)
                    if path.len() == 1 && !path[0].starts_with("require:") {
                        out.push((
                            RefKind::Call,
                            vec![path[0].clone(), "__call".into()],
                            "operator",
                        ));
                    }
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
            // `a + b`: the `__add` of a's metatable, else of b's (§2.4);
            // `a > b` is `b < a`, `a >= b` `b <= a`
            "binary_expression" => {
                let op = text(n.by_field("operator")?, src);
                let (event, swapped) = match op.as_str() {
                    "+" => ("__add", false),
                    "-" => ("__sub", false),
                    "*" => ("__mul", false),
                    "/" => ("__div", false),
                    "%" => ("__mod", false),
                    "^" => ("__pow", false),
                    "//" => ("__idiv", false),
                    "&" => ("__band", false),
                    "|" => ("__bor", false),
                    "~" => ("__bxor", false),
                    "<<" => ("__shl", false),
                    ">>" => ("__shr", false),
                    ".." => ("__concat", false),
                    "==" | "~=" => ("__eq", false),
                    "<" => ("__lt", false),
                    "<=" => ("__le", false),
                    ">" => ("__lt", true),
                    ">=" => ("__le", true),
                    _ => return Some(Vec::new()),
                };
                let (mut first, mut second) = (n.by_field("left")?, n.by_field("right")?);
                if swapped {
                    std::mem::swap(&mut first, &mut second);
                }
                let mut out = Vec::new();
                for (operand, context) in [(first, "operator"), (second, "operator_reflected")] {
                    if let Some(mut path) = operand_path(operand, src) {
                        path.push(event.into());
                        out.push((RefKind::Call, path, context));
                    }
                }
                Some(out)
            }
            "unary_expression" => {
                let event = match text(n.by_field("operator")?, src).as_str() {
                    "-" => "__unm",
                    "#" => "__len",
                    "~" => "__bnot",
                    _ => return Some(Vec::new()),
                };
                let mut path = operand_path(n.by_field("operand")?, src)?;
                path.push(event.into());
                Some(vec![(RefKind::Call, path, "operator")])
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

/// The table a `setmetatable` gives a base, and that base: a statement
/// `setmetatable(Child, Base)`, or a chunk's `local Child =
/// setmetatable({}, …)` (one in a function makes an object, no table of
/// the module).
fn inherited(n: Node, src: &[u8]) -> Option<(String, Vec<String>)> {
    match n.kind_str() {
        "function_call" => {
            let base = metatable_of(n, src)?;
            let target = kids(n.by_field("arguments")?).into_iter().next()?;
            (target.kind_str() == "identifier").then(|| (text(target, src), base))
        }
        "variable_declaration" | "assignment_statement" => {
            let a = if n.kind_str() == "variable_declaration" {
                kids(n).into_iter().find(|c| c.kind_str() == "assignment_statement")?
            } else {
                n
            };
            let values = list(a, "expression_list");
            let [value] = values.as_slice() else { return None };
            let base = metatable_of(*value, src)?;
            let name = list(a, "variable_list").into_iter().next()?;
            if name.kind_str() != "identifier" || n.parent()?.kind_str() != "chunk" {
                return None;
            }
            Some((text(name, src), base))
        }
        _ => None,
    }
}

/// An operand that names what it is: a name or a field (`x`, `self.v`).
fn operand_path(v: Node, src: &[u8]) -> Option<Vec<String>> {
    match v.kind_str() {
        "identifier" | "dot_index_expression" => callee_path(v, src),
        "parenthesized_expression" => operand_path(*kids(v).first()?, src),
        _ => None,
    }
}

/// What a value is, as `refs::value_type` gives it (`locals_of`, what a
/// function returns): `setmetatable(t, T)` is a `T` (§2.4: its metatable's
/// `__index` gives it T's methods; `setmetatable({}, { __index = B })` a
/// `B`); a call is what its callee gives; a name or a field is itself.
pub(crate) fn value_type(v: Node, src: &[u8]) -> Option<Vec<String>> {
    match v.kind_str() {
        "expression_list" => match list_of(v).as_slice() {
            [one] => value_type(*one, src),
            _ => None,
        },
        "parenthesized_expression" => value_type(*kids(v).first()?, src),
        "identifier" | "dot_index_expression" => callee_path(v, src),
        "function_call" => {
            if let Some(m) = metatable_of(v, src) {
                return Some(m);
            }
            callee_path(v.by_field("name")?, src).filter(|p| p[0] != "require")
        }
        _ => None,
    }
}

/// The type `setmetatable(t, M)` gives `t`: `M`, or the `__index` of a
/// constructor written in its place.
fn metatable_of(call: Node, src: &[u8]) -> Option<Vec<String>> {
    let name = call.by_field("name")?;
    if name.kind_str() != "identifier" || text(name, src) != "setmetatable" {
        return None;
    }
    let args = kids(call.by_field("arguments")?);
    let meta = args.get(1)?;
    match meta.kind_str() {
        "identifier" | "dot_index_expression" => callee_path(*meta, src),
        "table_constructor" => index_of(*meta, src),
        _ => None,
    }
}

/// `{ __index = B }`: B.
fn index_of(table: Node, src: &[u8]) -> Option<Vec<String>> {
    kids(table).into_iter().find_map(|f| {
        let key = f.by_field("name").filter(|k| k.kind_str() == "identifier")?;
        if text(key, src) != "__index" || f.child(0).is_some_and(|c| c.kind_str() == "[") {
            return None;
        }
        let v = f.by_field("value")?;
        matches!(v.kind_str(), "identifier" | "dot_index_expression")
            .then(|| callee_path(v, src))
            .flatten()
    })
}

/// The children of a list node, comments left out.
fn list_of(n: Node) -> Vec<Node> {
    kids(n).into_iter().filter(|x| x.kind_str() != "comment").collect()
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
        // `require("m").f()`: what the `require` gives (its binding,
        // `bindings`)
        "function_call" => Some(vec![format!("require:{}", required(n, src)?)]),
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
                    let path = values.get(i).and_then(|v| value_type(*v, src)).unwrap_or_default();
                    // (`setmetatable(t, T)` writes what t is, as a declared
                    // type does: no guess from a function's result)
                    let written = values.get(i).is_some_and(|v| metatable_of(*v, src).is_some());
                    (text(x, src), path, written, false)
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
