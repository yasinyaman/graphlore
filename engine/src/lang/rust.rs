//! Rust. `impl Type` prefixes its methods with the type (no definition of its
//! own), inline `mod` blocks only prefix names, `mod foo;` is skipped, and
//! `#[cfg(test)]` modules and `#[test]` functions are test regions.
//!
//! `use` trees are flattened into one fact per name (`use a::{b::C, d as e}`
//! is `C` from `a::b` and `d` from `a`, as `e`); `impl Trait for Type` makes
//! `Type` implement `Trait`, and `trait A: B` makes `A` extend `B`.

use crate::parse::Fields;
use crate::parse::Kinds;
use std::sync::LazyLock;

use regex::Regex;
use tree_sitter::Node;

use super::LanguageModule;
use crate::facts::{DefKind, ImportFact, ImportForm, RefKind};
use crate::generic::{end_line, kids, line, text};
use crate::refs::{import, path_of};

pub struct Rust;

static CFG_TEST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bcfg\s*\((?:[^()]|\([^()]*\))*\btest\b").expect("valid regex"));
static CFG_NOT_TEST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bnot\s*\(\s*test\s*\)").expect("valid regex"));
static TEST_ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#\s*\[\s*(?:[\w:]+::)?test\s*(?:\(|\])").expect("valid regex"));
static CFG_FEATURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^#\s*\[\s*cfg\s*\(\s*feature\s*=\s*\"((?:\\.|[^\"\\])*)\"\s*\)\s*\]$"#)
        .expect("valid regex")
});
static CFG_NOT_FEATURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^#\s*\[\s*cfg\s*\(\s*not\s*\(\s*feature\s*=\s*\"((?:\\.|[^\"\\])*)\"\s*\)\s*\)\s*\]$"#,
    )
    .expect("valid regex")
});
static QUOTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""((?:\\.|[^"\\])*)""#).expect("valid regex"));

/// How a Cargo feature the file's crate turns on is passed to the reader:
/// one of the names a file is read with (`parse::with_shadowed`), beside the
/// wrapper names, so the facts cache reads a file again when they change.
pub const FEATURE_PREFIX: &str = "feature:";

/// Whether the crate of the file being read turns `name` on.
fn feature_on(name: &str) -> bool {
    crate::parse::shadowed(&format!("{FEATURE_PREFIX}{name}"))
}

/// The features a build of the crate turns on when it is given no flags:
/// `default` and, from it, every feature a turned-on feature lists in the
/// `[features]` table of its `Cargo.toml` (`dep:x` and `x/feat` turn on
/// nothing of the crate's own). Read crudely, line by line, as the module
/// paths are; a list may run over several lines.
pub fn default_features(cargo_toml: &str) -> Vec<String> {
    use std::collections::{BTreeSet, HashMap};
    let mut table: HashMap<String, Vec<String>> = HashMap::new();
    let mut section = String::new();
    let mut open: Option<(String, String)> = None;
    for line in cargo_toml.lines() {
        let t = without_comment(line).trim().to_string();
        if let Some((key, mut list)) = open.take() {
            list.push_str(&t);
            if t.contains(']') {
                table.insert(key, quoted(&list));
            } else {
                open = Some((key, list));
            }
            continue;
        }
        if t.starts_with('[') {
            section = t.trim_matches(|c| c == '[' || c == ']').trim().to_string();
            continue;
        }
        if section != "features" {
            continue;
        }
        let Some((k, v)) = t.split_once('=') else { continue };
        let key = k.trim().trim_matches('"').to_string();
        let v = v.trim();
        if !v.starts_with('[') {
            continue;
        }
        if v.contains(']') {
            table.insert(key, quoted(v));
        } else {
            open = Some((key, v.to_string()));
        }
    }
    let mut on: BTreeSet<String> = BTreeSet::new();
    if !table.contains_key("default") {
        return Vec::new();
    }
    let mut todo = vec!["default".to_string()];
    while let Some(f) = todo.pop() {
        if !on.insert(f.clone()) {
            continue;
        }
        for x in table.get(&f).into_iter().flatten() {
            if !x.starts_with("dep:") && !x.contains('/') {
                todo.push(x.clone());
            }
        }
    }
    on.into_iter().collect()
}

/// A TOML line up to a `#` that is not inside a string.
fn without_comment(line: &str) -> &str {
    let mut in_string = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_string = !in_string,
            '#' if !in_string => return &line[..i],
            _ => {}
        }
    }
    line
}

/// The strings of a TOML array.
fn quoted(list: &str) -> Vec<String> {
    QUOTED.captures_iter(list).map(|c| c[1].to_string()).collect()
}
static MOD_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^#\s*\[\s*path\s*=\s*(\"(?:\\.|[^\"\\])*\")\s*\]$"#).expect("valid regex")
});
static CFG_MOD_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^#\s*\[\s*cfg_attr\s*\(\s*(.*?)\s*,\s*path\s*=\s*(\"(?:\\.|[^\"\\])*\")\s*\)\s*\]$"#,
    )
    .expect("valid regex")
});

