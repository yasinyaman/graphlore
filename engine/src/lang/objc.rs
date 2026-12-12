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

use crate::parse::{Fields, Kinds};
use tree_sitter::Node;

use super::{LanguageModule, Step};
use crate::facts::{DefKind, ImportFact, ImportForm, RefKind};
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

    /// `@interface Cart : Item <Payable>`: `Item` its superclass, `Payable`
    /// a protocol it adopts (a category's `<Payable>` is adopted by the
    /// class it adds to); `@protocol Payable <Priced>`: a protocol it
    /// inherits.
    fn heritage_of(&self, n: Node, src: &[u8]) -> Vec<(RefKind, Vec<String>)> {
        let mut out = Vec::new();
        match n.kind_str() {
            "class_interface" | "class_implementation" => {
                if let Some(s) = n.by_field("superclass") {
                    out.push((RefKind::Inherits, vec![text(s, src)]));
                }
                for list in
                    kids(n).into_iter().filter(|c| c.kind_str() == "parameterized_arguments")
                {
                    // (`type_name` > `type_identifier`)
                    for t in kids(list).into_iter().flat_map(kids) {
                        if t.kind_str() == "type_identifier" {
                            out.push((RefKind::Implements, vec![text(t, src)]));
                        }
                    }
                }
            }
            "protocol_declaration" => {
                for list in
                    kids(n).into_iter().filter(|c| c.kind_str() == "protocol_reference_list")
                {
                    for t in kids(list).into_iter().filter(|c| c.kind_str() == "identifier") {
                        out.push((RefKind::Inherits, vec![text(t, src)]));
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// `@compatibility_alias Old Cart;`: `Old`, another name of `Cart` (the
    /// grammar's `class` field is the alias, its `alias` the class).
    fn extra_def<'t>(&self, n: Node<'t>, _src: &[u8]) -> Option<(Node<'t>, DefKind)> {
        (n.kind_str() == "compatibility_alias_declaration")
            .then(|| n.by_field("class").map(|x| (x, DefKind::TypeAlias)))
            .flatten()
    }

    /// The instance variables of a class (`@interface Cart { Engine *engine; }`,
    /// and of its `@implementation`), and C's variables of the file.
    fn state_defs<'t>(&self, n: Node<'t>, src: &[u8]) -> Vec<(Node<'t>, Node<'t>, DefKind)> {
        if n.kind_str() == "struct_declaration"
            && n.parent().is_some_and(|p| p.kind_str() == "instance_variable")
        {
            return kids(n)
                .into_iter()
                .filter(|c| c.kind_str() == "struct_declarator")
                .filter_map(declared_name)
                .map(|name| (n, name, DefKind::Property))
                .collect();
        }
        super::c_family::CFamily.state_defs(n, src)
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

    /// A message (`[cart addItem:x]`, `[Cart shared]`, `[super init]`) is
    /// a call of its selector on what receives it; every other node is C's.
    fn refs_of(
        &self,
        node: Node,
        src: &[u8],
    ) -> Option<Vec<(crate::facts::RefKind, Vec<String>, &'static str)>> {
        let call = |class: &str, sel: &str| {
            Some(vec![(RefKind::Call, vec![class.to_string(), sel.to_string()], "call")])
        };
        match node.kind_str() {
            "message_expression" => Some(
                message_path(node, src).map(|p| (RefKind::Call, p, "call")).into_iter().collect(),
            ),
            // (clang builds each literal with a message to the class the
            // Foundation names: `@[…]`, `@{…}`, `@42L`)
            "array_literal" => call("NSArray", "arrayWithObjects:count:"),
            "dictionary_literal" => call("NSDictionary", "dictionaryWithObjects:forKeys:count:"),
            "at_expression" => {
                let mut inner = kids(node).into_iter().find(|c| c.kind_str() != "comment")?;
                if inner.kind_str() == "parenthesized_expression" {
                    inner = kids(inner).into_iter().find(|c| c.kind_str() != "comment")?;
                }
                number_factory(inner, src).map_or(Some(Vec::new()), |sel| call("NSNumber", sel))
            }
            _ => None,
        }
    }
}

/// An accessor a `@property` declares: its selector, whether it is the
/// setter, whether it is a class method (`@property (class)`).
pub(crate) struct Accessor {
    pub name: String,
    pub setter: bool,
    pub class: bool,
}

/// The names a `@property` declares (`@property int a, b;`: `a` and `b`).
pub(crate) fn property_names<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    kids(n)
        .into_iter()
        .filter(|c| c.kind_str() == "struct_declaration")
        .flat_map(kids)
        .filter(|c| c.kind_str() == "struct_declarator")
        .filter_map(declared_name)
        .collect()
}

/// The identifier a declarator declares, through `*` and `[]`.
fn declared_name(d: Node) -> Option<Node> {
    let mut cur = d;
    for _ in 0..8 {
        if cur.kind_str() == "identifier" {
            return Some(cur);
        }
        cur = cur.by_field("declarator").or_else(|| {
            kids(cur).into_iter().find(|c| c.kind_str() != "type_qualifier" && c.is_named())
        })?;
    }
    None
}

/// The accessors of each name a `@property` declares: the getter, named
/// as the property or by `getter=`, and unless it is `readonly` the setter,
/// `set` and the name capitalized with a colon (`setLevel:`) or `setter=`'s.
pub(crate) fn accessors<'t>(n: Node<'t>, src: &[u8]) -> Vec<(Node<'t>, Accessor)> {
    let mut readonly = false;
    let mut class = false;
    let (mut getter, mut setter) = (None, None);
    for attr in kids(n)
        .into_iter()
        .filter(|c| c.kind_str() == "property_attributes_declaration")
        .flat_map(kids)
    {
        let words: Vec<String> = kids(attr).into_iter().map(|w| text(w, src)).collect();
        match words.as_slice() {
            [w] if w == "readonly" => readonly = true,
            [w] if w == "class" => class = true,
            [k, v] if k == "getter" => getter = Some(v.clone()),
            [k, v] if k == "setter" => setter = Some(format!("{}:", v.trim_end_matches(':'))),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for name in property_names(n) {
        let prop = text(name, src);
        let get = getter.clone().unwrap_or_else(|| prop.clone());
        out.push((name, Accessor { name: get, setter: false, class }));
        if !readonly {
            out.push((
                name,
                Accessor {
                    name: setter.clone().unwrap_or_else(|| setter_of(&prop)),
                    setter: true,
                    class,
                },
            ));
        }
    }
    out
}

/// The setter's selector of a property (`level`: `setLevel:`).
pub(crate) fn setter_of(prop: &str) -> String {
    let mut c = prop.chars();
    match c.next() {
        Some(first) => format!("set{}{}:", first.to_uppercase(), c.as_str()),
        None => String::new(),
    }
}

/// The class a `@property`'s or an instance variable's declaration writes
/// (`Engine *engine`: `Engine`); none for `id` and the C types.
pub(crate) fn declared_type(n: Node, src: &[u8]) -> Option<Vec<String>> {
    let decl = if n.kind_str() == "struct_declaration" {
        n
    } else {
        kids(n).into_iter().find(|c| c.kind_str() == "struct_declaration")?
    };
    kids(decl).into_iter().find(|c| c.kind_str() == "type_identifier").map(|t| vec![text(t, src)])
}

/// Dot syntax (`cart.level`, `self.level = 2`, `Cart.shared`): a message to
/// the property's getter, and where it is assigned its setter's (`=` the
/// setter alone, `+=` and `++` both). `None` for `->`, C's.
pub(crate) fn dot_refs(
    n: Node,
    parent: Option<Node>,
    src: &[u8],
) -> Option<Vec<(RefKind, Vec<String>, &'static str)>> {
    if n.by_field("operator").is_none_or(|o| o.kind_str() != ".") {
        return None;
    }
    let field = text(n.by_field("field")?, src);
    let recv = n.by_field("argument").and_then(|a| crate::refs::path_of(a, src));
    let Some(recv) = recv.filter(|p| p.first().is_some_and(|h| h != crate::refs::UNKNOWN)) else {
        return Some(Vec::new());
    };
    let (get, set) = match parent {
        Some(p)
            if p.kind_str() == "assignment_expression"
                && p.by_field("left").is_some_and(|l| l.id() == n.id()) =>
        {
            let plain = p.by_field("operator").is_some_and(|o| o.kind_str() == "=");
            (!plain, true)
        }
        Some(p) if p.kind_str() == "update_expression" => (true, true),
        _ => (true, false),
    };
    let mut out = Vec::new();
    if get {
        out.push((RefKind::Call, [recv.clone(), vec![field.clone()]].concat(), "call"));
    }
    if set {
        // (the property's own setter, `setter=` or `setLevel:`, found from
        // the property; and the method a dot names with no property)
        out.push((RefKind::Call, [recv.clone(), vec![field.clone()]].concat(), "setter"));
        out.push((RefKind::Call, [recv, vec![setter_of(&field)]].concat(), "call"));
    }
    Some(out)
}

/// Objective-C subscripting, `obj[i]` and `obj[key]`: a message to the
/// receiver, `objectAtIndexedSubscript:` / `objectForKeyedSubscript:` read,
/// `setObject:atIndexedSubscript:` / `setObject:forKeyedSubscript:` written
/// (the left side of `=`; both for `+=` and `++`), clang's
/// BuildObjCSubscriptExpression. Nothing on a receiver with no path.
pub(crate) fn subscript_refs(
    n: Node,
    parent: Option<Node>,
    src: &[u8],
    keyed: bool,
) -> Vec<(RefKind, Vec<String>, &'static str)> {
    let recv = n.by_field("argument").and_then(|a| crate::refs::path_of(a, src));
    let Some(recv) = recv.filter(|p| p.first().is_some_and(|h| h != crate::refs::UNKNOWN)) else {
        return Vec::new();
    };
    let (get, set) = match parent {
        Some(p)
            if p.kind_str() == "assignment_expression"
                && p.by_field("left").is_some_and(|l| l.id() == n.id()) =>
        {
            (p.by_field("operator").is_some_and(|o| o.kind_str() != "="), true)
        }
        Some(p) if p.kind_str() == "update_expression" => (true, true),
        _ => (true, false),
    };
    let (read, write) = if keyed {
        ("objectForKeyedSubscript:", "setObject:forKeyedSubscript:")
    } else {
        ("objectAtIndexedSubscript:", "setObject:atIndexedSubscript:")
    };
    let mut out = Vec::new();
    if get {
        out.push((RefKind::Call, [recv.clone(), vec![read.to_string()]].concat(), "call"));
    }
    if set {
        out.push((RefKind::Call, [recv, vec![write.to_string()]].concat(), "call"));
    }
    out
}

/// The `NSNumber` factory a boxed literal calls, by its type (clang's
/// `BuildObjCNumericLiteral`): `@42` `numberWithInt:`, `@42U`, `@42L`,
/// `@42UL`, `@42LL`, `@42ULL`; `@3.5F` `numberWithFloat:`, `@3.5`
/// `numberWithDouble:`; `@'Z'` `numberWithChar:`; `@YES`, `@true`
/// `numberWithBool:`. None for any other expression, whose type it takes.
fn number_factory(n: Node, src: &[u8]) -> Option<&'static str> {
    match n.kind_str() {
        "char_literal" => Some("numberWithChar:"),
        "true" | "false" => Some("numberWithBool:"),
        "identifier" if matches!(text(n, src).as_str(), "YES" | "NO") => Some("numberWithBool:"),
        "number_literal" => {
            let t = text(n, src).to_ascii_lowercase();
            let hex = t.starts_with("0x");
            let float = !hex && (t.contains('.') || t.contains('e'));
            if float {
                return Some(if t.ends_with('f') {
                    "numberWithFloat:"
                } else {
                    "numberWithDouble:"
                });
            }
            let suffix: String = t.chars().rev().take_while(|c| matches!(c, 'u' | 'l')).collect();
            Some(match (suffix.contains('u'), suffix.matches('l').count()) {
                (false, 0) => "numberWithInt:",
                (true, 0) => "numberWithUnsignedInt:",
                (false, 1) => "numberWithLong:",
                (true, 1) => "numberWithUnsignedLong:",
                (false, _) => "numberWithLongLong:",
                (true, _) => "numberWithUnsignedLongLong:",
            })
        }
        _ => None,
    }
}

/// The selector a message sends: each keyword with its colon when it takes
/// arguments (`add:to:`), or its one word (`count`).
pub(crate) fn message_selector(n: Node, src: &[u8]) -> Option<String> {
    let mut words = Vec::new();
    let mut args = false;
    for (i, c) in generic::all_kids(n).into_iter().enumerate() {
        match n.field_name_for_child(i as u32) {
            Some("method") => words.push(text(c, src)),
            Some(_) => {}
            None => args |= c.is_named() && c.kind_str() != "comment",
        }
    }
    if words.is_empty() {
        return None;
    }
    Some(if args { words.iter().map(|w| format!("{w}:")).collect() } else { words.join("") })
}

/// A message as a path: what receives it, then its selector
/// (`[[Item alloc] init]`: `Item`, `alloc`, `()`, `init`).
pub(crate) fn message_path(n: Node, src: &[u8]) -> Option<Vec<String>> {
    let mut p = crate::refs::path_of(n.by_field("receiver")?, src)?;
    p.push(message_selector(n, src)?);
    Some(p)
}

/// Whether an Objective-C import names a module (`@import UIKit.UIView`)
/// rather than a header (`Foundation/Foundation.h`, `stdio.h`).
pub(crate) fn is_module_name(module: &str) -> bool {
    const HEADERS: &[&str] = &[".h", ".hh", ".hpp", ".hxx", ".inc", ".pch", ".def"];
    !module.contains('/') && !HEADERS.iter().any(|e| module.to_ascii_lowercase().ends_with(e))
}
