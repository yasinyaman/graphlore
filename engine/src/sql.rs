//! SQL schema files: the tables and views a project's `.sql` files define,
//! joined to the code that reads and writes them.
//!
//! A statement scanner, not a grammar: DDL is where SQL's dialects differ
//! most (MySQL's table options and backquotes, T-SQL's brackets and `GO`,
//! SQLite's `WITHOUT ROWID`, Postgres's dollar quotes and partitions), and a
//! tree-sitter SQL grammar recovers from what it does not know by dropping
//! it: a MySQL dump's foreign key, a whole T-SQL table. The scanner splits a
//! file into statements (strings, quoted names, comments, dollar quotes,
//! `DELIMITER` and a `GO` line kept apart) and reads the head of each:
//!
//! - `CREATE [OR REPLACE] [UNLOGGED | VIRTUAL] TABLE [IF NOT EXISTS] name (…)`:
//!   a table, its columns (name, type, line) and its foreign keys (a column's
//!   `REFERENCES t`, a `[CONSTRAINT c] FOREIGN KEY (…) REFERENCES t`);
//!   a temporary table is no part of the schema;
//! - `CREATE [OR REPLACE | OR ALTER] [MATERIALIZED] VIEW name … AS SELECT`:
//!   a view, and the tables its query reads (`FROM` / `JOIN`, its own `WITH`
//!   names aside);
//! - `ALTER TABLE name ADD [COLUMN] …, ADD [CONSTRAINT c] FOREIGN KEY …,
//!   DROP COLUMN c, RENAME COLUMN a TO b`: applied in order, files by path
//!   (migrations are named so they sort), statements as written; a second
//!   `CREATE` of a table is its definition from then on;
//! - `CREATE INDEX … ON name`, `DROP TABLE | VIEW name`: an occurrence of the
//!   table.
//!
//! Not read: a table created by code (an ORM's migration class, Rails'
//! `schema.rb`, Prisma's schema), a `CREATE TABLE … AS SELECT`'s columns,
//! `ALTER TABLE … RENAME TO`, procedures, triggers and functions (their
//! bodies are skipped whole). A name is its last part, lower-cased: what
//! `resources.rs` makes of a table a string of SQL in code names, so
//! `"SELECT … FROM users"` reaches `public.users`; `public.`, `dbo.` and
//! `main.` are the default schemas and name the same table as no schema. A
//! name two schemas define (`audit.users`, `users`) is joined to no code use
//! and counted.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::OnceLock;

use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};

use crate::graph::assemble::{link as edge, Assembled};
use crate::graph::ids::slug;

