//! Single-file components: Vue (`.vue`), Svelte (`.svelte`) and Astro
//! (`.astro`).
//!
//! A component's script is ECMAScript, so no new resolver reads it: the file
//! is given to the `ecma` module with every byte outside its scripts blanked
//! to a space (line breaks kept), so lines and columns stay the file's own,
//! as `parse.rs` blanks source. What is kept:
//!
//! - every `<script>` block, but one whose `type` names no script
//!   (`application/ld+json`, `text/template`): Vue's `<script>` and
//!   `<script setup>`, Svelte's `<script>` and `<script context="module">`,
//!   Astro's client scripts;
//! - Astro's front matter, between the `---` that opens the file and the next
//!   `---` line.
//!
//! The script's language is TypeScript when a kept block says
//! `lang="ts"` (`lang="tsx"`: TSX), and always for Astro, whose front matter is
//! TypeScript; JavaScript otherwise.
//!
//! The component itself is a definition named after its file (`UserCard.vue`
//! and `user-card.vue` are `UserCard`; SvelteKit's `+page.svelte` is `Page`)
//! spanning the file, and its module's default export, so a default import of
//! the file binds to it. A component the template uses (`<UserCard …>`, in
//! Vue also `<user-card …>`, `<Forms.Input>`) is a reference from it to the
//! name, read only when the script imports that name: an element of HTML or a
//! component registered elsewhere names nothing here. Expressions in the
//! template (`{{ format(x) }}`, `@click="save"`, `{save()}`) are not read.
//!
//! `spans.py`'s `_component_*` functions are the same rules: a change in one
//! is the same change in the other.

use crate::facts::{Def, DefKind, FileFacts, RefFact, RefKind};
use crate::lang::Lang;

/// The kind of component a file is, by its extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Vue,
    Svelte,
    Astro,
}

pub const EXTENSIONS: &[&str] = &["vue", "svelte", "astro"];

/// The `context` of a reference from a template.
pub const TEMPLATE: &str = "template";

pub fn kind(rel: &str) -> Option<Kind> {
    let base = rel.rsplit('/').next().unwrap_or(rel);
    let (_, ext) = base.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "vue" => Some(Kind::Vue),
        "svelte" => Some(Kind::Svelte),
        "astro" => Some(Kind::Astro),
        _ => None,
    }
}

/// One region of a component file, by byte range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    /// The text of a script kept for the parser, and the language it asks for.
    Script(usize, usize, Option<Lang>),
    /// What the template scanner never reads: a comment, a style sheet, a
    /// script not kept.
    Opaque(usize, usize),
}

fn starts_ci(src: &[u8], at: usize, word: &[u8]) -> bool {
    src.len() >= at + word.len() && src[at..at + word.len()].eq_ignore_ascii_case(word)
}

fn find_ci(src: &[u8], from: usize, word: &[u8]) -> Option<usize> {
    (from..src.len().saturating_sub(word.len() - 1)).find(|&i| starts_ci(src, i, word))
}

fn find(src: &[u8], from: usize, word: &[u8]) -> Option<usize> {
    src.get(from..)?.windows(word.len()).position(|w| w == word).map(|p| from + p)
}

/// The end of a start tag whose name ends at `at`: the byte after its `>`, a
/// `>` inside a quoted attribute value skipped.
fn tag_end(src: &[u8], mut at: usize) -> usize {
    let mut quote: Option<u8> = None;
    while at < src.len() {
        let b = src[at];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return at + 1,
            None => {}
        }
        at += 1;
    }
    src.len()
}

/// The value of attribute `name` in a start tag's text, lowercased; `Some("")`
/// for an attribute written with no value.
fn attr(tag: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(tag);
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !(bytes[i].is_ascii_alphabetic() || bytes[i] == b':' || bytes[i] == b'@') {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len()
            && !matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'=' | b'>' | b'/')
        {
            i += 1;
        }
        let key = &text[start..i];
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        let mut value = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                let from = i + 1;
                i = from;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                value = text[from..i.min(text.len())].to_string();
                i += 1;
            } else {
                let from = i;
                while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'>') {
                    i += 1;
                }
                value = text[from..i].to_string();
            }
        }
        if key.eq_ignore_ascii_case(name) {
            return Some(value.trim().to_ascii_lowercase());
        }
    }
    None
}

