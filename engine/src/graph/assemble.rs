//! Nodes and links from file facts, in graphify's shape and label conventions:
//! a hub node per file labelled with its basename, functions `name()`, methods
//! `.name()`, types bare; `contains` from a file or a non-class parent,
//! `method` from a class-like parent to a callable, `case_of` to an enum member.

use std::sync::Arc;

use serde_json::{json, Value};

use super::ids::{file_slugs, slug, IdAllocator};
use super::links::Contain;
use super::nodes::{AnyNode, Node, Unlisted};
use crate::facts::{Def, DefKind, FileFacts};

pub struct Assembled {
    /// The files', headings' and definitions' nodes; the resolver adds its
    /// own (`AnyNode::Json`) after them.
    pub nodes: Vec<AnyNode>,
    /// The containment edges, their `file` the index of the file in `files`.
    pub links: Vec<Contain>,
    pub id_collisions: usize,
    /// The hub node id of each file, in `files` order.
    pub hubs: Vec<Arc<str>>,
    /// The node id of each definition (`None` when it is no node), per file.
    pub def_ids: Vec<Vec<Option<Arc<str>>>>,
    /// The node id of each heading (`FileFacts::headings` order), per file;
    /// empty for a source file.
    pub headings: Vec<Vec<Arc<str>>>,
    /// The ids handed out, so that the nodes added later stay unique.
    pub ids: IdAllocator,
}

fn basename(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

pub fn link(source: &str, target: &str, relation: &str, file: &str, line: u32) -> Value {
    json!({
        "source": source,
        "target": target,
        "relation": relation,
        "confidence": "EXTRACTED",
        "confidence_score": 1.0,
        "weight": 1.0,
        "source_file": file,
        "source_location": format!("L{line}"),
    })
}

/// A containment edge; its `file` is the file's index in the facts.
fn contain(
    source: Arc<str>,
    target: &Arc<str>,
    relation: &'static str,
    file: usize,
    line: u32,
) -> Contain {
    Contain { source, target: target.clone(), relation, file: file as u32, line }
}

/// The definition a def hangs off, among those that become nodes: its nearest
/// emitted lexical ancestor when that is class-like; otherwise the type it is
/// declared for (Go receiver, Rust `impl`, `Session::Get`, Swift extension)
/// when the file defines it; otherwise the nearest emitted ancestor, if any.
pub fn resolve_parents(defs: &[Def], emitted: &[bool]) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = Vec::with_capacity(defs.len());
    for (i, d) in defs.iter().enumerate() {
        let mut lexical = d.parent;
        while let Some(p) = lexical {
            if emitted[p] {
                break;
            }
            lexical = defs[p].parent;
        }
        let class_parent = lexical.filter(|p| defs[*p].kind.is_class_like());
        let resolved = class_parent.or_else(|| {
            let owner = d.rare().owner.as_deref()?;
            let bare = owner.rsplit(['.', ':']).next().unwrap_or(owner);
            defs.iter()
                .enumerate()
                .find(|(j, c)| *j != i && emitted[*j] && c.kind.is_class_like() && c.name == bare)
                .map(|(j, _)| j)
        });
        out.push(resolved.or(lexical));
    }
    out
}

/// The definitions in the order they are written, but each after the one it
/// hangs off: an owner found after its members (Lua's `local M = {}`, read
/// once the chunk is, or a Go type declared below its methods) comes first,
/// so they have its id.
fn parents_first(parents: &[Option<usize>]) -> Vec<usize> {
    let mut done = vec![false; parents.len()];
    let mut out = Vec::with_capacity(parents.len());
    for i in 0..parents.len() {
        let mut chain = Vec::new();
        let mut at = Some(i);
        while let Some(x) = at.filter(|&x| !done[x]) {
            done[x] = true;
            chain.push(x);
            at = parents[x];
        }
        out.extend(chain.into_iter().rev());
    }
    out
}

fn def_label(d: &Def, method: bool) -> String {
    if d.kind.is_callable() {
        if method {
            format!(".{}()", d.name)
        } else {
            format!("{}()", d.name)
        }
    } else {
        d.name.clone()
    }
}

