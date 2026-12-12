//! The bodies of a file's functions, fingerprinted: the port of graphlore's
//! `review._treesitter_bodies` (and `spans._ts_skeleton`, `review._digest`),
//! behind `graphlore_duplication_scan`'s identical bodies. A build writes them
//! on the file's hub (`bodies`), so that the scan reads no file again.
//!
//! The fingerprint is Python's own: the SHA-1 of `repr()` of the body's
//! skeleton, a tuple of `(type,)` for a node with children and `(type, text)`
//! for a token, comments left out. Keep it in step with `review.py`:
//! `tests/fixtures/body_golden.json` holds both to the same answers.

use tree_sitter::Node;

use crate::generic::{bound_function, is_symbol, kids};
use crate::parse::{Fields, Kinds};

/// A body smaller than this many tokens says nothing when it repeats
/// (`review._BODY_MIN_TOKENS`).
pub const MIN_TOKENS: usize = 14;

/// What makes a definition node a function by its own name
/// (`review._TS_FUNCTION_HINTS`).
const FUNCTION_HINTS: &[&str] = &["function", "method", "arrow", "constructor", "func", "lambda"];

/// `review._ts_function_type`.
fn function_type(kind: &str) -> bool {
    let t = kind.to_ascii_lowercase();
    is_symbol(kind) && FUNCTION_HINTS.iter().any(|h| t.contains(h))
}

/// `(the line the function starts on, SHA-1 of its body's skeleton, the
/// body's lines)` of each function of the tree whose body has at least
/// `MIN_TOKENS` tokens. Two functions starting on one line keep the one met
/// last, as `review._treesitter_bodies`'s dictionary does.
pub fn bodies(root: Node, src: &[u8]) -> Vec<(u32, [u8; 20], u32)> {
    let mut out: Vec<(u32, [u8; 20], u32)> = Vec::new();
    // pre-order over the named nodes below the root, a node before the next
    // sibling of its parent: the order of `walk`'s recursion
    let mut stack: Vec<Node> = kids(root).into_iter().rev().collect();
    while let Some(child) = stack.pop() {
        if let Some((_, value)) = bound_function(child, src) {
            record(value, src, &mut out);
        } else if function_type(child.kind_str()) {
            record(child, src, &mut out);
        }
        stack.extend(kids(child).into_iter().rev());
    }
    // a later function on a line replaces the earlier one
    let mut seen = std::collections::HashSet::new();
    let mut kept: Vec<(u32, [u8; 20], u32)> =
        out.into_iter().rev().filter(|(line, ..)| seen.insert(*line)).collect();
    kept.sort_by_key(|(line, ..)| *line);
    kept
}

fn record(function: Node, src: &[u8], out: &mut Vec<(u32, [u8; 20], u32)>) {
    let Some(body) = function.by_field("body") else { return };
    let (text, tokens) = skeleton_repr(body, src);
    if tokens < MIN_TOKENS {
        return;
    }
    let lines = body.end_position().row as u32 - body.start_position().row as u32 + 1;
    out.push((function.start_position().row as u32 + 1, sha1(text.as_bytes()), lines));
}

/// `repr(spans._ts_skeleton(node))` and how many tokens it holds.
fn skeleton_repr(root: Node, src: &[u8]) -> (String, usize) {
    let mut parts: Vec<String> = Vec::new();
    let mut tokens = 0;
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let kind = n.kind_str();
        if kind.contains("comment") {
            continue; // comments are cosmetic in every grammar
        }
        let mut part = String::from("(");
        repr_str(kind, &mut part);
        if n.child_count() == 0 {
            part.push_str(", ");
            repr_bytes(&src[n.start_byte()..n.end_byte()], &mut part);
            tokens += 1;
        } else {
            part.push(',');
            let mut cursor = n.walk();
            let children: Vec<Node> = n.children(&mut cursor).collect();
            stack.extend(children.into_iter().rev());
        }
        part.push(')');
        parts.push(part);
    }
    let text = if parts.len() == 1 {
        format!("({},)", parts[0])
    } else {
        format!("({})", parts.join(", "))
    };
    (text, tokens)
}

/// Python's `repr()` of a `str`: single quotes unless the text has one and
/// no double quote.
fn repr_str(s: &str, out: &mut String) {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32)) => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
}

/// Python's `repr()` of `bytes`: `b'…'` by the same quoting rule, every byte
/// outside printable ASCII as `\xNN`.
fn repr_bytes(b: &[u8], out: &mut String) {
    let quote = if b.contains(&b'\'') && !b.contains(&b'"') { b'"' } else { b'\'' };
    out.push('b');
    out.push(quote as char);
    for &c in b {
        match c {
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c as char);
            }
            0x20..=0x7e => out.push(c as char),
            c => out.push_str(&format!("\\x{c:02x}")),
        }
    }
    out.push(quote as char);
}

/// SHA-1 (FIPS 180-4), what `hashlib.sha1` gives.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    let mut w = [0u32; 80];
    // `msg` is padded to a multiple of 64 bytes, so no remainder is left
    let (blocks, _) = msg.as_chunks::<64>();
    for block in blocks {
        let (words, _) = block.as_chunks::<4>();
        for (i, word) in words.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t =
                a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// The hexadecimal digits of a digest, as `hexdigest()` writes them.
pub fn hex(d: &[u8; 20]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_is_hashlib_s() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        let long = vec![b'a'; 1_000];
        assert_eq!(hex(&sha1(&long)), "291e9a6c66994949b57ba5e650361e98fc36b1ba");
    }

    #[test]
    fn repr_is_python_s() {
        let mut s = String::new();
        repr_str("'", &mut s);
        repr_str("\"", &mut s);
        repr_str("a'\"b", &mut s);
        assert_eq!(s, r#""'"'"''a\'"b'"#);
        let mut b = String::new();
        repr_bytes(b"it's \\ \x00\xff\n", &mut b);
        assert_eq!(b, r#"b"it's \\ \x00\xff\n""#);
    }
}
