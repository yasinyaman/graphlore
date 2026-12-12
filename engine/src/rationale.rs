//! Comments that state a reason, and the decision records code cites.
//!
//! A comment whose text starts with a marker (`NOTE:`, `WHY:`, `HACK:`,
//! `IMPORTANT:`, `RATIONALE:`, `TODO:`, `FIXME:`; `TODO(name):` too), case
//! as written, right after the comment's opener, is a note: a node of
//! `type: "rationale"` with a `rationale_for` edge to the definition it is
//! written right above (the comments under it and the definition's
//! decorators between them), else to the innermost definition whose span
//! holds it, else to its file. A line comment's note goes on
//! over the line comments right under it, a block comment's over the block's
//! next lines, until an empty line or another marker. Its label is the first
//! 80 characters, cut at a word, with what looks like a secret replaced
//! (`redact`); `text` is the whole note (400 characters at most) when the
//! label is cut.
//!
//! `ADR-12`, `ADR 0012`, `RFC 7231` written in any comment (or a Python
//! docstring) is a citation: a `cites` edge from the definition that holds it
//! (else the file) to the one document of the project that is that record (a
//! file under an `adr/`, `decisions/` or `rfcs/` directory, or named
//! `adr-…` / `rfc-…`, whose name starts with the number, or whose first
//! heading names it). A number no document, or several, answers names
//! nothing and is counted.
//!
//! Comments are read from the tree, after parsing, in every language: each
//! grammar has comment nodes. What a language opens a comment with is a table
//! (`openers`). Both relations are derived: community detection does not
//! weigh them, and no tool walks them as a dependency.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tree_sitter::Node;

use crate::facts::FileFacts;
use crate::graph::assemble::{link as edge, Assembled};
use crate::lang::Lang;
use crate::parse::Kinds;

pub const RELATION: &str = "rationale_for";
pub const CITES: &str = "cites";
/// The markers a note starts with, as written.
pub const MARKERS: &[&str] = &["NOTE", "WHY", "HACK", "IMPORTANT", "RATIONALE", "TODO", "FIXME"];
const LABEL_CHARS: usize = 80;
const TEXT_CHARS: usize = 400;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub line: u32,
    pub end_line: u32,
    pub marker: String,
    /// What follows the marker, the note's lines joined, secrets replaced.
    pub text: String,
    /// The first line after the note and the comments right under it, when
    /// the note opens its line: what it is written above (0: none).
    #[serde(default)]
    pub above: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Citation {
    pub line: u32,
    /// `ADR` or `RFC`.
    pub series: String,
    pub number: u32,
    /// What the comment that cites it is written above, as `Note::above`.
    #[serde(default)]
    pub above: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RationaleReport {
    pub notes: usize,
    pub by_marker: BTreeMap<String, usize>,
    pub citations: usize,
    pub cited: usize,
    /// Citations no document of the project is the record of.
    pub not_found: usize,
    /// Citations several documents answer.
    pub ambiguous: usize,
}

/// What opens a comment's line in a language, longest first: one is taken
/// off each line of a comment. `*` is a block comment's continuation.
fn openers(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::Python => &["#"],
        Lang::Ruby => &["=begin", "=end", "#"],
        Lang::Php => &["/**", "/*", "//", "#", "*"],
        _ => &["///", "//!", "//", "/**", "/*!", "/*", "*"],
    }
}

fn citation_pattern() -> &'static Regex {
    static P: OnceLock<Regex> = OnceLock::new();
    P.get_or_init(|| Regex::new(r"\b(ADR|RFC)[-_ ]?#?0*([0-9]{1,5})\b").unwrap())
}

