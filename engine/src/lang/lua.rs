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
use crate::facts::{ImportFact, ImportForm};
use crate::generic::{kids, text};
use crate::refs::import;

pub struct Lua;

impl LanguageModule for Lua {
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
