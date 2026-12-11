//! The kernel of graphlore's built-in code search (`src/graphlore/search.py`):
//! its tokenizer and its BM25F loop, ported so that both give the same terms
//! and bit-identical scores. The contract is `tests/fixtures/search_golden.json`
//! (`KERNEL_ABI`), which `tests/search_kernel.rs` here and graphlore's
//! `test_builtin_search_kernel_matches_the_golden_contract` hold both to; a
//! change to `_PyKernel`, `_word_terms`, `_stem`, `_WORD` or `_PART` is a change
//! here too.
//!
//! Every logarithm is computed by the Python caller (each term's idf), so the
//! loop is additions, multiplications and divisions in the order Python does
//! them; Rust never fuses a multiply and an add on its own.

use std::collections::HashMap;

use crate::search_digits::DIGIT_RANGES;

/// The version of the contract: the shape of `tokenize` and `bm25f` and the
/// rules behind them. graphlore uses the kernel only when it expects this one.
pub const KERNEL_ABI: u32 = 1;

/// `_WORD`: `[A-Za-z0-9_$\u0080-\U0010ffff]`.
fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$' || c as u32 >= 0x80
}

/// The "lower case" class of `_PART`: `[a-z\u0080-\U0010ffff]` (a non-ASCII
/// letter counts as lower case).
fn is_lower_class(c: char) -> bool {
    c.is_ascii_lowercase() || c as u32 >= 0x80
}

/// `str.isdigit`: non-empty and every character a digit (ASCII, or one of
/// Python's other digits).
fn is_digits(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| {
            c.is_ascii_digit() || {
                let u = c as u32;
                u >= 0x80
                    && DIGIT_RANGES
                        .binary_search_by(|&(lo, hi)| {
                            if hi < u {
                                std::cmp::Ordering::Less
                            } else if lo > u {
                                std::cmp::Ordering::Greater
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        })
                        .is_ok()
            }
        })
}

/// `_PART.findall(word)`: camel humps, acronyms and digit runs, in order.
/// The pattern is `[A-Z]+(?![a-z…])|[A-Z]?[a-z…]+|[0-9]+`, tried in that
/// order at each position; a position nothing matches at (`_`, `$`) is
/// skipped. The look-ahead of the first alternative backtracks: a run of
/// capitals followed by a lower-case character gives up its last capital
/// (`HTTPServer` is `HTTP`, `Server`).
fn parts(word: &[char]) -> Vec<&[char]> {
    let mut out = Vec::new();
    let mut i = 0;
    let n = word.len();
    while i < n {
        let c = word[i];
        if c.is_ascii_uppercase() {
            let mut j = i;
            while j < n && word[j].is_ascii_uppercase() {
                j += 1;
            }
            let run = j - i;
            if j == n || !is_lower_class(word[j]) {
                out.push(&word[i..j]);
                i = j;
                continue;
            }
            if run >= 2 {
                // the capital before the lower-case letter starts the next hump
                out.push(&word[i..j - 1]);
                i = j - 1;
                continue;
            }
            // one capital, then lower case: the second alternative
            let mut k = i + 1;
            while k < n && is_lower_class(word[k]) {
                k += 1;
            }
            out.push(&word[i..k]);
            i = k;
        } else if is_lower_class(c) {
            let mut k = i;
            while k < n && is_lower_class(word[k]) {
                k += 1;
            }
            out.push(&word[i..k]);
            i = k;
        } else if c.is_ascii_digit() {
            let mut k = i;
            while k < n && word[k].is_ascii_digit() {
                k += 1;
            }
            out.push(&word[i..k]);
            i = k;
        } else {
            i += 1;
        }
    }
    out
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// `_stem`: plurals, -ing, -ed, a trailing -e. Lengths count characters, as
/// Python's do; every suffix is ASCII, so it is cut by its bytes.
pub fn stem(word: &str) -> String {
    let mut w = word.to_string();
    let len = char_len(&w);
    if len > 4 && (w.ends_with("ies") || w.ends_with("ied")) {
        w.truncate(w.len() - 3);
        w.push('y');
    } else if len > 4 && w.ends_with("sses") {
        w.truncate(w.len() - 2);
    } else if len > 3
        && w.ends_with('s')
        && !(w.ends_with("ss") || w.ends_with("us") || w.ends_with("is"))
    {
        w.truncate(w.len() - 1);
    }
    let len = char_len(&w);
    if len > 5 && w.ends_with("ing") {
        w.truncate(w.len() - 3);
    } else if len > 4 && w.ends_with("ed") {
        w.truncate(w.len() - 2);
    }
    if char_len(&w) > 3 && w.ends_with('e') {
        w.truncate(w.len() - 1);
    }
    w
}

/// `_word_terms`: the terms of one identifier-like word, its whole folded
/// form when it has several parts and each part of two characters or more,
/// stemmed; a term made only of digits is none.
pub fn word_terms(word: &[char], out: &mut Vec<String>) {
    let parts: Vec<String> =
        parts(word).into_iter().map(|p| p.iter().collect::<String>().to_lowercase()).collect();
    if parts.len() == 1 {
        let p = &parts[0];
        if char_len(p) >= 2 && !is_digits(p) {
            out.push(stem(p));
        }
    } else if !parts.is_empty() {
        let whole: String = parts.concat();
        if !is_digits(&whole) {
            out.push(whole.clone());
        }
        for p in &parts {
            if char_len(p) >= 2 && !is_digits(p) {
                let t = stem(p);
                if t != whole {
                    out.push(t);
                }
            }
        }
    }
}

/// `_PyKernel.tokenize`: the terms of every word of `text`, in order.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word: Vec<char> = Vec::new();
    for c in text.chars() {
        if is_word_char(c) {
            word.push(c);
        } else if !word.is_empty() {
            word_terms(&word, &mut out);
            word.clear();
        }
    }
    if !word.is_empty() {
        word_terms(&word, &mut out);
    }
    out
}