/// The shapes of a secret a label never carries: `(pattern, keep the
/// first group)`.
fn secret_patterns() -> &'static [(Regex, bool)] {
    static P: OnceLock<Vec<(Regex, bool)>> = OnceLock::new();
    P.get_or_init(|| {
        [
            // `password = hunter2`, `api_key: abc`: the name stays
            (
                r"(?i)\b((?:password|passwd|pwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|client[_-]?secret)\s*[:=]\s*)\S+",
                true,
            ),
            (r"-----BEGIN [A-Z ]*PRIVATE KEY-----", false),
            (r"\bAKIA[0-9A-Z]{16}\b", false),
            (r"\bgh[pousr]_[A-Za-z0-9]{20,}", false),
            (r"\bgithub_pat_[A-Za-z0-9_]{20,}", false),
            (r"\bsk-[A-Za-z0-9_-]{20,}", false),
            (r"\bxox[abprs]-[A-Za-z0-9-]{10,}", false),
            (r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{5,}", false),
            (r"\b[0-9a-fA-F]{32,}\b", false),
        ]
        .into_iter()
        .map(|(p, keep)| (Regex::new(p).unwrap(), keep))
        .collect()
    })
}

/// `text` with what looks like a secret replaced by `[redacted]`: a name
/// followed by its value, a key of a known shape, a long hex run, and a
/// run of 40 or more base64 characters with a digit, a capital and a small
/// letter in it.
pub fn redact(text: &str) -> String {
    let mut out = text.to_string();
    for (re, keep) in secret_patterns() {
        out = re
            .replace_all(&out, |c: &regex::Captures| {
                if *keep {
                    format!("{}[redacted]", &c[1])
                } else {
                    "[redacted]".to_string()
                }
            })
            .into_owned();
    }
    // a long base64 run (no `/`: a path or a URL is not one)
    static B64: OnceLock<Regex> = OnceLock::new();
    let b64 = B64.get_or_init(|| Regex::new(r"[A-Za-z0-9+_-]{40,}={0,2}").unwrap());
    b64.replace_all(&out, |c: &regex::Captures| {
        let s = &c[0];
        let mixed = s.bytes().any(|b| b.is_ascii_digit())
            && s.bytes().any(|b| b.is_ascii_uppercase())
            && s.bytes().any(|b| b.is_ascii_lowercase());
        if mixed {
            "[redacted]".to_string()
        } else {
            s.to_string()
        }
    })
    .into_owned()
}

/// The first `max` characters, cut at a word, `…` when cut.
pub fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    let at = head.rfind(char::is_whitespace).filter(|&i| i > max / 2).unwrap_or(head.len());
    format!("{}…", head[..at].trim_end())
}

/// The marker a line starts with and the text after it.
fn marked(text: &str) -> Option<(&'static str, &str)> {
    for m in MARKERS {
        let Some(rest) = text.strip_prefix(m) else { continue };
        if let Some(r) = rest.strip_prefix(':') {
            return Some((m, r.trim()));
        }
        // `TODO(alice): …`
        if rest.starts_with('(') {
            if let Some(close) = rest.find("):") {
                if !rest[1..close].contains(['(', ')']) {
                    return Some((m, rest[close + 2..].trim()));
                }
            }
        }
    }
    None
}

/// A comment's line without what opens or closes it.
fn bare_line(line: &str, openers: &[&str]) -> String {
    let t = line.trim_end_matches('\r').trim();
    let mut t = t.strip_suffix("*/").unwrap_or(t).trim_end();
    if let Some(o) = openers.iter().find(|o| t.starts_with(**o)) {
        t = &t[o.len()..];
    }
    t.trim().to_string()
}

/// Whether the source can hold a note or a citation at all: most files
/// have neither, and the tree is not walked for them.
fn worth_reading(src: &[u8]) -> bool {
    let has = |w: &[u8]| src.windows(w.len()).any(|x| x == w);
    has(b"ADR") || has(b"RFC") || MARKERS.iter().any(|m| has(m.as_bytes()))
}

struct Comment {
    line: u32,
    text: String,
    block: bool,
    /// Nothing but blanks before it on its line.
    opens_line: bool,
}