/// Whether a script's `type` is one a browser or the framework runs as a
/// script (none written is).
fn runs_as_script(ty: Option<&str>) -> bool {
    match ty {
        None | Some("") => true,
        Some(t) => matches!(
            t,
            "module"
                | "text/javascript"
                | "application/javascript"
                | "text/ecmascript"
                | "application/ecmascript"
                | "text/typescript"
                | "application/typescript"
                | "ts"
        ),
    }
}

fn lang_of(lang: Option<&str>) -> Option<Lang> {
    match lang? {
        "ts" | "typescript" => Some(Lang::TypeScript),
        "tsx" => Some(Lang::Tsx),
        _ => None,
    }
}

/// The end of Astro's front matter: the byte range of the script between the
/// `---` the file opens with and the next line that is `---`.
fn front_matter(src: &[u8]) -> Option<(usize, usize)> {
    let mut at = 0;
    // (a byte order mark and blank lines before it)
    if src.starts_with(b"\xEF\xBB\xBF") {
        at = 3;
    }
    while at < src.len() && matches!(src[at], b' ' | b'\t' | b'\r' | b'\n') {
        at += 1;
    }
    if !src[at..].starts_with(b"---") {
        return None;
    }
    let first = find(src, at, b"\n").map_or(src.len(), |n| n + 1);
    if src[at + 3..first].iter().any(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n')) {
        return None;
    }
    let mut line = first;
    while line < src.len() {
        let end = find(src, line, b"\n").unwrap_or(src.len());
        let text = &src[line..end];
        let trimmed: &[u8] = {
            let t = text.strip_suffix(b"\r").unwrap_or(text);
            let mut e = t.len();
            while e > 0 && matches!(t[e - 1], b' ' | b'\t') {
                e -= 1;
            }
            &t[..e]
        };
        if trimmed == b"---" {
            return Some((first, line));
        }
        line = end + 1;
    }
    Some((first, src.len()))
}