/// The BM25F parameters, in `search.py`'s order: `k1`, the weights of name,
/// path and body, then their length normalisations.
#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub k1: f64,
    pub weights: [f64; 3],
    pub b: [f64; 3],
}

impl Params {
    pub fn from_slice(p: &[f64]) -> Option<Self> {
        match p {
            [k1, wn, wp, wb, bn, bp, bb] => {
                Some(Params { k1: *k1, weights: [*wn, *wp, *wb], b: [*bn, *bp, *bb] })
            }
            _ => None,
        }
    }
}

/// One term's contribution to one chunk: `_PyKernel.bm25f`'s inner loop,
/// operation for operation. `tf` and `len` are the term's counts and the
/// chunk's lengths in name, path and body.
pub fn term_score(idf: f64, tf: [i64; 3], len: [i64; 3], avg: [f64; 3], p: &Params) -> f64 {
    let mut tfw = 0.0_f64;
    for f in 0..3 {
        if tf[f] != 0 {
            tfw += p.weights[f] * tf[f] as f64 / (1.0 - p.b[f] + p.b[f] * len[f] as f64 / avg[f]);
        }
    }
    idf * tfw / (p.k1 + tfw)
}

/// One term's postings: `(chunk, (tf_name, tf_path, tf_body))`.
pub type Postings = Vec<(i64, [i64; 3])>;

/// `_PyKernel.bm25f` over plain values: for each term in the order given, its
/// idf and postings `(chunk, tf)`; `lengths` gives a chunk's lengths. Returns
/// `(chunk, score, terms matched)` in the order a chunk was first seen, the
/// score summed over the terms in their order.
pub fn bm25f<L>(
    terms: &[(f64, Postings)],
    mut lengths: L,
    avg: [f64; 3],
    p: &Params,
) -> Vec<(i64, f64, u32)>
where
    L: FnMut(i64) -> [i64; 3],
{
    let mut at: HashMap<i64, usize> = HashMap::new();
    let mut out: Vec<(i64, f64, u32)> = Vec::new();
    for (idf, postings) in terms {
        for &(cid, tf) in postings {
            let s = term_score(*idf, tf, lengths(cid), avg, p);
            match at.get(&cid) {
                Some(&i) => {
                    out[i].1 += s;
                    out[i].2 += 1;
                }
                None => {
                    at.insert(cid, out.len());
                    out.push((cid, s, 1));
                }
            }
        }
    }
    out
}