/// The notes and citations of one parsed file.
pub fn read(lang: Lang, root: Node, src: &[u8], facts: &mut FileFacts) {
    if !worth_reading(src) {
        return;
    }
    let mut comments: Vec<Comment> = Vec::new();
    let mut docstrings: Vec<(u32, String)> = Vec::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let kind = n.kind_str();
        if kind.contains("comment") {
            let text = String::from_utf8_lossy(&src[n.start_byte()..n.end_byte()]).into_owned();
            let block = n.start_position().row != n.end_position().row
                || text.trim_start().starts_with("/*")
                || text.trim_start().starts_with("=begin");
            let start = n.start_byte();
            let line_start = src[..start].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
            let opens_line = src[line_start..start].iter().all(|b| b.is_ascii_whitespace());
            let line = n.start_position().row as u32 + 1;
            comments.push(Comment { line, text, block, opens_line });
            continue;
        }
        // (a Python docstring: the first statement of a module, class or
        // function, a string alone)
        if lang == Lang::Python && matches!(kind, "module" | "block") {
            if let Some(first) = n.named_child(0) {
                if first.kind_str() == "expression_statement" && first.named_child_count() == 1 {
                    if let Some(s) = first.named_child(0).filter(|s| s.kind_str() == "string") {
                        docstrings.push((
                            s.start_position().row as u32 + 1,
                            String::from_utf8_lossy(&src[s.start_byte()..s.end_byte()])
                                .into_owned(),
                        ));
                    }
                }
            }
        }
        let mut cursor = n.walk();
        let kids: Vec<Node> = n.children(&mut cursor).collect();
        stack.extend(kids.into_iter().rev());
    }
    comments.sort_by_key(|c| c.line);
    // the comments' lines: (line, text, comment, of a line comment)
    let ops = openers(lang);
    let mut lines: Vec<(u32, String, usize, bool)> = Vec::new();
    for (k, c) in comments.iter().enumerate() {
        for (j, l) in c.text.split('\n').enumerate() {
            lines.push((c.line + j as u32, bare_line(l, ops), k, !c.block));
        }
    }
    let comment_lines: BTreeSet<u32> = lines.iter().map(|l| l.0).collect();
    // the first line after `end` and the comments right under it, for a
    // comment that opens its line
    let above_of = |c: &Comment, end: u32| {
        if !c.opens_line {
            return 0;
        }
        let mut next = end + 1;
        while comment_lines.contains(&next) {
            next += 1;
        }
        next
    };
    let mut i = 0;
    while i < lines.len() {
        let Some((marker, rest)) = marked(&lines[i].1) else {
            i += 1;
            continue;
        };
        let mut text = rest.to_string();
        let mut end = lines[i].0;
        let mut j = i + 1;
        while j < lines.len() {
            let (line, ref t, k, line_comment) = lines[j];
            let together = k == lines[i].2 || (line_comment && lines[i].3);
            if line != end + 1 || t.is_empty() || marked(t).is_some() || !together {
                break;
            }
            text.push(' ');
            text.push_str(t);
            end = line;
            j += 1;
        }
        let text = cut(&redact(&text), TEXT_CHARS);
        let above = above_of(&comments[lines[i].2], end);
        let line = lines[i].0;
        facts.notes.push(Note { line, end_line: end, marker: marker.to_string(), text, above });
        i = j;
    }
    let mut seen: BTreeSet<(u32, String, u32)> = BTreeSet::new();
    let texts = comments.iter().map(|c| {
        let end = c.line + c.text.matches('\n').count() as u32;
        (c.line, c.text.as_str(), above_of(c, end))
    });
    let docstrings = docstrings.iter().map(|(l, t)| (*l, t.as_str(), 0));
    for (line, text, above) in texts.chain(docstrings) {
        for m in citation_pattern().captures_iter(text) {
            let whole = m.get(0).unwrap();
            let at = line + text[..whole.start()].matches('\n').count() as u32;
            let Ok(number) = m[2].parse::<u32>() else { continue };
            if seen.insert((at, m[1].to_string(), number)) {
                let series = m[1].to_string();
                facts.citations.push(Citation { line: at, series, number, above });
            }
        }
    }
}

