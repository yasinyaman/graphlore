//! C#. The generic rule covers types, members and enum members; block
//! namespaces only prefix names, and a file-scoped `namespace X;` is the
//! file's package. `using N;` brings a namespace's types into scope,
//! `using A = N.T;` names one, `using static N.T;` brings a type's members. A
//! base list does not say which base is the class: the target decides.

use crate::parse::Fields;
use crate::parse::Kinds;
use tree_sitter::Node;

use super::LanguageModule;
use crate::facts::{DefKind, ImportFact, ImportForm, RefKind};
use crate::generic::{all_kids, kids, text};
use crate::refs::{import, path_of};

pub struct CSharp;

/// Whether a node is a C# 14 extension block, as the grammar reads it: a
/// constructor named `extension` in a class of another name.
pub(crate) fn extension_block(n: Node, src: &[u8]) -> bool {
    n.kind_str() == "constructor_declaration"
        && n.by_field("name").is_some_and(|x| text(x, src) == "extension")
}

impl LanguageModule for CSharp {
    /// C# `private` and `private protected` declarations. The containing
    /// type's whole body, nested types included, is their accessibility domain.
    fn private_def(&self, node: Node, src: &[u8]) -> bool {
        kids(node).into_iter().any(|c| c.kind_str() == "modifier" && text(c, src) == "private")
    }

    fn override_def(&self, node: Node, src: &[u8]) -> bool {
        kids(node).into_iter().any(|c| c.kind_str() == "modifier" && text(c, src) == "override")
    }

    fn new_def(&self, node: Node, src: &[u8]) -> bool {
        kids(node).into_iter().any(|c| c.kind_str() == "modifier" && text(c, src) == "new")
    }

    fn static_def(&self, node: Node, src: &[u8]) -> bool {
        kids(node).into_iter().any(|c| c.kind_str() == "modifier" && text(c, src) == "static")
    }

    /// C# 14 `extension(RestRequest request) { … }`: its members are the
    /// class's (`BodyExtensions.HasFiles`), written for the block's parameter.
    fn scope_only(&self, node: Node, src: &[u8]) -> bool {
        extension_block(node, src)
    }

    /// `static bool IsEmpty(this string? value)`: the type of the `this`
    /// parameter, bare (`string`, `IEnumerable`).
    fn receiver_of(&self, node: Node, src: &[u8]) -> Option<String> {
        // C# 14 `extension(IClient client) { public Uri BuildUri(…) { … } }`:
        // the grammar reads the block as a constructor named `extension` and
        // its members as local functions; each is written for the block's
        // parameter (a `static` one is the type's, not an instance's)
        let block = (node.kind_str() == "local_function_statement")
            .then(|| node.parent().and_then(|b| b.parent()))
            .flatten()
            .filter(|c| extension_block(*c, src));
        let (params, this) = match block {
            Some(c) => {
                // (an operator of the block is static and still the
                // type's: `a + b` looks it up for the operand's type)
                let operator = node.by_field("name").is_some_and(|n| text(n, src) == "operator");
                if !operator
                    && kids(node)
                        .iter()
                        .any(|m| m.kind_str() == "modifier" && text(*m, src) == "static")
                {
                    return None;
                }
                (c.by_field("parameters")?, true)
            }
            None if node.kind_str() == "method_declaration" => {
                (node.by_field("parameters")?, false)
            }
            None => return None,
        };
        let first = kids(params).into_iter().find(|p| p.kind_str() == "parameter")?;
        let this = this || all_kids(first).iter().any(|c| text(*c, src) == "this");
        // (`extension(Vec) { … }` names no receiver: the grammar reads the
        // type as the parameter's name)
        let ty = first
            .by_field("type")
            .or_else(|| first.by_field("name").filter(|_| block.is_some()))
            .filter(|_| this)?;
        let t = text(ty, src);
        let bare = t.split('<').next().unwrap_or("").trim_end_matches(['?', ']', '[']);
        let last = bare.rsplit('.').next().unwrap_or("").trim();
        (!last.is_empty()).then(|| last.to_string())
    }