fn is_cfg_test(attr: &str) -> bool {
    CFG_TEST.is_match(attr) && !CFG_NOT_TEST.is_match(attr)
}

/// Texts of the `#[...]` attributes stacked right above `node`.
fn attributes(node: Node, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut prev = node.prev_named_sibling();
    while let Some(p) = prev {
        if p.kind_str() == "attribute_item" {
            out.push(text(p, src));
        } else if !p.kind_str().contains("comment") {
            break;
        }
        prev = p.prev_named_sibling();
    }
    out
}

/// The explicit file of a `mod name;`, when its `path` attribute is active.
/// Only the cfg predicates whose value needs no build configuration are known:
/// empty `all()` is true, empty `any()` false, and `not` reverses them.
pub fn module_path(node: Node, src: &[u8]) -> Option<String> {
    for attr in attributes(node, src) {
        if let Some(c) = MOD_PATH.captures(&attr) {
            return serde_json::from_str(c.get(1)?.as_str()).ok();
        }
        let Some(c) = CFG_MOD_PATH.captures(&attr) else { continue };
        let condition =
            c.get(1)?.as_str().chars().filter(|ch| !ch.is_whitespace()).collect::<String>();
        let active = match condition.as_str() {
            "all()" | "not(any())" => true,
            "any()" | "not(all())" => false,
            _ => continue,
        };
        if active {
            return serde_json::from_str(c.get(2)?.as_str()).ok();
        }
    }
    None
}

/// Flatten a `use` tree under `prefix` into `(path, alias, wildcard)` leaves.
fn use_leaves(
    n: Node,
    src: &[u8],
    prefix: &[String],
    out: &mut Vec<(Vec<String>, Option<String>, bool)>,
) {
    match n.kind_str() {
        "use_list" => {
            for c in kids(n) {
                use_leaves(c, src, prefix, out);
            }
        }
        "scoped_use_list" => {
            let mut p = prefix.to_vec();
            if let Some(path) = n.by_field("path").and_then(|x| path_of(x, src)) {
                p.extend(path);
            }
            if let Some(list) = n.by_field("list") {
                use_leaves(list, src, &p, out);
            }
        }
        "use_as_clause" => {
            let mut p = prefix.to_vec();
            if let Some(path) = n.by_field("path").and_then(|x| path_of(x, src)) {
                p.extend(path);
            }
            out.push((p, n.by_field("alias").map(|a| text(a, src)), false));
        }
        "use_wildcard" => {
            let mut p = prefix.to_vec();
            if let Some(path) = kids(n).into_iter().next().and_then(|x| path_of(x, src)) {
                p.extend(path);
            }
            out.push((p, None, true));
        }
        _ => {
            if let Some(path) = path_of(n, src) {
                let mut p = prefix.to_vec();
                p.extend(path);
                out.push((p, None, false));
            }
        }
    }
}

/// The names of the inline modules (`mod m { … }`) around a node, outermost
/// first. Climbs with `parent()`: called for `use` declarations only.
fn inline_mods(n: Node, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = n.parent();
    while let Some(p) = cur {
        if p.kind_str() == "mod_item" && p.by_field("body").is_some() {
            out.push(p.by_field("name").map(|x| text(x, src)).unwrap_or_default());
        }
        cur = p.parent();
    }
    out.reverse();
    out
}

/// The block a `use` is written in, when that is inside a function (`fn f()
/// { use m::g; }`) rather than in a module: its names are the block's.
fn use_block(n: Node) -> Option<(usize, usize)> {
    let mut cur = n.parent();
    while let Some(p) = cur {
        match p.kind_str() {
            "block" => return Some((p.start_byte(), p.end_byte())),
            "mod_item" | "source_file" => return None,
            _ => cur = p.parent(),
        }
    }
    None
}

