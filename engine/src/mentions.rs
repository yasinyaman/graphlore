//! Identifier mentions, per file: the scan of graphlore's
//! `review._file_mentions` (behind `_count_mentions`, the text half of
//! `graphlore_unreferenced`), with the same answers
//! (`tests/fixtures/mention_golden.json`).
//!
//! Python decodes a file as UTF-8 (a bad byte becomes U+FFFD) and counts two
//! patterns: `[A-Za-z_$][A-Za-z0-9_$]*`, every identifier, and
//! `\.\s*([A-Za-z_$][A-Za-z0-9_$]*)`, those written after a dot. Both are
//! ASCII but for `\s`, which in a `str` pattern is `str.isspace` (`is_space`).
//! A decoder never takes an ASCII byte into another character, so the
//! identifiers are read from the bytes, and only what follows a dot is decoded.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;
use std::path::PathBuf;

use rayon::prelude::*;

/// A file with a NUL byte in its first this many bytes is binary: not read.
pub const BINARY_PROBE: usize = 2048;

/// `(name, count)` in the order each name first occurs.
pub type Counts = Vec<(String, u32)>;

/// The names asked about, hashed for a lookup per identifier of the text.
pub type Names = HashSet<String, foldhash::fast::RandomState>;

fn ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

fn ident_part(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// Python's `str.isspace`: what `\s` matches in a `str` pattern. Not Unicode's
/// White_Space, which leaves out the four separators U+001C to U+001F.
pub(crate) fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r'
            | '\u{1c}'..='\u{1f}'
            | ' '
            | '\u{85}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

/// The byte length of the whitespace character at `at`, 0 when there is none
/// (an invalid sequence decodes to U+FFFD, which is no whitespace).
fn space_at(src: &[u8], at: usize) -> usize {
    let b = src[at];
    if b < 0x80 {
        return usize::from(is_space(char::from(b)));
    }
    let len = match b {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return 0,
    };
    match src.get(at..at + len).map(std::str::from_utf8) {
        Some(Ok(s)) if s.chars().next().is_some_and(is_space) => len,
        _ => 0,
    }
}

fn ident_end(src: &[u8], start: usize) -> usize {
    let mut end = start + 1;
    while end < src.len() && ident_part(src[end]) {
        end += 1;
    }
    end
}

/// Counts the tokens that are in `names`, keeping the order of first occurrence.
struct FileTally<'a, S> {
    names: &'a HashSet<String, S>,
    at: HashMap<&'a str, usize, foldhash::fast::RandomState>,
    out: Counts,
}

impl<'a, S: BuildHasher> FileTally<'a, S> {
    fn new(names: &'a HashSet<String, S>) -> Self {
        FileTally { names, at: HashMap::default(), out: Vec::new() }
    }

    fn add(&mut self, tok: &[u8]) {
        // an identifier is ASCII
        let Ok(tok) = std::str::from_utf8(tok) else {
            return;
        };
        let Some(name) = self.names.get(tok) else {
            return;
        };
        match self.at.get(name.as_str()) {
            Some(&i) => self.out[i].1 += 1,
            None => {
                self.at.insert(name.as_str(), self.out.len());
                self.out.push((name.clone(), 1));
            }
        }
    }
}

/// `_IDENTIFIER.findall`, the names asked about counted.
fn identifiers<S: BuildHasher>(src: &[u8], names: &HashSet<String, S>) -> Counts {
    let mut tally = FileTally::new(names);
    let mut i = 0;
    while i < src.len() {
        if ident_start(src[i]) {
            let end = ident_end(src, i);
            tally.add(&src[i..end]);
            i = end;
        } else {
            i += 1;
        }
    }
    tally.out
}

/// `_ATTRIBUTE.findall`, the names asked about counted.
fn attributes<S: BuildHasher>(src: &[u8], names: &HashSet<String, S>) -> Counts {
    let mut tally = FileTally::new(names);
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'.' {
            let mut j = i + 1;
            while j < src.len() {
                let len = space_at(src, j);
                if len == 0 {
                    break;
                }
                j += len;
            }
            if j < src.len() && ident_start(src[j]) {
                let end = ident_end(src, j);
                tally.add(&src[j..end]);
                i = end;
                continue;
            }
        }
        i += 1;
    }
    tally.out
}

/// (identifiers, those written after a dot) of one file's text that are in
/// `names`, each as `(name, count)` in the order it first occurs; None for a
/// binary file.
pub fn file_mentions<S: BuildHasher>(
    src: &[u8],
    names: &HashSet<String, S>,
) -> Option<(Counts, Counts)> {
    if src[..src.len().min(BINARY_PROBE)].contains(&0) {
        return None;
    }
    Some((identifiers(src, names), attributes(src, names)))
}

/// Per name, the files that mention it as `(index into paths, count)`, in
/// file order; the names in the order they first occur, file after file.
pub type Tally = Vec<(String, Vec<(u32, u32)>)>;

/// What `count_mentions` found: identifiers, those written after a dot, the
/// files read, and whether `max_files` stopped it.
#[derive(Debug, PartialEq, Eq)]
pub struct Mentions {
    pub identifiers: Tally,
    pub attributes: Tally,
    pub scanned: u32,
    pub capped: bool,
}

/// The names of `names` that `paths` mention, file by file, as
/// `review._count_mentions` counts them: the files are read in parallel, one
/// that cannot be read or is binary is skipped, and past `max_files` files read
/// the count stops (`capped`).
pub fn count_mentions<S: BuildHasher + Sync>(
    paths: &[PathBuf],
    names: &HashSet<String, S>,
    max_files: usize,
) -> Mentions {
    let per_file: Vec<Option<(Counts, Counts)>> = paths
        .par_iter()
        .map(|p| std::fs::read(p).ok().and_then(|src| file_mentions(&src, names)))
        .collect();
    let mut identifiers = Merge::default();
    let mut attributes = Merge::default();
    let mut scanned = 0usize;
    let mut capped = false;
    for (index, got) in per_file.into_iter().enumerate() {
        let Some((ids, attrs)) = got else {
            continue;
        };
        if scanned >= max_files {
            capped = true;
            break;
        }
        scanned += 1;
        identifiers.add(index as u32, ids);
        attributes.add(index as u32, attrs);
    }
    Mentions {
        identifiers: identifiers.out,
        attributes: attributes.out,
        scanned: scanned as u32,
        capped,
    }
}

#[derive(Default)]
struct Merge {
    at: HashMap<String, usize, foldhash::fast::RandomState>,
    out: Tally,
}

impl Merge {
    fn add(&mut self, file: u32, counts: Counts) {
        for (name, n) in counts {
            match self.at.get(&name) {
                Some(&i) => self.out[i].1.push((file, n)),
                None => {
                    self.at.insert(name.clone(), self.out.len());
                    self.out.push((name, vec![(file, n)]));
                }
            }
        }
    }
}