/// The record a document is, from its path: `docs/adr/0012-use-x.md` is
/// ADR 12, `rfcs/0042-y.md` RFC 42, `adr-7.md` ADR 7.
fn record_of_path(path: &str) -> Option<(&'static str, u32)> {
    let low = path.to_ascii_lowercase();
    let mut parts: Vec<&str> = low.split('/').collect();
    let base = parts.pop()?;
    let stem = base.split('.').next().unwrap_or(base);
    let in_dir = |names: &[&str]| parts.iter().any(|p| names.contains(p));
    let number = |s: &str| -> Option<u32> {
        let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
        (!digits.is_empty()).then(|| digits.parse().ok()).flatten()
    };
    for (series, prefix, dirs) in [
        (
            "ADR",
            "adr",
            &["adr", "adrs", "decisions", "decision-records", "architecture-decisions"][..],
        ),
        ("RFC", "rfc", &["rfc", "rfcs"][..]),
    ] {
        if let Some(rest) = stem.strip_prefix(prefix) {
            let rest = rest.trim_start_matches(['-', '_', ' ']);
            if let Some(n) = number(rest) {
                return Some((series, n));
            }
        }
        if in_dir(dirs) {
            if let Some(n) = number(stem) {
                return Some((series, n));
            }
        }
    }
    None
}

/// The record a document's first heading names (`ADR 12: Use X`).
fn record_of_heading(text: &str) -> Option<(String, u32)> {
    let m = citation_pattern().captures(text)?;
    Some((m[1].to_string(), m[2].parse().ok()?))
}

/// The definition a comment is written for: the one it is written above,
/// else the innermost one that holds it (else none: its file).
fn written_for(f: &FileFacts, ids: &[Option<String>], above: u32, line: u32) -> Option<String> {
    (above > 0).then(|| starting(f, ids, above)).flatten().or_else(|| holder(f, ids, line))
}

/// The innermost definition with a node whose span holds `line`.
fn holder(f: &FileFacts, ids: &[Option<String>], line: u32) -> Option<String> {
    innermost(f, ids, |d| d.region_start <= line && line <= d.end_line)
}

/// The innermost definition with a node that starts on `line` (its
/// decorators or attributes, up to the line that names it).
fn starting(f: &FileFacts, ids: &[Option<String>], line: u32) -> Option<String> {
    innermost(f, ids, |d| d.region_start <= line && line <= d.def_line)
}

fn innermost(
    f: &FileFacts,
    ids: &[Option<String>],
    keep: impl Fn(&crate::facts::Def) -> bool,
) -> Option<String> {
    f.defs
        .iter()
        .enumerate()
        .filter(|(_, d)| keep(d))
        .filter_map(|(di, d)| ids.get(di).cloned().flatten().map(|id| (d, id)))
        .min_by_key(|(d, _)| (d.end_line - d.region_start, std::cmp::Reverse(d.region_start)))
        .map(|(_, id)| id)
}