    /// `static` fields (shared by the whole program) and `const` / `static
    /// readonly` ones (constants).
    fn state_defs<'t>(&self, n: Node<'t>, src: &[u8]) -> Vec<(Node<'t>, Node<'t>, DefKind)> {
        if n.kind_str() != "field_declaration" {
            return Vec::new();
        }
        let mods: Vec<String> = kids(n)
            .into_iter()
            .filter(|c| c.kind_str() == "modifier")
            .map(|c| text(c, src))
            .collect();
        let has = |w: &str| mods.iter().any(|m| m == w);
        let kind = if has("const") || (has("static") && has("readonly")) {
            DefKind::Constant
        } else {
            DefKind::Property
        };
        let Some(decl) = kids(n).into_iter().find(|c| c.kind_str() == "variable_declaration")
        else {
            return Vec::new();
        };
        kids(decl)
            .into_iter()
            .filter(|c| c.kind_str() == "variable_declarator")
            .filter_map(|d| d.by_field("name"))
            .map(|name| (n, name, kind))
            .collect()
    }

    fn imports_of(&self, n: Node, src: &[u8]) -> Option<Vec<ImportFact>> {
        if n.kind_str() != "using_directive" {
            return None;
        }
        let alias = n.by_field("name").map(|a| text(a, src));
        let target = kids(n)
            .into_iter()
            .filter(|c| matches!(c.kind_str(), "qualified_name" | "identifier" | "generic_name"))
            .find(|c| n.by_field("name").is_none_or(|a| a.id() != c.id()))?;
        let module = text(target, src);
        let is_static = all_kids(n).iter().any(|c| c.kind_str() == "static");
        let mut f = match alias {
            Some(a) => {
                let mut f = import(n, ImportForm::Module, module);
                f.alias = Some(a);
                f
            }
            None => import(n, ImportForm::Wildcard, module),
        };
        f.is_static = is_static;
        // A using of a namespace body belongs to that body, not the whole
        // file. A file-scoped namespace is a body too (C# 14.5.1).
        let mut parent = n.parent();
        let mut root = n;
        while let Some(p) = parent {
            root = p;
            if matches!(p.kind_str(), "namespace_declaration" | "file_scoped_namespace_declaration")
            {
                f.scope = Some((p.start_byte(), p.end_byte()));
                break;
            }
            parent = p.parent();
        }
        // The grammar puts the directives after `namespace App.Sub;` beside
        // it in the compilation unit, not inside its declaration node.
        if let Some(ns) = all_kids(root)
            .iter()
            .find(|p| p.kind_str() == "file_scoped_namespace_declaration")
            .filter(|ns| f.scope.is_none() && n.start_byte() > ns.start_byte())
        {
            f.scope = Some((ns.start_byte(), usize::MAX));
        }
        // `global using N;`: every file of the project sees it
        f.public = all_kids(n).iter().any(|c| c.kind_str() == "global");
        Some(vec![f])
    }

    fn package_of(&self, n: Node, src: &[u8]) -> Option<String> {
        (n.kind_str() == "file_scoped_namespace_declaration")
            .then(|| n.by_field("name").map(|c| text(c, src)))
            .flatten()
    }

    fn extra_def<'t>(&self, n: Node<'t>, _src: &[u8]) -> Option<(Node<'t>, DefKind)> {
        (n.kind_str() == "property_declaration")
            .then(|| n.by_field("name").map(|x| (x, DefKind::Property)))
            .flatten()
    }

    fn heritage_of(&self, n: Node, src: &[u8]) -> Vec<(RefKind, Vec<String>)> {
        kids(n)
            .into_iter()
            .filter(|c| c.kind_str() == "base_list")
            .flat_map(kids)
            .filter_map(|c| path_of(c, src))
            .map(|p| (RefKind::Base, p))
            .collect()
    }
}