/// The relation of a foreign key, with `context: foreign_key`.
pub const REFERENCES: &str = "references";
const DEFAULT_SCHEMAS: &[&str] = &["public", "dbo", "main"];
const TYPE_CHARS: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Column {
    pub name: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub ty: String,
    pub file: String,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Occurrence {
    pub file: String,
    pub line: u32,
    /// `create`, `alter`, `index`, `drop`.
    pub statement: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    /// As written, lower-cased, a default schema left out: `audit.users`.
    pub name: String,
    pub view: bool,
    pub file: String,
    pub line: u32,
    pub end_line: u32,
    pub columns: Vec<Column>,
    pub occurrences: Vec<Occurrence>,
    /// `(table it references, file, line)`.
    pub foreign_keys: Vec<(String, String, u32)>,
    /// A view's tables: `(table, file, line)`.
    pub reads: Vec<(String, String, u32)>,
}

impl Table {
    /// The name code uses: the last part.
    pub fn key(&self) -> &str {
        self.name.rsplit('.').next().unwrap_or(&self.name)
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SqlReport {
    pub files: usize,
    pub statements: usize,
    pub tables: usize,
    pub views: usize,
    pub columns: usize,
    pub foreign_keys: usize,
    /// Foreign keys and view reads of a table no file of the project defines.
    pub to_unknown: usize,
    /// Names several tables of different schemas share: no code use joins them.
    pub ambiguous: Vec<String>,
    /// `.sql` files with no table or view in them (data, queries).
    pub without_schema: usize,
}

/// The tables and views of the project's SQL files, by name.
#[derive(Debug, Default)]
pub struct Schema {
    pub tables: BTreeMap<String, Table>,
    pub report: SqlReport,
}

/// A statement: its text with comments blanked (strings and quoted names
/// kept), the byte it starts at in the file.
struct Statement {
    text: String,
    start: usize,
}

/// The statements of a file, split at `;` (or the `DELIMITER` set), and at
/// a line that is `GO` alone.
fn statements(src: &str) -> Vec<Statement> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut start: Option<usize> = None;
    let mut delimiter = b";".to_vec();
    let mut i = 0;
    let at_line_start = |i: usize| i == 0 || b[i - 1] == b'\n';
    let flush = |cur: &mut String, start: &mut Option<usize>, out: &mut Vec<Statement>| {
        if let Some(s) = start.take() {
            out.push(Statement { text: std::mem::take(cur), start: s });
        }
        cur.clear();
    };
    while i < b.len() {
        let c = b[i];
        // `DELIMITER //` (MySQL's client): the statements end with it until
        // the next one
        if at_line_start(i) && start.is_none() {
            let line_end = b[i..].iter().position(|&x| x == b'\n').map_or(b.len(), |p| i + p);
            let line = src[i..line_end].trim();
            let word = line.get(..10).is_some_and(|w| w.eq_ignore_ascii_case("delimiter "));
            if word && line.len() > 10 {
                delimiter = line[10..].trim().as_bytes().to_vec();
                i = line_end;
                continue;
            }
        }
        // a `GO` line ends a T-SQL batch
        if at_line_start(i) {
            let line_end = b[i..].iter().position(|&x| x == b'\n').map_or(b.len(), |p| i + p);
            if src[i..line_end].trim().eq_ignore_ascii_case("go") {
                flush(&mut cur, &mut start, &mut out);
                i = line_end;
                continue;
            }
        }
        if b[i..].starts_with(&delimiter) {
            flush(&mut cur, &mut start, &mut out);
            i += delimiter.len();
            continue;
        }
        match c {
            // a comment, blanked byte for byte (offsets stay the file's)
            b'-' if b.get(i + 1) == Some(&b'-') => {
                let end = b[i..].iter().position(|&x| x == b'\n').map_or(b.len(), |p| i + p);
                if start.is_some() {
                    cur.extend(std::iter::repeat_n(' ', end - i));
                }
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = src[i + 2..].find("*/").map_or(b.len(), |p| i + 2 + p + 2);
                if start.is_some() {
                    cur.extend(b[i..end].iter().map(|&x| if x == b'\n' { '\n' } else { ' ' }));
                }
                i = end;
            }
            b'\'' | b'"' | b'`' | b'[' => {
                let close = if c == b'[' { b']' } else { c };
                let mut j = i + 1;
                while j < b.len() {
                    if b[j] == b'\\' && c == b'\'' {
                        j += 2;
                        continue;
                    }
                    if b[j] == close {
                        // a doubled quote is one quote inside
                        if b.get(j + 1) == Some(&close) && c != b'[' {
                            j += 2;
                            continue;
                        }
                        break;
                    }
                    j += 1;
                }
                let end = (j + 1).min(b.len());
                start.get_or_insert(i);
                cur.push_str(&src[i..end]);
                i = end;
            }
            b'$' => {
                // a dollar quote, `$$` or `$tag$`: a function's body, whole
                let tag_end = b[i + 1..]
                    .iter()
                    .position(|&x| !(x.is_ascii_alphanumeric() || x == b'_'))
                    .map(|p| i + 1 + p);
                match tag_end.filter(|&e| b[e] == b'$') {
                    Some(e) => {
                        let tag = &src[i..=e];
                        let end = src[e + 1..].find(tag).map_or(b.len(), |p| e + 1 + p + tag.len());
                        start.get_or_insert(i);
                        cur.push_str(&src[i..end]);
                        i = end;
                    }
                    None => {
                        start.get_or_insert(i);
                        cur.push('$');
                        i += 1;
                    }
                }
            }
            _ => {
                if !c.is_ascii_whitespace() {
                    start.get_or_insert(i);
                }
                // (a statement's text starts at its first byte)
                if start.is_some() {
                    let ch_len = src[i..].chars().next().map_or(1, char::len_utf8);
                    cur.push_str(&src[i..i + ch_len]);
                    i += ch_len;
                } else {
                    i += 1;
                }
            }
        }
    }
    flush(&mut cur, &mut start, &mut out);
    out
}

/// A name as written: parts separated by dots, each bare or quoted.
const NAME: &str = r#"((?:"[^"]+"|`[^`]+`|\[[^\]]+\]|[A-Za-z_][\w$#@]*)(?:\s*\.\s*(?:"[^"]+"|`[^`]+`|\[[^\]]+\]|[A-Za-z_][\w$#@]*))*)"#;

fn re(cell: &'static OnceLock<Regex>, pattern: impl FnOnce() -> String) -> &'static Regex {
    cell.get_or_init(|| Regex::new(&pattern()).unwrap())
}

/// `audit.Users`, `"public"."users"`, `[dbo].[Items]` -> `audit.users`,
/// `users`, `items`.
fn name_of(written: &str) -> String {
    let parts: Vec<String> = written
        .split('.')
        .map(|p| p.trim().trim_matches(|c| matches!(c, '"' | '`' | '[' | ']')).to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    let parts: Vec<&str> = match parts.split_first() {
        Some((first, rest)) if !rest.is_empty() && DEFAULT_SCHEMAS.contains(&first.as_str()) => {
            rest.iter().map(String::as_str).collect()
        }
        _ => parts.iter().map(String::as_str).collect(),
    };
    parts.join(".")
}

/// What a statement's head says.
enum Head {
    Table { name: String, body_at: usize },
    View { name: String, query_at: usize },
    Alter { name: String, actions_at: usize },
    Index { name: String },
    Drop { name: String },
}

fn head(text: &str) -> Option<Head> {
    static TABLE: OnceLock<Regex> = OnceLock::new();
    static VIEW: OnceLock<Regex> = OnceLock::new();
    static ALTER: OnceLock<Regex> = OnceLock::new();
    static INDEX: OnceLock<Regex> = OnceLock::new();
    static DROP: OnceLock<Regex> = OnceLock::new();
    let table = re(&TABLE, || {
        format!(
            r"(?is)^\s*create\s+(?:or\s+replace\s+)?(?:(?:global|local)\s+)?((?:temp|temporary)\s+)?(?:unlogged\s+|virtual\s+)?table\s+(?:if\s+not\s+exists\s+)?{NAME}"
        )
    });
    if let Some(c) = table.captures(text) {
        if c.get(1).is_some() {
            return None;
        }
        let m = c.get(2)?;
        return Some(Head::Table { name: name_of(m.as_str()), body_at: m.end() });
    }
    let view = re(&VIEW, || {
        format!(
            r"(?is)^\s*create\s+(?:or\s+(?:replace|alter)\s+)?(?:(?:temp|temporary)\s+)?(?:materialized\s+)?(?:recursive\s+)?view\s+(?:if\s+not\s+exists\s+)?{NAME}"
        )
    });
    if let Some(c) = view.captures(text) {
        let m = c.get(1)?;
        return Some(Head::View { name: name_of(m.as_str()), query_at: m.end() });
    }
    let alter =
        re(&ALTER, || format!(r"(?is)^\s*alter\s+table\s+(?:if\s+exists\s+)?(?:only\s+)?{NAME}"));
    if let Some(c) = alter.captures(text) {
        let m = c.get(1)?;
        return Some(Head::Alter { name: name_of(m.as_str()), actions_at: m.end() });
    }
    let index = re(&INDEX, || {
        format!(
            r"(?is)^\s*create\s+(?:unique\s+)?(?:(?:clustered|nonclustered|fulltext|spatial|bitmap)\s+)?index\b.*?\bon\s+(?:only\s+)?{NAME}"
        )
    });
    if let Some(c) = index.captures(text) {
        return Some(Head::Index { name: name_of(&c[1]) });
    }
    let drop = re(&DROP, || {
        format!(r"(?is)^\s*drop\s+(?:materialized\s+)?(?:table|view)\s+(?:if\s+exists\s+)?{NAME}")
    });
    if let Some(c) = drop.captures(text) {
        return Some(Head::Drop { name: name_of(&c[1]) });
    }
    None
}

/// The parts of `text` between top-level commas, each with its offset.
fn split_commas(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut from = 0;
    let mut quote: Option<char> = None;
    for (i, c) in text.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' | '`' => quote = Some(c),
            '[' => quote = Some(']'),
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push((from, &text[from..i]));
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push((from, &text[from..]));
    out
}

/// The text between the `(` at or after `at` and its `)`, with its offset.
fn parenthesized(text: &str, at: usize) -> Option<(usize, &str)> {
    let open = at + text[at..].find(|c: char| !c.is_whitespace())?;
    if !text[open..].starts_with('(') {
        return None;
    }
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (i, c) in text[open..].char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' | '`' => quote = Some(c),
            '[' => quote = Some(']'),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((open + 1, &text[open + 1..open + i]));
                }
            }
            _ => {}
        }
    }
    None
}