pub fn assemble(files: &[FileFacts]) -> Assembled {
    let paths: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
    let slugs = file_slugs(&paths);
    let mut ids = IdAllocator::default();
    let mut nodes = Vec::new();
    let mut links = Vec::new();

    let mut hubs = Vec::with_capacity(files.len());
    let mut all_def_ids = Vec::with_capacity(files.len());
    let mut all_headings = Vec::with_capacity(files.len());
    for (fi, (facts, file_slug)) in files.iter().zip(&slugs).enumerate() {
        let rel = facts.path.as_str();
        let hub = ids.claim(file_slug.clone());
        hubs.push(hub.clone());
        let hub_at = nodes.len();
        let source: Arc<str> = Arc::from(rel);
        nodes.push(AnyNode::Typed(Node::file(
            hub.clone(),
            basename(rel),
            source.clone(),
            facts.lines,
            facts.is_document,
            facts.lang,
        )));

        if facts.is_document {
            let mut heading_ids: Vec<(u32, Arc<str>)> = Vec::new(); // open (level, id)
            let mut these = Vec::with_capacity(facts.headings.len());
            for h in &facts.headings {
                while heading_ids.last().is_some_and(|(lvl, _)| *lvl >= h.level) {
                    heading_ids.pop();
                }
                let parent = heading_ids.last().map(|(_, id)| id.clone()).unwrap_or(hub.clone());
                let id = ids.claim(format!("{file_slug}_{}", slug(&h.text)));
                nodes.push(AnyNode::Typed(Node::heading(
                    id.clone(),
                    &h.text,
                    source.clone(),
                    h.line,
                    h.end_line,
                    h.level,
                )));
                links.push(contain(parent, &id, "contains", fi, h.line));
                these.push(id.clone());
                heading_ids.push((h.level, id));
            }
            all_def_ids.push(Vec::new());
            all_headings.push(these);
            continue;
        }
        all_headings.push(Vec::new());

        let Some(lang) = facts.lang else {
            all_def_ids.push(vec![None; facts.defs.len()]);
            continue;
        };
        let module = lang.module();
        let defs = &facts.defs;
        let emitted: Vec<bool> = defs
            .iter()
            .map(|d| {
                module.emits_node(d.kind)
                    && !d.misread
                    && !d.block
                    && !(d.decl_only && d.kind.is_state())
            })
            .collect();
        // what `definition_spans` gives: a node says whether it is one, and
        // the file's hub lists the ones that are no node, in their place
        let spanned = |d: &Def| !d.extra && !d.block && !d.unspanned;
        let mut unlisted = Vec::new();
        let mut at = 0u32;
        for (i, d) in defs.iter().enumerate() {
            if !spanned(d) {
                continue;
            }
            if !emitted[i] {
                unlisted.push(Unlisted {
                    index: at,
                    region_start: d.region_start,
                    end_line: d.end_line,
                    def_line: d.def_line,
                    qualname: d.qualname.as_str().into(),
                });
            }
            at += 1;
        }
        if let AnyNode::Typed(n) = &mut nodes[hub_at] {
            n.set_extras(unlisted, facts.bodies.clone());
        }
        let parents = resolve_parents(defs, &emitted);
        let mut node_ids: Vec<Option<Arc<str>>> = vec![None; defs.len()];
        let mut chains: Vec<Vec<String>> = vec![Vec::new(); defs.len()];

        for i in parents_first(&parents) {
            let d = &defs[i];
            if !emitted[i] {
                continue;
            }
            let parent = parents[i];
            let mut chain = parent.map(|p| chains[p].clone()).unwrap_or_default();
            chain.push(d.name.clone());
            let class_parent = parent.is_some_and(|p| defs[p].kind.is_class_like());
            let mut kind = d.kind;
            if kind == DefKind::Function && class_parent {
                kind = DefKind::Method;
            }
            let method = matches!(kind, DefKind::Method | DefKind::Constructor) || class_parent;
            let label = def_label(d, method);
            let id = ids.claim(format!("{file_slug}_{}", slug(&chain.join("_"))));

            // (`declaration`: a C/C++ prototype, or a method declared in its
            // class: its body is another node's, the one a use of its name
            // resolves to)
            let mut node = Node::def(
                id.clone(),
                label,
                source.clone(),
                (d.def_line, d.end_line),
                kind,
                &d.qualname,
                lang,
                d.region_start,
                (d.is_test, d.decl_only, spanned(d)),
            );
            let rare = d.rare();
            if rare.sync.is_some() || rare.guarded_by.is_some() {
                node.set_sync(rare.sync.as_deref(), rare.guarded_by.as_deref());
            }
            nodes.push(AnyNode::Typed(node));

            let (source, relation) = match parent {
                Some(p) => {
                    // (a member of Python's `class State(Enum)` hangs off it
                    // as a class attribute does: graphify's shape)
                    let python_enum = lang == crate::lang::Lang::Python && class_parent;
                    let rel = if kind == DefKind::EnumMember && !python_enum {
                        "case_of"
                    } else if kind == DefKind::EnumMember {
                        "defines"
                    } else if kind.is_callable() && class_parent {
                        "method"
                    } else if kind == DefKind::Property && class_parent {
                        "defines"
                    } else {
                        "contains"
                    };
                    (node_ids[p].clone().unwrap_or(hub.clone()), rel)
                }
                None => {
                    (hub.clone(), if kind == DefKind::EnumMember { "case_of" } else { "contains" })
                }
            };
            links.push(contain(source, &id, relation, fi, d.def_line));
            node_ids[i] = Some(id);
            chains[i] = chain;
        }
        all_def_ids.push(node_ids);
    }
    Assembled {
        nodes,
        links,
        id_collisions: ids.collisions,
        hubs,
        def_ids: all_def_ids,
        headings: all_headings,
        ids,
    }
}