/// The regions of a component file: its scripts and what the template
/// scanner does not read, in order.
/// Whether a tag named `word` (`<template`) opens at `at`.
fn opens(src: &[u8], at: usize, word: &[u8]) -> bool {
    starts_ci(src, at, word)
        && src
            .get(at + word.len())
            .is_none_or(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/'))
}

/// The end of the `<template>` block that opens at `at`: after the
/// `</template>` that closes it, the ones nested in it counted.
fn template_close(src: &[u8], at: usize) -> usize {
    let mut depth = 0usize;
    let mut i = at;
    while let Some(lt) = find(src, i, b"<") {
        if opens(src, lt, b"<template") {
            let end = tag_end(src, lt + 9);
            if !src[..end].ends_with(b"/>") {
                depth += 1;
            }
            i = end;
        } else if opens(src, lt, b"</template") {
            depth = depth.saturating_sub(1);
            i = tag_end(src, lt + 10);
            if depth == 0 {
                return i;
            }
        } else {
            i = lt + 1;
        }
    }
    src.len()
}

fn regions(kind: Kind, src: &[u8]) -> Vec<Region> {
    let mut out = Vec::new();
    let mut at = 0;
    if kind == Kind::Astro {
        if let Some((from, to)) = front_matter(src) {
            out.push(Region::Script(from, to, Some(Lang::TypeScript)));
            at = (to + 3).min(src.len());
        }
    }
    // (Vue: where the top-level `<template>` block ends; a `<script>` or
    // `<style>` inside it is markup, not a block of the component)
    let mut template_end = 0;
    while at < src.len() {
        let Some(lt) = find(src, at, b"<") else { break };
        if src[lt..].starts_with(b"<!--") {
            let end = find(src, lt + 4, b"-->").map_or(src.len(), |e| e + 3);
            out.push(Region::Opaque(lt, end));
            at = end;
            continue;
        }
        if lt < template_end {
            at = lt + 1;
            continue;
        }
        if kind == Kind::Vue && opens(src, lt, b"<template") {
            template_end = template_close(src, lt);
            at = lt + 1;
            continue;
        }
        for (word, script) in [(&b"<script"[..], true), (&b"<style"[..], false)] {
            if !starts_ci(src, lt, word) {
                continue;
            }
            let after = lt + word.len();
            if src
                .get(after)
                .is_some_and(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/'))
            {
                continue;
            }
            let open_end = tag_end(src, after);
            let tag = &src[after..open_end.saturating_sub(1).max(after)];
            let self_closed = tag.ends_with(b"/");
            let close = if self_closed {
                open_end
            } else {
                find_ci(src, open_end, if script { b"</script" } else { b"</style" })
                    .unwrap_or(src.len())
            };
            let end = if close < src.len() { tag_end(src, close) } else { src.len() };
            let ty = attr(tag, "type");
            if script && runs_as_script(ty.as_deref()) {
                let lang = if kind == Kind::Astro {
                    Some(Lang::TypeScript)
                } else {
                    lang_of(attr(tag, "lang").as_deref())
                };
                out.push(Region::Opaque(lt, open_end));
                out.push(Region::Script(open_end, close, lang));
                out.push(Region::Opaque(close, end));
            } else {
                out.push(Region::Opaque(lt, end));
            }
            at = end;
            break;
        }
        if at <= lt {
            at = lt + 1;
        }
    }
    out
}

/// The language a component's scripts are parsed as.
pub fn script_lang(kind: Kind, src: &[u8]) -> Lang {
    if kind == Kind::Astro {
        return Lang::TypeScript;
    }
    let mut lang = Lang::JavaScript;
    for r in regions(kind, src) {
        match r {
            Region::Script(_, _, Some(Lang::Tsx)) => return Lang::Tsx,
            Region::Script(_, _, Some(l)) => lang = l,
            _ => {}
        }
    }
    lang
}

/// The source as the parser is given it: every byte outside a kept script a
/// space, line breaks kept.
pub fn blank(kind: Kind, src: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> =
        src.iter().map(|&b| if b == b'\n' || b == b'\r' { b } else { b' ' }).collect();
    for r in regions(kind, src) {
        if let Region::Script(from, to, _) = r {
            out[from..to].copy_from_slice(&src[from..to]);
        }
    }
    out
}

/// The name a component is known by: its file's stem in PascalCase
/// (`user-card` and `UserCard` are `UserCard`, `+page` is `Page`, `[slug]`
/// is `Slug`); `Component` when nothing of it is a letter or a digit.
pub fn component_name(rel: &str) -> String {
    let base = rel.rsplit('/').next().unwrap_or(rel);
    let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
    let name = pascal(stem);
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        format!("Component{name}")
    } else {
        name
    }
}

/// `user-card` → `UserCard`; a name already in PascalCase is kept.
fn pascal(text: &str) -> String {
    let mut out = String::new();
    for part in text.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

fn line_at(src: &[u8], byte: usize) -> u32 {
    src[..byte.min(src.len())].iter().filter(|b| **b == b'\n').count() as u32 + 1
}

fn lines(src: &[u8]) -> u32 {
    let n = src.iter().filter(|b| **b == b'\n').count() as u32;
    if src.last().is_some_and(|b| *b != b'\n') || src.is_empty() {
        n + 1
    } else {
        n.max(1)
    }
}

/// The definition a component is, spanning its file.
pub fn definition(rel: &str, src: &[u8]) -> Def {
    let name = component_name(rel);
    Def {
        qualname: name.clone(),
        name,
        kind: DefKind::Class,
        region_start: 1,
        def_line: 1,
        end_line: lines(src),
        ..Def::default()
    }
}

/// The components the template uses: `(path, byte)` of each start tag whose
/// name is a component's (a capital first letter, or in Vue a `-` in a
/// lower-case name), outside the scripts, styles and comments.
fn template_tags(kind: Kind, src: &[u8]) -> Vec<(Vec<String>, usize)> {
    let mut skip = regions(kind, src)
        .into_iter()
        .map(|r| match r {
            Region::Script(a, b, _) | Region::Opaque(a, b) => (a, b),
        })
        .collect::<Vec<_>>();
    skip.sort();
    let mut out = Vec::new();
    let mut s = 0;
    let mut at = 0;
    while let Some(lt) = find(src, at, b"<") {
        while s < skip.len() && skip[s].1 <= lt {
            s += 1;
        }
        if s < skip.len() && skip[s].0 <= lt {
            at = skip[s].1.max(lt + 1);
            continue;
        }
        let from = lt + 1;
        let mut to = from;
        while to < src.len()
            && (src[to].is_ascii_alphanumeric() || matches!(src[to], b'-' | b'_' | b'.' | b':'))
        {
            to += 1;
        }
        at = to.max(from);
        if to == from || !src[from].is_ascii_alphabetic() {
            continue;
        }
        let name = String::from_utf8_lossy(&src[from..to]).into_owned();
        if name.contains(':') {
            continue; // `<svelte:head>`, `<svelte:self>`: the framework's own
        }
        let path: Vec<String> = if name.starts_with(|c: char| c.is_ascii_uppercase()) {
            name.split('.').map(str::to_string).collect()
        } else if kind == Kind::Vue && name.contains('-') && !name.contains('.') {
            vec![pascal(&name)]
        } else {
            continue;
        };
        if path.iter().all(|p| !p.is_empty()) {
            out.push((path, lt));
        }
    }
    out
}

/// What reading a component adds to the facts of its script: its definition
/// (spanning the file), its default export and a reference from it to each
/// component of the template its script imports.
pub fn add_facts(kind: Kind, rel: &str, src: &[u8], facts: &mut FileFacts) {
    let def = definition(rel, src);
    let name = def.name.clone();
    let at = facts.defs.len();
    facts.defs.push(def);
    if !facts.exports.iter().any(|(_, exported)| exported == "default") {
        facts.exports.push((name, "default".to_string()));
    }
    let imported: std::collections::HashSet<&str> = facts
        .imports
        .iter()
        .flat_map(|i| {
            i.names
                .iter()
                .map(|(n, alias)| alias.as_deref().unwrap_or(n.as_str()))
                .chain(i.alias.as_deref())
        })
        .collect();
    let mut refs = Vec::new();
    for (path, byte) in template_tags(kind, src) {
        if !imported.contains(path[0].as_str()) {
            continue;
        }
        refs.push(RefFact {
            line: line_at(src, byte),
            kind: RefKind::Call,
            path,
            context: TEMPLATE,
            from_def: Some(at),
            byte,
            ..RefFact::default()
        });
    }
    facts.refs.extend(refs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vue_file_keeps_its_scripts_and_blanks_the_rest() {
        let src = b"<template>\n  <user-card :id=\"1\" />\n</template>\n<script setup lang=\"ts\">\nimport UserCard from './UserCard.vue'\n</script>\n<style>\n.a { b: c }\n</style>\n";
        let out = blank(Kind::Vue, src);
        assert_eq!(out.len(), src.len());
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().nth(4).unwrap(), "import UserCard from './UserCard.vue'");
        assert!(text.lines().nth(1).unwrap().trim().is_empty());
        assert_eq!(text.lines().count(), src.iter().filter(|b| **b == b'\n').count());
        assert_eq!(script_lang(Kind::Vue, src), Lang::TypeScript);
        let tags = template_tags(Kind::Vue, src);
        assert_eq!(tags, vec![(vec!["UserCard".to_string()], 13)]);
    }

    #[test]
    fn astro_front_matter_is_typescript_and_json_scripts_are_not_read() {
        let src = b"---\nimport Card from '../components/Card.astro';\nconst x: number = 1;\n---\n<Card title=\"a\" />\n<script type=\"application/ld+json\">{\"a\": 1}</script>\n";
        let text = String::from_utf8(blank(Kind::Astro, src)).unwrap();
        assert!(text.contains("import Card from"));
        assert!(!text.contains("\"a\": 1"));
        assert_eq!(script_lang(Kind::Astro, src), Lang::TypeScript);
        assert_eq!(template_tags(Kind::Astro, src)[0].0, vec!["Card".to_string()]);
    }

    #[test]
    fn a_tag_inside_a_comment_or_a_script_is_no_component() {
        let src = b"<script>\nconst s = '<Fake />';\n</script>\n<!-- <Hidden /> -->\n<Shown />\n";
        let tags: Vec<String> =
            template_tags(Kind::Svelte, src).into_iter().map(|(p, _)| p.join(".")).collect();
        assert_eq!(tags, vec!["Shown"]);
        assert_eq!(script_lang(Kind::Svelte, src), Lang::JavaScript);
    }

    #[test]
    fn a_component_is_named_after_its_file() {
        assert_eq!(component_name("src/components/user-card.vue"), "UserCard");
        assert_eq!(component_name("src/routes/+page.svelte"), "Page");
        assert_eq!(component_name("pages/[slug].astro"), "Slug");
        assert_eq!(component_name("UserCard.vue"), "UserCard");
        assert_eq!(component_name("404.astro"), "Component404");
    }
}