/// The words that start a table constraint rather than a column.
fn is_constraint(element: &str) -> bool {
    let first = element.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    matches!(
        first.as_str(),
        "constraint"
            | "primary"
            | "foreign"
            | "unique"
            | "check"
            | "key"
            | "index"
            | "fulltext"
            | "spatial"
            | "exclude"
            | "like"
            | "period"
    )
}

/// The table a `REFERENCES t` in `text` names.
fn references(text: &str) -> Option<String> {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = re(&R, || format!(r"(?is)\breferences\s+{NAME}"));
    r.captures(text).map(|c| name_of(&c[1]))
}

/// A column definition: its name and its type as written (to the first
/// constraint word).
fn column(element: &str) -> Option<(String, String)> {
    static C: OnceLock<Regex> = OnceLock::new();
    let c =
        re(&C, || r#"(?is)^\s*("[^"]+"|`[^`]+`|\[[^\]]+\]|[A-Za-z_][\w$#@]*)\s*(.*)$"#.to_string());
    let m = c.captures(element)?;
    let name = name_of(&m[1]);
    static STOP: OnceLock<Regex> = OnceLock::new();
    let stop = re(&STOP, || {
        r"(?i)\s(?:not|null|default|primary|references|unique|check|collate|generated|auto_increment|autoincrement|identity|constraint|comment|character|charset|on|as)\b".to_string()
    });
    let rest = m[2].trim();
    let ty = match stop.find(&format!(" {rest}")) {
        Some(s) => rest[..s.start().min(rest.len())].trim(),
        None => rest,
    };
    let ty: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    let ty =
        if ty.chars().count() > TYPE_CHARS { ty.chars().take(TYPE_CHARS).collect() } else { ty };
    (!name.is_empty()).then_some((name, ty))
}

/// The tables a query reads, its own `WITH` names aside.
fn tables_read(query: &str) -> Vec<(usize, String)> {
    static READ: OnceLock<Regex> = OnceLock::new();
    static CTE: OnceLock<Regex> = OnceLock::new();
    let read = re(&READ, || format!(r"(?is)\b(?:from|join)\s+{NAME}"));
    let cte = re(&CTE, || r"(?i)(?:\bwith\s+(?:recursive\s+)?|,\s*)(\w+)\s+as\s*\(".to_string());
    let own: BTreeSet<String> = cte.captures_iter(query).map(|c| c[1].to_lowercase()).collect();
    let mut out = Vec::new();
    for c in read.captures_iter(query) {
        let m = c.get(1).unwrap();
        let name = name_of(m.as_str());
        let low = name.as_str();
        let keyword = matches!(low, "select" | "lateral" | "unnest" | "dual" | "only");
        if !keyword && !own.contains(low) && !out.iter().any(|(_, n)| n == &name) {
            out.push((m.start(), name));
        }
    }
    out
}

/// Line of each byte offset.
struct Lines(Vec<usize>);

impl Lines {
    fn new(src: &str) -> Lines {
        Lines(
            std::iter::once(0)
                .chain(src.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1))
                .collect(),
        )
    }
    fn of(&self, at: usize) -> u32 {
        self.0.partition_point(|&s| s <= at) as u32
    }
}

