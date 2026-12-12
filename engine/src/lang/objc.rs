//! Objective-C: the definitions its grammar gives no `name` field.
//! `spans.py`'s `_objc_definition` is the same rule, in the same order:
//!
//! - `@interface C` and `@implementation C`: the class `C` (its declaration
//!   and its definition, as a C prototype and its function are); a category
//!   (`@interface C (Totals)`) or an extension (`@interface C ()`) adds to
//!   `C` and is named by it (kind `Extension`, no node of its own);
//! - `@protocol P { … }`: the interface `P`;
//! - a method, declared or defined, by its selector: each keyword with a
//!   colon per parameter (`priceOf:withTax:`, `foo::`), or its one word
//!   (`total`); `+` makes it a class method. In an `@implementation` the
//!   method is wrapped in an `implementation_definition`, which is its node
//!   (the comments above it are that wrapper's siblings).
//!
//! A forward declaration (`@class A, B;`, `@protocol P;`), a `@property` and
//! the instance variables define no span. Everything else (C functions,
//! structs, typedefs) is the generic rule's.

use crate::parse::Kinds;
use tree_sitter::Node;

use super::{LanguageModule, Step};
use crate::facts::{DefKind, ImportFact, ImportForm};
use crate::generic::{self, kids, text};

pub struct ObjC;

/// What a node of an Objective-C construct is: a definition (its name, its
/// kind, the node its walk continues into), nothing to walk into, or `None`
/// for the generic rule.
fn definition<'t>(node: Node<'t>, src: &[u8]) -> Option<Option<(String, DefKind, Node<'t>)>> {
    match node.kind_str() {
        "class_interface" | "class_implementation" => {
            let name = kids(node).into_iter().find(|c| c.kind_str() == "identifier");
            // (`(Totals)` or `()` after the name: a category, an extension)
            let adds = generic::all_kids(node).iter().any(|c| c.kind_str() == "(");
            let kind = if adds { DefKind::Extension } else { DefKind::Class };
            Some(name.map(|n| (text(n, src), kind, node)))
        }
        "protocol_declaration" => {
            let name = kids(node).into_iter().find(|c| c.kind_str() == "identifier");
            Some(name.map(|n| (text(n, src), DefKind::Interface, node)))
        }
        "method_declaration" | "method_definition" => {
            Some(selector(node, src).map(|s| (s, DefKind::Method, node)))
        }
        "implementation_definition" => {
            // (`@synthesize a = _a;`, or a method with no selector: walked
            // into, nothing defined)
            let method = kids(node).into_iter().find(|c| c.kind_str() == "method_definition");
            method.and_then(|m| selector(m, src)).map(|s| {
                let m = method.unwrap_or(node);
                Some((s, DefKind::Method, m))
            })
        }
        "class_declaration"
        | "protocol_forward_declaration"
        | "property_declaration"
        | "instance_variables" => Some(None),
        _ => None,
    }
}

/// A method's selector (`_objc_selector`): each keyword with a colon per
/// parameter, or its one word. A word after the first that takes no
/// parameter is a macro (`init NS_DESIGNATED_INITIALIZER`).
fn selector(node: Node, src: &[u8]) -> Option<String> {
    let named = kids(node);
    let mut out = String::new();
    for (i, c) in named.iter().enumerate() {
        match c.kind_str() {
            "identifier" => {
                let takes = named.get(i + 1).is_some_and(|n| n.kind_str() == "method_parameter");
                if out.is_empty() || takes {
                    out.push_str(&text(*c, src));
                }
            }
            "method_parameter" => {
                if out.is_empty() {
                    return None;
                }
                out.push(':');
            }
            _ => {}
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The method a node is (itself, or the one an `implementation_definition`
/// wraps).
fn method(node: Node) -> Option<Node> {
    match node.kind_str() {
        "method_declaration" | "method_definition" => Some(node),
        "implementation_definition" => {
            kids(node).into_iter().find(|c| c.kind_str() == "method_definition")
        }
        _ => None,
    }
}

impl LanguageModule for ObjC {
    fn classify<'t>(&self, node: Node<'t>, src: &[u8]) -> Step<'t> {
        match definition(node, src) {
            Some(Some((name, kind, descend))) => {
                Step::Def { name, node, descend, region_start: None, owner: None, kind: Some(kind) }
            }
            Some(None) => Step::Skip,
            None if node.kind_str() == "implementation_definition" => Step::Descend,
            None => generic::classify(self, node, src),
        }
    }

    /// `+ (id)make`: a class method.
    fn static_def(&self, node: Node, _src: &[u8]) -> bool {
        method(node)
            .and_then(|m| generic::all_kids(m).first().copied())
            .is_some_and(|c| c.kind_str() == "+")
    }

    /// `#import "Cart.h"` / `#include <stdio.h>` as C reads them (a
    /// `<…>` path is `system`), and `@import UIKit.UIView;`, a module named by
    /// its dotted path (`system`: found as a framework, never as a file).
    fn imports_of(&self, n: Node, src: &[u8]) -> Option<Vec<ImportFact>> {
        match n.kind_str() {
            "preproc_include" => super::c_family::CFamily.imports_of(n, src),
            "module_import" => {
                let path: Vec<String> = kids(n)
                    .into_iter()
                    .filter(|c| c.kind_str() == "identifier")
                    .map(|c| text(c, src))
                    .collect();
                if path.is_empty() {
                    return None;
                }
                let mut f = crate::refs::import(n, ImportForm::Module, path.join("."));
                f.system = true;
                Some(vec![f])
            }
            _ => None,
        }
    }

    /// No reference is read yet: the messages (`[cart addItem:x]`) are a
    /// phase of their own.
    fn refs_of(
        &self,
        _node: Node,
        _src: &[u8],
    ) -> Option<Vec<(crate::facts::RefKind, Vec<String>, &'static str)>> {
        Some(Vec::new())
    }
}

/// Whether an Objective-C import names a module (`@import UIKit.UIView`)
/// rather than a header (`Foundation/Foundation.h`, `stdio.h`).
pub(crate) fn is_module_name(module: &str) -> bool {
    const HEADERS: &[&str] = &[".h", ".hh", ".hpp", ".hxx", ".inc", ".pch", ".def"];
    !module.contains('/') && !HEADERS.iter().any(|e| module.to_ascii_lowercase().ends_with(e))
}