/// One chunk's terms as `search.py`'s `_tf_fields` counts them: per term, how
/// often it occurs in the name, the path and the body, in the order a term is
/// first met (name, then path, then body; Python's order is a set's, which no
/// reader depends on); and the three lengths.
pub type Fields = (Vec<(String, [u32; 3])>, [u32; 3]);

fn chunk_fields(name: &[String], path: &[String], body: &[String]) -> Fields {
    let mut at: HashMap<&str, usize, foldhash::fast::RandomState> = HashMap::default();
    let mut out: Vec<(String, [u32; 3])> = Vec::new();
    for (field, terms) in [name, path, body].into_iter().enumerate() {
        for t in terms {
            match at.get(t.as_str()) {
                Some(&i) => out[i].1[field] += 1,
                None => {
                    at.insert(t.as_str(), out.len());
                    let mut tf = [0; 3];
                    tf[field] = 1;
                    out.push((t.clone(), tf));
                }
            }
        }
    }
    (out, [name.len() as u32, path.len() as u32, body.len() as u32])
}

/// `CodeIndex._add`'s terms of one file's chunks, `(qualname, text)` each:
/// their `Fields`, the path `rel` tokenized once for all of them.
pub fn file_fields(rel: &str, chunks: &[(String, String)]) -> Vec<Fields> {
    let path = tokenize(rel);
    chunks
        .iter()
        .map(|(name, body)| chunk_fields(&tokenize(name), &path, &tokenize(body)))
        .collect()
}

/// `_WINDOW_LINES` and `_GAP_MIN_LINES` of `search.py`: a window's length, and
/// how many non-blank lines a run of module-level code needs to be a chunk.
pub const WINDOW_LINES: u32 = 40;
pub const GAP_MIN_LINES: usize = 3;

/// A chunk's kind, `Chunk.kind` in `search.py`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkKind {
    Definition,
    Module,
    Window,
}

impl ChunkKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChunkKind::Definition => "definition",
            ChunkKind::Module => "module",
            ChunkKind::Window => "window",
        }
    }
}

/// One chunk of a file as `_chunk_file` cuts it: its lines (the whole
/// definition), the definition's line and qualified name, its kind, and the
/// text indexed for it (a container's own lines only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChunk {
    pub start: u32,
    pub end: u32,
    pub def_line: u32,
    pub qualname: String,
    pub kind: ChunkKind,
    pub text: String,
}

/// `str.splitlines()`: lines without their ends, cut at `\n`, `\r`, `\r\n`,
/// `\x0b`, `\x0c`, `\x1c` to `\x1e`, `\x85`, U+2028 and U+2029; a last end
/// adds no empty line.
pub fn split_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let end = match c {
            '\r' => {
                if let Some(&(_, '\n')) = it.peek() {
                    it.next();
                    i + 2
                } else {
                    i + 1
                }
            }
            '\n' | '\u{0b}' | '\u{0c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}'
            | '\u{2029}' => i + c.len_utf8(),
            _ => continue,
        };
        out.push(&text[start..i]);
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// `ln.strip()` is not empty: a character `str.isspace` does not take.
fn has_text(line: &str) -> bool {
    line.chars().any(|c| !crate::mentions::is_space(c))
}

/// `_windows`: lines `lo..=hi` (1-based) cut every `WINDOW_LINES` lines, a
/// window kept when it has a non-blank line (`module`: `GAP_MIN_LINES`).
fn windows(lines: &[&str], lo: u32, hi: u32, kind: ChunkKind, out: &mut Vec<FileChunk>) {
    let need = if kind == ChunkKind::Window { 1 } else { GAP_MIN_LINES };
    let mut start = lo;
    while start <= hi {
        let end = hi.min(start + WINDOW_LINES - 1);
        let body = &lines[(start - 1) as usize..end as usize];
        if body.iter().filter(|l| has_text(l)).count() >= need {
            out.push(FileChunk {
                start,
                end,
                def_line: 0,
                qualname: String::new(),
                kind,
                text: body.join("\n"),
            });
        }
        start = end + 1;
    }
}