/// Read every `.sql` file, in path order.
pub fn read(files: &[(String, PathBuf)]) -> Schema {
    let mut schema = Schema::default();
    let mut files: Vec<&(String, PathBuf)> = files.iter().collect();
    files.sort();
    for (rel, abs) in files {
        let Ok(bytes) = std::fs::read(abs) else { continue };
        let src = String::from_utf8_lossy(&bytes);
        read_file(&mut schema, rel, &src);
    }
    let r = &mut schema.report;
    r.tables = schema.tables.values().filter(|t| !t.view).count();
    r.views = schema.tables.values().filter(|t| t.view).count();
    r.columns = schema.tables.values().map(|t| t.columns.len()).sum();
    let mut by_key: BTreeMap<&str, usize> = BTreeMap::new();
    for t in schema.tables.values() {
        *by_key.entry(t.key()).or_default() += 1;
    }
    r.ambiguous = by_key.into_iter().filter(|(_, n)| *n > 1).map(|(k, _)| k.to_string()).collect();
    schema
}

/// One file's statements, applied to the schema.
pub fn read_file(schema: &mut Schema, rel: &str, src: &str) {
    let lines = Lines::new(src);
    let mut found = false;
    schema.report.files += 1;
    for st in statements(src) {
        schema.report.statements += 1;
        let Some(h) = head(&st.text) else { continue };
        let line_at = |off: usize| lines.of(st.start + off);
        let line = line_at(0);
        let end_line = line_at(st.text.trim_end().len().saturating_sub(1));
        found = true;
        let occurrence = |statement| Occurrence { file: rel.to_string(), line, statement };
        match h {
            Head::Table { name, body_at } => {
                let t = entry(schema, &name, false, true, rel, line, end_line);
                t.occurrences.push(occurrence("create"));
                let Some((body_off, body)) = parenthesized(&st.text, body_at) else { continue };
                for (off, element) in split_commas(body) {
                    let at = body_off + off + (element.len() - element.trim_start().len());
                    let el_line = line_at(at);
                    if !is_constraint(element) {
                        if let Some((col, ty)) = column(element) {
                            t.columns.retain(|c| c.name != col);
                            let file = rel.to_string();
                            t.columns.push(Column { name: col, ty, file, line: el_line });
                        }
                    }
                    if let Some(target) = references(element) {
                        t.foreign_keys.push((target, rel.to_string(), el_line));
                    }
                }
            }
            Head::View { name, query_at } => {
                let t = entry(schema, &name, true, true, rel, line, end_line);
                t.occurrences.push(occurrence("create"));
                for (off, read) in tables_read(&st.text[query_at..]) {
                    t.reads.push((read, rel.to_string(), line_at(query_at + off)));
                }
            }
            Head::Alter { name, actions_at } => {
                let t = entry(schema, &name, false, false, rel, line, end_line);
                t.occurrences.push(occurrence("alter"));
                alter(t, rel, &st.text[actions_at..], |off| line_at(actions_at + off));
            }
            Head::Index { name } => entry(schema, &name, false, false, rel, line, end_line)
                .occurrences
                .push(occurrence("index")),
            Head::Drop { name } => {
                if let Some(t) = schema.tables.get_mut(&name) {
                    t.occurrences.push(occurrence("drop"));
                }
            }
        }
    }
    if !found {
        schema.report.without_schema += 1;
    }
}

