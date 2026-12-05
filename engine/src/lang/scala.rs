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
    /// `private` (not `private[p]`, which its package sees).
    fn private_def(&self, node: Node, src: &[u8]) -> bool {
        kids(node).into_iter().filter(|c| c.kind_str() == "modifiers").any(|m| {
            kids(m)
                .into_iter()
                .any(|a| a.kind_str() == "access_modifier" && text(a, src).trim() == "private")
        })
    }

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
        // (`_root_.p` is the top-level package p: imports name nothing else)
        for p in &mut paths {
            if let Some(rest) = p.strip_prefix("_root_.") {
                *p = rest.to_string();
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
                // (`import p.given` brings the givens, whose names are no
                // names of the scope: spec 4 'Given Imports')
                "namespace_wildcard" if text(c, src).starts_with("given") => selectors = true,
                "namespace_wildcard" => {
                    out.push(import(n, ImportForm::Wildcard, base.clone()));
                    selectors = true;
                }
                // `import p.X as Y`, `import p as q` (a package by another name)
                "as_renamed_identifier" => {
                    selectors = true;
                    let name = c.by_field("name").map(|x| text(x, src));
                    let alias = c.by_field("alias").map(|x| text(x, src));
                    if let Some(name) = name {
                        if base.is_empty() {
                            let mut f = import(n, ImportForm::Module, name);
                            f.alias = alias;
                            out.push(f);
                        } else {
                            let mut f = import(n, ImportForm::From, base.clone());
                            f.names.push((name, alias));
                            out.push(f);
                        }
                    }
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
                            "namespace_wildcard" if text(s, src).starts_with("given") => {}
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
        if let Some(scope) = import_scope(n) {
            for f in &mut out {
                f.scope = Some(scope);
            }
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

/// Where an import is in force when that is not the whole file: from the end
/// of the clause to the end of the block or template body it is written in,
/// or, at the top of a unit, to the end of the unit when a definition comes
/// before it (spec 4 'Non-given Imports': the scope of an import starts
/// immediately after the clause and extends to the end of the enclosing
/// block, template, package clause or compilation unit).
fn import_scope(n: Node) -> Option<(usize, usize)> {
    let p = n.parent()?;
    match p.kind_str() {
        "block" | "template_body" | "indented_block" | "indented_cases" | "case_block" => {
            Some((n.end_byte(), p.end_byte()))
        }
        "compilation_unit" | "package_clause" => {
            let mut c = n.prev_named_sibling();
            while let Some(x) = c {
                if !matches!(
                    x.kind_str(),
                    "import_declaration" | "package_clause" | "comment" | "block_comment"
                ) {
                    return Some((n.end_byte(), p.end_byte()));
                }
                c = x.prev_named_sibling();
            }
            None
        }
        _ => None,
    }
}