/// `search.py`'s `_chunk_file`: the chunks of a file from its bytes and the
/// spans graphlore gives for it, `(region_start, end, def_line, qualname)`;
/// and whether the spans were used (false: the file was cut into windows).
/// The bytes are decoded as `decode("utf-8", "replace")` does.
pub fn chunk_file(src: &[u8], spans: &[(u32, u32, u32, String)]) -> (Vec<FileChunk>, bool) {
    let text = String::from_utf8_lossy(src);
    let lines = split_lines(&text);
    let n = lines.len() as u32;
    let mut out = Vec::new();
    if n == 0 {
        return (out, false);
    }
    let mut order: Vec<(u32, u32, u32, &str)> = spans
        .iter()
        .filter(|(rs, end, _, _)| 1 <= *rs && *rs <= n && rs <= end)
        .map(|(rs, end, dl, q)| (*rs, (*end).min(n), *dl, q.as_str()))
        .collect();
    if order.is_empty() {
        windows(&lines, 1, n, ChunkKind::Window, &mut out);
        return (out, false);
    }
    // sorted(set(spans), key=(start, -end, def_line, qualname))
    order.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)).then(a.3.cmp(b.3)));
    order.dedup();
    let mut children: Vec<Vec<(u32, u32)>> = vec![Vec::new(); order.len()];
    let mut top: Vec<(u32, u32)> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (i, &(rs, end, _, _)) in order.iter().enumerate() {
        while let Some(&last) = stack.last() {
            if order[last].1 < rs {
                stack.pop();
            } else {
                break;
            }
        }
        match stack.last() {
            Some(&last) if order[last].1 >= end => children[last].push((rs, end)),
            _ => top.push((rs, end)),
        }
        stack.push(i);
    }
    for (i, &(rs, end, dl, qual)) in order.iter().enumerate() {
        let mut kids = std::mem::take(&mut children[i]);
        kids.sort_unstable();
        let mut own: Vec<&str> = Vec::new();
        let mut cur = rs;
        for (crs, cend) in kids {
            if crs > cur {
                own.extend(&lines[(cur - 1) as usize..(crs - 1) as usize]);
            }
            cur = cur.max(cend + 1);
        }
        if cur <= end {
            own.extend(&lines[(cur - 1) as usize..end as usize]);
        }
        out.push(FileChunk {
            start: rs,
            end,
            def_line: dl,
            qualname: qual.to_string(),
            kind: ChunkKind::Definition,
            text: own.join("\n"),
        });
    }
    // module-level code between the top-level definitions
    let mut covered = vec![false; n as usize + 2];
    for (rs, end) in top {
        for ln in rs..=end {
            covered[ln as usize] = true;
        }
    }
    let mut ln = 1;
    while ln <= n {
        if covered[ln as usize] {
            ln += 1;
            continue;
        }
        let run = ln;
        while ln <= n && !covered[ln as usize] {
            ln += 1;
        }
        windows(&lines, run, ln - 1, ChunkKind::Module, &mut out);
    }
    (out, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_follow_the_python_pattern() {
        let p = |s: &str| -> Vec<String> {
            let w: Vec<char> = s.chars().collect();
            parts(&w).into_iter().map(|x| x.iter().collect()).collect()
        };
        assert_eq!(p("HTTPServer"), ["HTTP", "Server"]);
        assert_eq!(p("parseJSON2Response"), ["parse", "JSON", "2", "Response"]);
        assert_eq!(p("__init__"), ["init"]);
        assert_eq!(p("ABC"), ["ABC"]);
        assert_eq!(p("Äpfel"), ["Äpfel"]); // `Ä` is of the lower-case class
        assert_eq!(p("XMLHttpRequest"), ["XML", "Http", "Request"]);
    }

    #[test]
    fn lines_split_as_python_does() {
        assert_eq!(split_lines("a\r\nb\rc\nd\u{2028}e\u{0c}f\n"), ["a", "b", "c", "d", "e", "f"]);
        assert_eq!(split_lines(""), Vec::<&str>::new());
        assert_eq!(split_lines("\n\n"), ["", ""]);
        assert_eq!(split_lines("x\u{1f}y"), ["x\u{1f}y"]); // U+001F ends no line
    }

    #[test]
    fn digits_are_python_s() {
        assert!(is_digits("42") && is_digits("²³") && is_digits("٣"));
        assert!(!is_digits("") && !is_digits("x2") && !is_digits("½"));
    }
}