/// The table of `name`, made at its first statement.
fn entry<'s>(
    schema: &'s mut Schema,
    name: &str,
    view: bool,
    create: bool,
    file: &str,
    line: u32,
    end_line: u32,
) -> &'s mut Table {
    let t = schema.tables.entry(name.to_string()).or_insert_with(|| Table {
        name: name.to_string(),
        view,
        file: file.to_string(),
        line,
        end_line,
        ..Table::default()
    });
    // a `CREATE` is the table's definition from then on (a migration that
    // drops and creates it again, a second dump of the schema): its home, its
    // columns, its keys; a table first seen in an `ALTER` or an index has its
    // home where a later file creates it
    let created = t.occurrences.iter().any(|o| o.statement == "create");
    if create || !created {
        t.file = file.to_string();
        t.line = line;
        t.end_line = end_line;
        t.view = view;
    }
    if create && created {
        t.columns.clear();
        t.foreign_keys.clear();
        t.reads.clear();
    }
    t
}

/// `ALTER TABLE`'s actions.
fn alter(t: &mut Table, rel: &str, actions: &str, line_at: impl Fn(usize) -> u32) {
    static ADD: OnceLock<Regex> = OnceLock::new();
    static DROP: OnceLock<Regex> = OnceLock::new();
    static RENAME: OnceLock<Regex> = OnceLock::new();
    let add =
        re(&ADD, || r"(?is)^\s*add\s+(?:column\s+)?(?:if\s+not\s+exists\s+)?(.*)$".to_string());
    let drop = re(&DROP, || {
        r#"(?is)^\s*drop\s+(?:column\s+)?(?:if\s+exists\s+)?("[^"]+"|`[^`]+`|\[[^\]]+\]|[A-Za-z_][\w$#@]*)"#.to_string()
    });
    let rename = re(&RENAME, || {
        r#"(?is)^\s*rename\s+(?:column\s+)?("[^"]+"|`[^`]+`|\[[^\]]+\]|[A-Za-z_][\w$#@]*)\s+to\s+("[^"]+"|`[^`]+`|\[[^\]]+\]|[A-Za-z_][\w$#@]*)"#.to_string()
    });
    for (off, action) in split_commas(actions) {
        let at = line_at(off + (action.len() - action.trim_start().len()));
        if let Some(c) = add.captures(action) {
            let rest = &c[1];
            if !is_constraint(rest) {
                if let Some((col, ty)) = column(rest) {
                    let keyword = matches!(col.as_str(), "constraint" | "column");
                    if !keyword {
                        t.columns.retain(|c| c.name != col);
                        t.columns.push(Column { name: col, ty, file: rel.to_string(), line: at });
                    }
                }
            }
            if let Some(target) = references(rest) {
                t.foreign_keys.push((target, rel.to_string(), at));
            }
        } else if let Some(c) = rename.captures(action) {
            let (from, to) = (name_of(&c[1]), name_of(&c[2]));
            for col in t.columns.iter_mut().filter(|col| col.name == from) {
                col.name = to.clone();
            }
        } else if let Some(c) = drop.captures(action) {
            let col = name_of(&c[1]);
            if !matches!(col.as_str(), "constraint" | "primary" | "foreign" | "index" | "key") {
                t.columns.retain(|c| c.name != col);
            }
        }
    }
}