/// A `use` path written inside inline modules, as the file's module sees it:
/// `super::x` in `mod tests` is `self::x`, `self::x` is `self::tests::x`.
/// `None` when it only names the file's own module, which the file's scope
/// holds already.
fn out_of_inline(
    path: Vec<String>,
    inline: &[String],
    wildcard: bool,
    aliased: bool,
) -> Option<Vec<String>> {
    if inline.is_empty() {
        return Some(path);
    }
    let supers = path.iter().take_while(|s| *s == "super").count();
    let out: Vec<String> = if supers > inline.len() {
        path[inline.len()..].to_vec()
    } else if supers > 0 {
        let mut v = vec!["self".to_string()];
        v.extend(inline[..inline.len() - supers].iter().cloned());
        v.extend(path[supers..].iter().cloned());
        v
    } else if path.first().is_some_and(|s| s == "self") {
        let mut v = vec!["self".to_string()];
        v.extend(inline.iter().cloned());
        v.extend(path[1..].iter().cloned());
        v
    } else {
        return Some(path);
    };
    // `use super::{self};` in `mod tests` names the file's own module, which
    // the file's scope holds already; an alias of it is a new binding.
    let own_module = !wildcard && out.len() == 2 && out[0] == "self" && out[1] == "self";
    (aliased || !own_module).then_some(out)
}

impl LanguageModule for Rust {
    fn enabled(&self, node: Node, src: &[u8]) -> bool {
        // The features on are those a build with no flags turns on
        // (`default_features` of the file's crate, `lib::rust_features`).
        // Other cfg predicates stay present: `cfg(test)` also feeds
        // test-region analysis.
        attributes(node, src).iter().all(|a| {
            if let Some(c) = CFG_FEATURE.captures(a) {
                return feature_on(&c[1]);
            }
            if let Some(c) = CFG_NOT_FEATURE.captures(a) {
                return !feature_on(&c[1]);
            }
            true
        })
    }

    fn may_disable(&self, src: &[u8]) -> bool {
        // (both cfg forms `enabled` reads name a `feature`)
        src.windows(b"feature".len()).any(|w| w == b"feature")
    }

    fn needs_import(&self) -> bool {
        true
    }

    fn private_def(&self, node: Node, _src: &[u8]) -> bool {
        // A restricted `pub(crate)` / `pub(super)` is still not private to its
        // own module; the glob visibility walk applies the module relation.
        !kids(node).iter().any(|c| c.kind_str() == "visibility_modifier")
    }

