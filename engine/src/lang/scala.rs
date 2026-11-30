//! Scala. The generic rule covers classes, objects, traits, enums and their
//! cases, and functions. Imports: `import a.b.C`, `import a.b.{C, D => E}`,
//! `import a.b._` (or `*`). In `extends A with B`, `A` is the superclass and
//! the rest are mixed in.

use crate::parse::Fields;
use crate::parse::Kinds;
use tree_sitter::Node;

use super::java::dotted_import;
use super::LanguageModule;
use crate::facts::{DefKind, ImportFact, ImportForm, RefKind};
use crate::generic::{kids, text};
use crate::refs::{import, path_of};

pub struct Scala;

impl LanguageModule for Scala {
    /// `var` / `val` at the top level or in an `object` (one shared instance).
    fn state_defs<'t>(&self, n: Node<'t>, _src: &[u8]) -> Vec<(Node<'t>, Node<'t>, DefKind)> {
        let kind = match n.kind_str() {
            "var_definition" => DefKind::Variable,
            "val_definition" => DefKind::Constant,
            _ => return Vec::new(),
        };
        let shared = n.parent().is_some_and(|p| {
            p.kind_str() == "compilation_unit"
                || (p.kind_str() == "template_body"
                    && p.parent().is_some_and(|o| o.kind_str() == "object_definition"))
        });
        // a `var` / `val` of a class or trait: a field of each instance
        let member = n.parent().is_some_and(|p| {
            p.kind_str() == "template_body"
                && p.parent().is_some_and(|o| {
                    matches!(o.kind_str(), "class_definition" | "trait_definition")
                })
        });
        let kind = if member && kind == DefKind::Variable { DefKind::Property } else { kind };
        match n.by_field("pattern").filter(|p| p.kind_str() == "identifier") {
            Some(name) if shared || member => vec![(n, name, kind)],
            _ => Vec::new(),
        }
    }

    fn imports_of(&self, n: Node, src: &[u8]) -> Option<Vec<ImportFact>> {
        if n.kind_str() != "import_declaration" {
            return None;
        }
        let mut paths = vec![String::new()];
        let mut cursor = n.walk();
        for (i, c) in n.children(&mut cursor).enumerate() {
            if n.field_name_for_child(i as u32) == Some("path") && c.is_named() {
                let path = paths.last_mut().unwrap();
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(&text(c, src));
            } else if text(c, src) == "," {
                paths.push(String::new());
            }
        }
        let base = paths.pop().unwrap_or_default();
        let mut out: Vec<ImportFact> = paths
            .into_iter()
            .filter(|path| !path.is_empty())
            .map(|path| dotted_import(n, &path, false, None))
            .collect();
        let mut selectors = false;
        for c in kids(n) {
            match c.kind_str() {
                "namespace_wildcard" => {
                    out.push(import(n, ImportForm::Wildcard, base.clone()));
                    selectors = true;
                }
                "namespace_selectors" => {
                    selectors = true;
                    let mut f = import(n, ImportForm::From, base.clone());
                    for s in kids(c) {
                        match s.kind_str() {
                            "identifier" => f.names.push((text(s, src), None)),
                            "arrow_renamed_identifier" | "as_renamed_identifier" => {
                                let name = s.by_field("name").map(|x| text(x, src));
                                let alias = s.by_field("alias").map(|x| text(x, src));
                                if let Some(name) = name {
                                    f.names.push((name, alias));
                                }
                            }
                            "namespace_wildcard" => {
                                out.push(import(n, ImportForm::Wildcard, base.clone()))
                            }
                            _ => {}
                        }
                    }
                    out.push(f);
                }
                _ => {}
            }
        }
        if !selectors && !base.is_empty() {
            out.push(dotted_import(n, &base, false, None));
        }
        Some(out)
    }

    fn package_of(&self, n: Node, src: &[u8]) -> Option<String> {
        (n.kind_str() == "package_clause")
            .then(|| n.by_field("name").map(|c| text(c, src)))
            .flatten()
    }

    fn heritage_of(&self, n: Node, src: &[u8]) -> Vec<(RefKind, Vec<String>)> {
        let Some(ext) = n.by_field("extend") else { return Vec::new() };
        let mut out = Vec::new();
        let mut cursor = ext.walk();
        let mut first = true;
        for (i, c) in ext.children(&mut cursor).enumerate() {
            if ext.field_name_for_child(i as u32) != Some("type") || !c.is_named() {
                continue;
            }
            if let Some(p) = path_of(c, src) {
                out.push((if first { RefKind::Inherits } else { RefKind::MixesIn }, p));
                first = false;
            }
        }
        out
    }
}