/// The schema's nodes and edges, and the node each name code uses is (no
/// name two tables share).
pub fn link(
    schema: &mut Schema,
    asm: &mut Assembled,
) -> (Vec<Value>, Vec<Value>, BTreeMap<String, String>) {
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    let mut nodes = Vec::new();
    for t in schema.tables.values() {
        let kind = if t.view { "view" } else { "table" };
        let id = asm.ids.claim(format!("{kind}_{}", slug(&t.name))).to_string();
        ids.insert(t.name.clone(), id.clone());
        let location = if t.end_line > t.line {
            format!("L{}-L{}", t.line, t.end_line)
        } else {
            format!("L{}", t.line)
        };
        nodes.push(json!({
            "id": id,
            "label": t.name,
            "norm_label": t.name,
            "file_type": "concept",
            "type": "resource",
            "resource": kind,
            "kind": kind,
            "key": t.key(),
            "source_file": t.file,
            "source_location": location,
            "region_start": t.line,
            "end_line": t.end_line,
            "columns": t.columns,
            "occurrences": t.occurrences,
        }));
    }
    // a name code uses: the last part, when one table has it
    let ambiguous: BTreeSet<&str> = schema.report.ambiguous.iter().map(String::as_str).collect();
    let by_key: BTreeMap<String, String> = schema
        .tables
        .values()
        .filter(|t| !ambiguous.contains(t.key()))
        .map(|t| (t.key().to_string(), ids[&t.name].clone()))
        .collect();
    // a name as written, else by its last part
    let find = |name: &str| -> Option<&String> {
        ids.get(name).or_else(|| by_key.get(name.rsplit('.').next().unwrap_or(name)))
    };
    let mut links = Vec::new();
    let mut seen: BTreeSet<(String, String, &str)> = BTreeSet::new();
    let (mut foreign_keys, mut to_unknown) = (0, 0);
    for t in schema.tables.values() {
        let from = &ids[&t.name];
        let mut out =
            |to: &str, relation: &'static str, context: &str, file: &str, line: u32| match find(to)
            {
                Some(target) if target != from => {
                    if seen.insert((from.clone(), target.clone(), relation)) {
                        let mut e = edge(from, target, relation, file, line);
                        e["context"] = json!(context);
                        links.push(e);
                    }
                }
                Some(_) => {}
                None => to_unknown += 1,
            };
        for (to, file, line) in &t.foreign_keys {
            foreign_keys += 1;
            out(to, REFERENCES, "foreign_key", file, *line);
        }
        for (to, file, line) in &t.reads {
            out(to, "reads", "view", file, *line);
        }
    }
    schema.report.foreign_keys = foreign_keys;
    schema.report.to_unknown = to_unknown;
    (nodes, links, by_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(files: &[(&str, &str)]) -> Schema {
        let mut s = Schema::default();
        for (rel, src) in files {
            read_file(&mut s, rel, src);
        }
        s
    }

    #[test]
    fn statements_keep_strings_and_bodies_whole() {
        let src = "-- a; comment\nCREATE TABLE a (x text DEFAULT ';');\n/* b; */\nCREATE FUNCTION f() RETURNS int AS $$ SELECT 1; $$ LANGUAGE sql;\nDELIMITER //\nCREATE PROCEDURE p() BEGIN SELECT 1; END //\nDELIMITER ;\nCREATE TABLE [b] ([Id] INT)\nGO\n";
        let got: Vec<String> =
            statements(src).iter().map(|s| s.text.split_whitespace().take(3).collect()).collect();
        assert_eq!(
            got,
            ["CREATETABLEa", "CREATEFUNCTIONf()", "CREATEPROCEDUREp()", "CREATETABLE[b]"]
        );
    }

    #[test]
    fn a_table_has_its_columns_and_foreign_keys_in_every_dialect() {
        let s = schema(&[
            (
                "mysql.sql",
                "CREATE TABLE `users` (\n  `id` int(11) NOT NULL AUTO_INCREMENT,\n  `team_id` int(11) DEFAULT NULL,\n  PRIMARY KEY (`id`),\n  CONSTRAINT `fk_team` FOREIGN KEY (`team_id`) REFERENCES `teams` (`id`)\n) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;\n",
            ),
            (
                "pg.sql",
                "CREATE TABLE public.orders (\n    id bigserial PRIMARY KEY,\n    user_id bigint NOT NULL REFERENCES public.users(id),\n    tags text[] DEFAULT '{}'::text[]\n) PARTITION BY RANGE (id);\nCREATE TEMP TABLE scratch (x int);\n",
            ),
            ("tsql.sql", "CREATE TABLE [dbo].[Items] ([Id] INT IDENTITY(1,1) NOT NULL, [Name] NVARCHAR(50)) ON [PRIMARY]\nGO\n"),
            ("lite.sql", "CREATE TABLE IF NOT EXISTS notes (id INTEGER PRIMARY KEY, body TEXT) WITHOUT ROWID;\n"),
        ]);
        let cols = |t: &str| -> Vec<(String, String, u32)> {
            s.tables[t].columns.iter().map(|c| (c.name.clone(), c.ty.clone(), c.line)).collect()
        };
        assert_eq!(
            cols("users"),
            [("id".into(), "int(11)".into(), 2), ("team_id".into(), "int(11)".into(), 3)]
        );
        assert_eq!(s.tables["users"].foreign_keys, [("teams".into(), "mysql.sql".into(), 5)]);
        assert_eq!(cols("orders").len(), 3);
        assert_eq!(s.tables["orders"].foreign_keys, [("users".into(), "pg.sql".into(), 3)]);
        assert_eq!(
            cols("items"),
            [("id".into(), "INT".into(), 1), ("name".into(), "NVARCHAR(50)".into(), 1)]
        );
        assert_eq!(cols("notes").len(), 2);
        assert!(!s.tables.contains_key("scratch"));
        assert_eq!((s.tables["users"].line, s.tables["users"].end_line), (1, 6));
    }

    #[test]
    fn migrations_apply_in_order_and_a_view_reads_its_tables() {
        let s = schema(&[
            ("db/001_init.sql", "CREATE TABLE users (id int, name text);\n"),
            (
                "db/002_more.sql",
                "ALTER TABLE users ADD COLUMN email text, DROP COLUMN name;\nALTER TABLE users RENAME COLUMN email TO mail;\nALTER TABLE ONLY users ADD CONSTRAINT fk FOREIGN KEY (team) REFERENCES teams(id);\nCREATE INDEX users_mail ON users (mail);\nCREATE VIEW active AS WITH recent AS (SELECT * FROM logins) SELECT u.id FROM users u JOIN recent r ON r.u = u.id;\n",
            ),
        ]);
        let users = &s.tables["users"];
        let names: Vec<&str> = users.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["id", "mail"]);
        assert_eq!(users.foreign_keys, [("teams".into(), "db/002_more.sql".into(), 3)]);
        let statements: Vec<&str> = users.occurrences.iter().map(|o| o.statement).collect();
        assert_eq!(statements, ["create", "alter", "alter", "alter", "index"]);
        assert_eq!((users.file.as_str(), users.line), ("db/001_init.sql", 1));
        let reads: Vec<&str> = s.tables["active"].reads.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(reads, ["logins", "users"]);
        assert!(s.tables["active"].view);
        // a table created again is its new definition
        let s = schema(&[(
            "a.sql",
            "CREATE TABLE t (x int, y int);\nDROP TABLE t;\nCREATE TABLE t (z int);\n",
        )]);
        let names: Vec<&str> = s.tables["t"].columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!((names, s.tables["t"].line), (vec!["z"], 3));
    }

    #[test]
    fn a_name_is_its_parts_without_the_default_schema() {
        assert_eq!(name_of("\"public\".\"Users\""), "users");
        assert_eq!(name_of("[dbo].[Items]"), "items");
        assert_eq!(name_of("audit . users"), "audit.users");
    }
}