    /// A struct's or union's named fields: a value's `u.n` reads or writes them.
    fn state_defs<'t>(&self, n: Node<'t>, _src: &[u8]) -> Vec<(Node<'t>, Node<'t>, DefKind)> {
        if n.kind_str() != "field_declaration"
            || !n
                .parent()
                .and_then(|l| l.parent())
                .is_some_and(|s| matches!(s.kind_str(), "struct_item" | "union_item"))
        {
            return Vec::new();
        }
        n.by_field("name").map(|name| vec![(n, name, DefKind::Property)]).unwrap_or_default()
    }

    fn extra_def<'t>(&self, n: Node<'t>, _src: &[u8]) -> Option<(Node<'t>, DefKind)> {
        // `const X: T = …;` / `static X: T = …;`, including a block-local item.
        if !matches!(n.kind_str(), "const_item" | "static_item") {
            return None;
        }
        // a `static` is one place in memory every function shares; a `const`
        // is copied where it is used
        let kind =
            if n.kind_str() == "static_item" { DefKind::Variable } else { DefKind::Constant };
        n.by_field("name").map(|x| (x, kind))
    }

    fn imports_of(&self, n: Node, src: &[u8]) -> Option<Vec<ImportFact>> {
        match n.kind_str() {
            "use_declaration" => {
                let mut leaves = Vec::new();
                if let Some(arg) = n.by_field("argument") {
                    use_leaves(arg, src, &[], &mut leaves);
                }
                // inside an inline `mod tests { … }`, `super` is this file's own
                // module, not its parent's file
                let inline = inline_mods(n, src);
                let public = kids(n).iter().any(|c| c.kind_str() == "visibility_modifier");
                let mut out: Vec<ImportFact> = Vec::new();
                for (path, alias, wildcard) in leaves {
                    let Some(path) = out_of_inline(path, &inline, wildcard, alias.is_some()) else {
                        continue;
                    };
                    if wildcard {
                        out.push(import(n, ImportForm::Wildcard, path.join("::")));
                        continue;
                    }
                    let Some((last, module)) = path.split_last() else { continue };
                    // `use super::Thing;` in `mod tests`: Thing as the file's own
                    // module has it, an item or a name it imports. A glob of
                    // that module limited to the one name: a binding of the
                    // name would stand where the file's own import of it does.
                    if !inline.is_empty() && alias.is_none() && module == ["self"] && last != "self"
                    {
                        let mut f = import(n, ImportForm::Wildcard, "self");
                        f.names.push((last.clone(), None));
                        out.push(f);
                        continue;
                    }
                    if last == "self" {
                        let mut f = import(n, ImportForm::Module, module.join("::"));
                        f.alias = alias;
                        out.push(f);
                    } else {
                        let mut f = import(n, ImportForm::From, module.join("::"));
                        f.names.push((last.clone(), alias));
                        out.push(f);
                    }
                }
                let block = use_block(n);
                for f in &mut out {
                    f.public = public;
                    f.scope = block;
                    // (a plain first name: since 2018 a name in scope where
                    // the `use` is, a child of the inline module first)
                    let first = f.module.split("::").next().unwrap_or("");
                    let plain = !first.is_empty()
                        && !matches!(first, "crate" | "self" | "super" | "std" | "core" | "alloc");
                    if plain && !inline.is_empty() {
                        f.within = inline.clone();
                    }
                }
                Some(out)
            }
            "extern_crate_declaration" => {
                let name = n.by_field("name").map(|x| text(x, src))?;
                let mut f = import(n, ImportForm::Module, name);
                f.alias = n.by_field("alias").map(|x| text(x, src));
                Some(vec![f])
            }
            _ => None,
        }
    }

    fn heritage_of(&self, n: Node, src: &[u8]) -> Vec<(RefKind, Vec<String>)> {
        match n.kind_str() {
            "impl_item" => {
                let Some(t) = n.by_field("trait") else { return Vec::new() };
                let mut out: Vec<(RefKind, Vec<String>)> =
                    path_of(t, src).map(|p| (RefKind::Implements, p)).into_iter().collect();
                // `impl From<Config> for Agent`: the types the trait is
                // written with are the implementing type's uses
                let mut stack: Vec<Node> =
                    t.by_field("type_arguments").map(kids).unwrap_or_default();
                while let Some(a) = stack.pop() {
                    match a.kind_str() {
                        "type_identifier" | "scoped_type_identifier" => {
                            if let Some(p) = path_of(a, src) {
                                out.push((RefKind::Type, p));
                            }
                        }
                        "lifetime" | "primitive_type" => {}
                        _ => stack.extend(kids(a)),
                    }
                }
                out
            }
            "trait_item" => n
                .by_field("bounds")
                .map(|b| {
                    kids(b)
                        .into_iter()
                        .filter_map(|c| path_of(c, src))
                        .map(|p| (RefKind::Inherits, p))
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn heritage_owner(&self, n: Node, src: &[u8]) -> Option<String> {
        let t = n.by_field("type")?;
        let base = t.by_field("type").unwrap_or(t);
        // A slice, tuple or another constructed type has no name path, but its
        // impl still needs the same owner spelling the method definitions get.
        path_of(base, src).and_then(|p| p.last().cloned()).or_else(|| Some(text(base, src)))
    }

    /// `spans._test_regions_rust`.
    fn test_regions(&self, root: Node, src: &[u8]) -> Vec<(u32, u32)> {
        if kids(root)
            .iter()
            .any(|c| c.kind_str() == "inner_attribute_item" && is_cfg_test(&text(*c, src)))
        {
            return vec![(1, end_line(root))];
        }
        let mut regions = Vec::new();
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            for child in kids(node).into_iter().rev() {
                let span = (line(child), end_line(child));
                if child.kind_str() == "mod_item" {
                    let inner = child.by_field("body").is_some_and(|b| {
                        kids(b).iter().any(|c| {
                            c.kind_str() == "inner_attribute_item" && is_cfg_test(&text(*c, src))
                        })
                    });
                    if inner || attributes(child, src).iter().any(|a| is_cfg_test(a)) {
                        regions.push(span);
                        continue;
                    }
                } else if child.kind_str() == "function_item"
                    // (`#[cfg(test)] fn get_limited(&self)`: a helper only
                    // the tests are compiled with)
                    && attributes(child, src).iter().any(|a| TEST_ATTR.is_match(a) || is_cfg_test(a))
                {
                    regions.push(span);
                    continue;
                }
                stack.push(child);
            }
        }
        regions.sort_unstable();
        regions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A walk skips `enabled` only for a source no `cfg(feature …)` can be
    /// in: both forms `enabled` reads name a `feature`.
    #[test]
    fn only_a_source_that_names_a_feature_may_disable_a_node() {
        assert!(!Rust.may_disable(b"#[cfg(test)]\nfn f() {}\n"));
        assert!(Rust.may_disable(b"#[cfg(feature = \"x\")]\nfn f() {}\n"));
        assert!(Rust.may_disable(b"#[cfg(not(feature = \"x\"))]\nfn f() {}\n"));
    }
}