/// The notes' nodes and their `rationale_for` edges, and the `cites` edges.
pub fn link(files: &[FileFacts], asm: &mut Assembled) -> (Vec<Value>, Vec<Value>, RationaleReport) {
    let mut report = RationaleReport::default();
    let mut nodes = Vec::new();
    let mut links = Vec::new();
    // the records the project's documents are
    let mut records: BTreeMap<(String, u32), BTreeSet<String>> = BTreeMap::new();
    for (fi, f) in files.iter().enumerate() {
        if !f.is_document {
            continue;
        }
        let hub = asm.hubs[fi].to_string();
        if let Some((s, n)) = record_of_path(&f.path) {
            records.entry((s.to_string(), n)).or_default().insert(hub.clone());
        }
        if let Some((s, n)) = f.headings.first().and_then(|h| record_of_heading(&h.text)) {
            records.entry((s, n)).or_default().insert(hub);
        }
    }
    for (fi, f) in files.iter().enumerate() {
        if f.notes.is_empty() && f.citations.is_empty() {
            continue;
        }
        let ids: Vec<Option<String>> = asm
            .def_ids
            .get(fi)
            .map(|v| v.iter().map(|id| id.as_deref().map(str::to_string)).collect())
            .unwrap_or_default();
        let hub = asm.hubs[fi].to_string();
        for note in &f.notes {
            let id = asm.ids.claim(format!("{hub}_note_l{}", note.line)).to_string();
            let label = if note.text.is_empty() {
                note.marker.clone()
            } else {
                cut(&note.text, LABEL_CHARS)
            };
            let location = if note.end_line > note.line {
                format!("L{}-L{}", note.line, note.end_line)
            } else {
                format!("L{}", note.line)
            };
            let mut node = json!({
                "id": id,
                "label": label,
                "norm_label": label.to_lowercase(),
                "file_type": "rationale",
                "type": "rationale",
                "kind": "rationale",
                "marker": note.marker,
                "source_file": f.path,
                "source_location": location,
                "region_start": note.line,
                "end_line": note.end_line,
            });
            // (the whole note, when the label is cut)
            if label != note.text && !note.text.is_empty() {
                node["text"] = json!(note.text);
            }
            nodes.push(node);
            let target = written_for(f, &ids, note.above, note.line).unwrap_or_else(|| hub.clone());
            let mut e = edge(&id, &target, RELATION, &f.path, note.line);
            e["context"] = json!(note.marker.to_lowercase());
            links.push(e);
            report.notes += 1;
            *report.by_marker.entry(note.marker.clone()).or_default() += 1;
        }
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
        for c in &f.citations {
            report.citations += 1;
            let found = records.get(&(c.series.clone(), c.number));
            let Some(target) = found.filter(|t| t.len() == 1).and_then(|t| t.iter().next()) else {
                if found.is_some_and(|t| t.len() > 1) {
                    report.ambiguous += 1;
                } else {
                    report.not_found += 1;
                }
                continue;
            };
            let source = written_for(f, &ids, c.above, c.line).unwrap_or_else(|| hub.clone());
            if &source == target || !seen.insert((source.clone(), target.clone())) {
                continue;
            }
            let mut e = edge(&source, target, CITES, &f.path, c.line);
            e["context"] = json!(format!("{}-{}", c.series, c.number));
            links.push(e);
            report.cited += 1;
        }
    }
    (nodes, links, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_is_read_as_written() {
        assert_eq!(marked("NOTE: the cache is warm"), Some(("NOTE", "the cache is warm")));
        assert_eq!(marked("TODO(alice): split it"), Some(("TODO", "split it")));
        assert_eq!(marked("note: lower case"), None);
        assert_eq!(marked("NOTED that"), None);
        assert_eq!(bare_line("  /// NOTE: x */", openers(Lang::Rust)), "NOTE: x");
        assert_eq!(bare_line(" * WHY: y", openers(Lang::Java)), "WHY: y");
        assert_eq!(bare_line("# HACK: z", openers(Lang::Python)), "HACK: z");
    }

    #[test]
    fn a_label_carries_no_secret() {
        assert_eq!(redact("password=hunter2 then"), "password=[redacted] then");
        assert_eq!(redact("key AKIAABCDEFGHIJKLMNOP here"), "key [redacted] here");
        assert_eq!(redact("tok ghp_abcdefghijklmnopqrstuvwxyz0123"), "tok [redacted]");
        assert_eq!(redact("sha 0123456789abcdef0123456789abcdef"), "sha [redacted]");
        assert_eq!(
            redact("blob QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVphYmNkZWZnaGlq end"),
            "blob [redacted] end"
        );
        // a path, a long word or a URL is no secret
        let plain = "see docs/architecture/decisions/0012-use-postgres-for-everything.md";
        assert_eq!(redact(plain), plain);
        assert_eq!(cut("a b c d", 5), "a b…");
    }

    #[test]
    fn a_record_is_named_by_its_path_or_its_heading() {
        assert_eq!(record_of_path("docs/adr/0012-use-x.md"), Some(("ADR", 12)));
        assert_eq!(record_of_path("adr-7.md"), Some(("ADR", 7)));
        assert_eq!(record_of_path("rfcs/0042-y.md"), Some(("RFC", 42)));
        assert_eq!(record_of_path("docs/2024-notes.md"), None);
        assert_eq!(record_of_heading("ADR 3: Use Postgres"), Some(("ADR".to_string(), 3)));
    }
}
