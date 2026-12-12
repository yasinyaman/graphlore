//! What a project declares it depends on, from its package manifests.
//!
//! Each manifest the walk found (`walk::MANIFESTS`) that names packages gives
//! a node of `type: "package"` for the project's own package (named by the
//! manifest, else by its path) and a `depends_on` edge from it to each
//! package it declares, with the line and a `context` (`runtime`, `dev`,
//! `optional`, `peer`, `build`, `indirect`). A dependency is the node an
//! import of it makes (`ext_<ecosystem>_<slug>`, the resolver's id), so a
//! package that is declared and imported is one node; a dependency on one of
//! the project's own packages is an edge to that package's node. A package
//! node `includes` the files of its ecosystem's languages at or under its
//! directory that no nearer manifest of the ecosystem claims.
//!
//! The manifests are read line by line, as they are written: no manifest is
//! run (`setup.py` is a program) and nothing is guessed. A declaration that
//! cannot be read so (a Gradle version catalog reference, a Maven property
//! for a name) is counted in the build report (`manifests.not_read`), never
//! made up.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};

use crate::graph::assemble::Assembled;
use crate::graph::ids::slug;

/// The relation from a package to what it declares.
pub const RELATION: &str = "depends_on";
/// The relation from a package to its files.
pub const INCLUDES: &str = "includes";

/// What the build report says of the manifests.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ManifestReport {
    /// Manifests that named a package or a dependency.
    pub read: usize,
    /// Package nodes (the project's own packages).
    pub packages: usize,
    /// `depends_on` edges.
    pub dependencies: usize,
    /// Dependency nodes no import made (declared and, as far as the graph
    /// knows, never imported).
    pub declared_only: usize,
    /// `file: why` for what was found and not read.
    pub not_read: Vec<String>,
}

/// One declared dependency.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dep {
    /// As the manifest writes it.
    pub name: String,
    /// The name an import of it gives (`label` of the external node).
    pub label: String,
    pub context: &'static str,
    pub line: u32,
}

/// One manifest's package and what it declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub rel: String,
    pub eco: &'static str,
    /// The package's name, and the label an import of it gives.
    pub name: Option<(String, String)>,
    pub name_line: u32,
    pub deps: Vec<Dep>,
    /// Other manifests of the project it depends on (a .NET
    /// `ProjectReference`), root-relative, with the line.
    pub project_refs: Vec<(String, u32)>,
}

fn dir_of(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |x| x.0)
}

fn base_of(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

// ── names ────────────────────────────────────────────────────────────────

/// Distributions whose import name is not their normalised name, each as its
/// project documents it (its install page or README: `pip install PyYAML`,
/// `import yaml`). A name not here is imported as written, normalised.
const PY_IMPORT_NAMES: &[(&str, &str)] = &[
    ("beautifulsoup4", "bs4"),
    ("discord_py", "discord"),
    ("grpcio", "grpc"),
    ("opencv_contrib_python", "cv2"),
    ("opencv_python", "cv2"),
    ("opencv_python_headless", "cv2"),
    ("pillow", "PIL"),
    ("psycopg2_binary", "psycopg2"),
    ("pycryptodome", "Crypto"),
    ("pyjwt", "jwt"),
    ("pyserial", "serial"),
    ("python_dateutil", "dateutil"),
    ("python_dotenv", "dotenv"),
    ("pyyaml", "yaml"),
    ("pyzmq", "zmq"),
    ("scikit_image", "skimage"),
    ("scikit_learn", "sklearn"),
    ("websocket_client", "websocket"),
];

/// A Python distribution's import name: PEP 503's normalisation with `_`
/// (what a wheel's top-level module is named in the common case), or the
/// table's.
pub fn py_import_name(dist: &str) -> String {
    let norm: String = dist
        .trim()
        .chars()
        .map(|c| if matches!(c, '-' | '.') { '_' } else { c.to_ascii_lowercase() })
        .collect();
    PY_IMPORT_NAMES
        .iter()
        .find(|(d, _)| *d == norm)
        .map_or(norm.clone(), |(_, import)| import.to_string())
}

/// The label an import of `name` gives in `eco`.
fn import_label(eco: &str, name: &str) -> String {
    match eco {
        "py" => py_import_name(name),
        "crate" => name.replace('-', "_"),
        _ => name.to_string(),
    }
}

/// The package name a PEP 508 requirement starts with.
fn pep508_name(spec: &str) -> Option<&str> {
    let spec = spec.trim();
    let end = spec
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(spec.len());
    let name = &spec[..end];
    (!name.is_empty() && name.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()))
        .then_some(name)
}

// ── a line-by-line reader of the TOML the manifests use ─────────────────

#[derive(Debug)]
enum Val {
    Str(String),
    /// The strings of an array, each with its line.
    Arr(Vec<(String, u32)>),
    /// An inline table, as written.
    Inline(String),
    Other,
}

#[derive(Debug)]
struct Entry {
    table: String,
    key: String,
    val: Val,
    line: u32,
}

fn unquote(s: &str) -> &str {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// The string literals of `text`, in order.
fn strings_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '#' {
            break;
        }
        if c == '"' || c == '\'' {
            let mut s = String::new();
            let mut escaped = false;
            for d in chars.by_ref() {
                if escaped {
                    s.push(d);
                    escaped = false;
                } else if d == '\\' && c == '"' {
                    escaped = true;
                } else if d == c {
                    break;
                } else {
                    s.push(d);
                }
            }
            out.push(s);
        }
    }
    out
}

/// Brackets opened minus closed outside strings and comments.
fn depth(text: &str) -> i32 {
    let mut d = 0;
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => quote = Some(c),
                '#' => break,
                '[' | '{' => d += 1,
                ']' | '}' => d -= 1,
                _ => {}
            },
        }
    }
    d
}

fn toml_entries(src: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut table = String::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        let no = i as u32 + 1;
        i += 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            let inner = line.trim_start_matches('[');
            let inner = inner.split(']').next().unwrap_or("");
            table = inner.split('.').map(|p| unquote(p).to_string()).collect::<Vec<_>>().join(".");
            continue;
        }
        let Some((key, rest)) = line.split_once('=') else { continue };
        let key = key.trim().split('.').map(|p| unquote(p).to_string()).collect::<Vec<_>>();
        let key = key.join(".");
        let rest = rest.trim();
        let val = if rest.starts_with('[') {
            let mut items: Vec<(String, u32)> =
                strings_in(rest).into_iter().map(|s| (s, no)).collect();
            let mut d = depth(rest);
            while d > 0 && i < lines.len() {
                let more = lines[i];
                for s in strings_in(more) {
                    items.push((s, i as u32 + 1));
                }
                d += depth(more);
                i += 1;
            }
            Val::Arr(items)
        } else if rest.starts_with('{') {
            Val::Inline(rest.to_string())
        } else if rest.starts_with('"') || rest.starts_with('\'') {
            Val::Str(strings_in(rest).into_iter().next().unwrap_or_default())
        } else {
            Val::Other
        };
        out.push(Entry { table: table.clone(), key, val, line: no });
    }
    out
}

fn inline_flag(raw: &str, key: &str) -> bool {
    Regex::new(&format!(r"\b{key}\s*=\s*true\b")).is_ok_and(|re| re.is_match(raw))
}

// ── the formats ──────────────────────────────────────────────────────────

fn pyproject(m: &mut Manifest, src: &str) {
    for e in toml_entries(src) {
        let t = e.table.as_str();
        let mut add = |name: &str, context: &'static str, line: u32| {
            if let Some(n) = pep508_name(name) {
                m.deps.push(Dep {
                    name: n.to_string(),
                    label: import_label("py", n),
                    context,
                    line,
                });
            }
        };
        match (t, e.key.as_str(), &e.val) {
            ("project", "name", Val::Str(s)) | ("tool.poetry", "name", Val::Str(s)) => {
                if m.name.is_none() {
                    m.name = Some((s.clone(), import_label("py", s)));
                    m.name_line = e.line;
                }
            }
            ("project", "dependencies", Val::Arr(items)) => {
                for (s, line) in items {
                    add(s, "runtime", *line);
                }
            }
            ("project.optional-dependencies", _, Val::Arr(items)) => {
                for (s, line) in items {
                    add(s, "optional", *line);
                }
            }
            ("dependency-groups", _, Val::Arr(items)) => {
                for (s, line) in items {
                    add(s, "dev", *line);
                }
            }
            ("build-system", "requires", Val::Arr(items)) => {
                for (s, line) in items {
                    add(s, "build", *line);
                }
            }
            _ if t == "tool.poetry.dependencies"
                || t == "tool.poetry.dev-dependencies"
                || (t.starts_with("tool.poetry.group.") && t.ends_with(".dependencies")) =>
            {
                let name = e.key.split('.').next().unwrap_or("");
                if name.eq_ignore_ascii_case("python") {
                    continue;
                }
                let context = if t == "tool.poetry.dependencies" {
                    match &e.val {
                        Val::Inline(raw) if inline_flag(raw, "optional") => "optional",
                        _ => "runtime",
                    }
                } else {
                    "dev"
                };
                add(name, context, e.line);
            }
            _ => {}
        }
    }
}

fn cargo(m: &mut Manifest, src: &str) {
    for e in toml_entries(src) {
        let t = e.table.as_str();
        if t == "package" && e.key == "name" {
            if let Val::Str(s) = &e.val {
                m.name = Some((s.clone(), import_label("crate", s)));
                m.name_line = e.line;
            }
            continue;
        }
        // `[dependencies]`, `[target.'cfg(unix)'.dev-dependencies]`, and the
        // table form `[dependencies.serde]` (its keys are the dependency's)
        let (section, table_dep) = {
            let parts: Vec<&str> = t.split('.').collect();
            let at = parts.iter().position(|p| {
                matches!(*p, "dependencies" | "dev-dependencies" | "build-dependencies")
            });
            match at {
                Some(k) if parts[0] == "workspace" => {
                    let _ = k;
                    continue; // versions for the members, declared by them
                }
                Some(k) => (parts[k], parts.get(k + 1).map(|s| s.to_string())),
                None => continue,
            }
        };
        let context = match section {
            "dev-dependencies" => "dev",
            "build-dependencies" => "build",
            _ => "runtime",
        };
        let (name, context, line) = match table_dep {
            // (the table's own header line holds the name; read it once)
            Some(dep) => {
                if e.key != "version" && e.key != "path" && e.key != "git" && e.key != "workspace" {
                    if e.key == "optional" && matches!(e.val, Val::Other) {
                        if let Some(d) = m.deps.iter_mut().rev().find(|d| d.name == dep) {
                            if d.context == "runtime" {
                                d.context = "optional";
                            }
                        }
                    }
                    continue;
                }
                if m.deps.iter().any(|d| d.name == dep && d.context == context) {
                    continue;
                }
                (dep, context, e.line.saturating_sub(1).max(1))
            }
            None => {
                let name = e.key.split('.').next().unwrap_or("").to_string();
                let ctx = match &e.val {
                    Val::Inline(raw) if inline_flag(raw, "optional") && context == "runtime" => {
                        "optional"
                    }
                    _ => context,
                };
                (name, ctx, e.line)
            }
        };
        if !name.is_empty() {
            let label = import_label("crate", &name);
            m.deps.push(Dep { name, label, context, line });
        }
    }
}

fn package_json(m: &mut Manifest, src: &str, not_read: &mut Vec<String>) {
    let Ok(v) = serde_json::from_str::<Value>(src) else {
        not_read.push(format!("{}: not JSON", m.rel));
        return;
    };
    if let Some(name) = v.get("name").and_then(Value::as_str) {
        m.name = Some((name.to_string(), name.to_string()));
        m.name_line = json_line(src, None, "name");
    }
    for (section, context) in [
        ("dependencies", "runtime"),
        ("devDependencies", "dev"),
        ("peerDependencies", "peer"),
        ("optionalDependencies", "optional"),
    ] {
        let Some(deps) = v.get(section).and_then(Value::as_object) else { continue };
        for name in deps.keys() {
            m.deps.push(Dep {
                name: name.clone(),
                label: name.clone(),
                context,
                line: json_line(src, Some(section), name),
            });
        }
    }
}

fn composer_json(m: &mut Manifest, src: &str, not_read: &mut Vec<String>) {
    let Ok(v) = serde_json::from_str::<Value>(src) else {
        not_read.push(format!("{}: not JSON", m.rel));
        return;
    };
    if let Some(name) = v.get("name").and_then(Value::as_str) {
        m.name = Some((name.to_string(), name.to_string()));
        m.name_line = json_line(src, None, "name");
    }
    for (section, context) in [("require", "runtime"), ("require-dev", "dev")] {
        let Some(deps) = v.get(section).and_then(Value::as_object) else { continue };
        for name in deps.keys() {
            // (the platform: PHP itself, its extensions and libraries)
            if name == "php" || !name.contains('/') {
                continue;
            }
            m.deps.push(Dep {
                name: name.clone(),
                label: name.clone(),
                context,
                line: json_line(src, Some(section), name),
            });
        }
    }
}

/// The line of `"key":` in a JSON file, after `"section":` when given.
fn json_line(src: &str, section: Option<&str>, key: &str) -> u32 {
    let from =
        section.and_then(|s| src.find(&format!("\"{s}\""))).map_or(0, |at| at + s_len(section));
    let needle = format!("\"{}\"", key.replace('\\', "\\\\").replace('"', "\\\""));
    let at = src[from..].find(&needle).map_or(from, |k| from + k);
    src[..at].matches('\n').count() as u32 + 1
}

fn s_len(section: Option<&str>) -> usize {
    section.map_or(0, |s| s.len() + 2)
}

fn go_mod(m: &mut Manifest, src: &str) {
    let mut in_block = false;
    for (i, raw) in src.lines().enumerate() {
        let line = raw.trim();
        let no = i as u32 + 1;
        if let Some(rest) = line.strip_prefix("module ") {
            let name = unquote(rest.split("//").next().unwrap_or("")).trim().to_string();
            m.name = Some((name.clone(), name));
            m.name_line = no;
            continue;
        }
        let entry = if in_block {
            if line.starts_with(')') {
                in_block = false;
                continue;
            }
            line
        } else if let Some(rest) = line.strip_prefix("require") {
            let rest = rest.trim();
            if rest.starts_with('(') {
                in_block = true;
                continue;
            }
            rest
        } else {
            continue;
        };
        let indirect = entry.contains("// indirect");
        let path = entry.split_whitespace().next().unwrap_or("");
        if path.is_empty() || path.starts_with("//") {
            continue;
        }
        let path = unquote(path).to_string();
        m.deps.push(Dep {
            name: path.clone(),
            label: path,
            context: if indirect { "indirect" } else { "runtime" },
            line: no,
        });
    }
}

/// `<tag>` … `</tag>` taken out of `src`, its lines kept.
fn blank_element(src: &str, tag: &str) -> String {
    let Ok(re) = Regex::new(&format!(r"(?s)<{tag}\b.*?</{tag}>")) else { return src.into() };
    re.replace_all(src, |c: &regex::Captures| {
        c[0].chars().map(|ch| if ch == '\n' { '\n' } else { ' ' }).collect::<String>()
    })
    .into_owned()
}

fn line_at(src: &str, at: usize) -> u32 {
    src[..at].matches('\n').count() as u32 + 1
}

fn pom(m: &mut Manifest, src: &str, not_read: &mut Vec<String>) {
    // what is no dependency of this module: managed versions, plugins,
    // profiles, the parent's coordinates
    let mut body = src.to_string();
    for tag in ["dependencyManagement", "build", "profiles", "reporting", "pluginRepositories"] {
        body = blank_element(&body, tag);
    }
    let own = blank_element(&blank_element(&body, "parent"), "dependencies");
    let text = |re: &str, s: &str| -> Option<(String, usize)> {
        let c = Regex::new(re).ok()?.captures(s)?;
        let g = c.get(1)?;
        Some((g.as_str().trim().to_string(), g.start()))
    };
    let group = text(r"<groupId>\s*([^<]+?)\s*</groupId>", &own)
        .or_else(|| text(r"(?s)<parent>.*?<groupId>\s*([^<]+?)\s*</groupId>", &body));
    if let Some((artifact, at)) = text(r"<artifactId>\s*([^<]+?)\s*</artifactId>", &own) {
        let name = match &group {
            Some((g, _)) => format!("{g}:{artifact}"),
            None => artifact,
        };
        m.name = Some((name.clone(), name));
        m.name_line = line_at(src, at);
    }
    let Ok(dep_re) = Regex::new(r"(?s)<dependency>(.*?)</dependency>") else { return };
    let mut unread = 0;
    for c in dep_re.captures_iter(&body) {
        let block = c.get(1).map_or("", |g| g.as_str());
        let at = c.get(0).map_or(0, |g| g.start());
        let field = |name: &str| text(&format!(r"<{name}>\s*([^<]+?)\s*</{name}>"), block);
        let (Some((g, _)), Some((a, _))) = (field("groupId"), field("artifactId")) else {
            continue;
        };
        if g.contains("${") || a.contains("${") {
            unread += 1;
            continue;
        }
        let context = match field("scope").map(|s| s.0).as_deref() {
            Some("test") => "dev",
            Some("provided") => "optional",
            _ if field("optional").is_some_and(|o| o.0 == "true") => "optional",
            _ => "runtime",
        };
        let name = format!("{g}:{a}");
        m.deps.push(Dep { name: name.clone(), label: name, context, line: line_at(src, at) });
    }
    if unread > 0 {
        not_read.push(format!("{}: {unread} dependencies named by a property", m.rel));
    }
}

/// `a/b/../c` is `a/c`.
fn normalise(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p),
        }
    }
    out.join("/")
}

fn csproj(m: &mut Manifest, src: &str) {
    let stem = base_of(&m.rel).trim_end_matches(".csproj").to_string();
    m.name = Some((stem.clone(), stem));
    m.name_line = 1;
    let Ok(pkg) = Regex::new(r#"<PackageReference\b[^>]*?\bInclude\s*=\s*"([^"]+)"([^>]*)"#) else {
        return;
    };
    for c in pkg.captures_iter(src) {
        let at = c.get(0).map_or(0, |g| g.start());
        let name = c[1].trim().to_string();
        let rest = c.get(2).map_or("", |g| g.as_str());
        let dev = rest.contains("PrivateAssets=\"all\"") || rest.contains("PrivateAssets=\"All\"");
        m.deps.push(Dep {
            name: name.clone(),
            label: name,
            context: if dev { "dev" } else { "runtime" },
            line: line_at(src, at),
        });
    }
    let Ok(proj) = Regex::new(r#"<ProjectReference\b[^>]*?\bInclude\s*=\s*"([^"]+)""#) else {
        return;
    };
    for c in proj.captures_iter(src) {
        let at = c.get(0).map_or(0, |g| g.start());
        let target = c[1].replace('\\', "/");
        let dir = dir_of(&m.rel);
        let joined = if dir.is_empty() { target } else { format!("{dir}/{target}") };
        m.project_refs.push((normalise(&joined), line_at(src, at)));
    }
}

fn gemfile(m: &mut Manifest, src: &str) {
    let gem = Regex::new(r#"^\s*gem\s*\(?\s*["']([^"']+)["']"#).ok();
    let group = Regex::new(r"^\s*group\b(.*)\bdo\b").ok();
    let opens = Regex::new(r"\bdo\s*(\|[^|]*\|)?\s*$").ok();
    // the groups open, innermost last: whether each is development or test
    let mut stack: Vec<bool> = Vec::new();
    for (i, raw) in src.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("");
        if let Some(g) = group.as_ref().and_then(|re| re.captures(line)) {
            stack.push(g[1].contains(":development") || g[1].contains(":test"));
            continue;
        }
        if opens.as_ref().is_some_and(|re| re.is_match(line)) {
            stack.push(stack.last().copied().unwrap_or(false));
            continue;
        }
        if line.trim() == "end" {
            stack.pop();
            continue;
        }
        if let Some(c) = gem.as_ref().and_then(|re| re.captures(line)) {
            let dev = stack.last().copied().unwrap_or(false)
                || line.contains(":development")
                || line.contains(":test");
            let name = c[1].to_string();
            m.deps.push(Dep {
                name: name.clone(),
                label: name,
                context: if dev { "dev" } else { "runtime" },
                line: i as u32 + 1,
            });
        }
    }
}

fn gemspec(m: &mut Manifest, src: &str) {
    let name = Regex::new(r#"\.name\s*=\s*["']([^"']+)["']"#).ok();
    let dep =
        Regex::new(r#"\.add_(runtime_|development_)?dependency\s*\(?\s*["']([^"']+)["']"#).ok();
    for (i, line) in src.lines().enumerate() {
        if m.name.is_none() {
            if let Some(c) = name.as_ref().and_then(|re| re.captures(line)) {
                m.name = Some((c[1].to_string(), c[1].to_string()));
                m.name_line = i as u32 + 1;
            }
        }
        if let Some(c) = dep.as_ref().and_then(|re| re.captures(line)) {
            let dev = c.get(1).is_some_and(|g| g.as_str() == "development_");
            m.deps.push(Dep {
                name: c[2].to_string(),
                label: c[2].to_string(),
                context: if dev { "dev" } else { "runtime" },
                line: i as u32 + 1,
            });
        }
    }
}

fn gradle(m: &mut Manifest, src: &str, not_read: &mut Vec<String>) {
    let conf = r"(implementation|api|compileOnly|runtimeOnly|testImplementation|testRuntimeOnly|testCompileOnly|annotationProcessor|kapt|ksp|compile|testCompile)";
    let lit =
        Regex::new(&format!(r#"^\s*{conf}\s*\(?\s*["']([^"':$\s]+):([^"':$\s]+)(?::[^"']*)?["']"#))
            .ok();
    let other =
        Regex::new(&format!(r"^\s*{conf}\s*\(?\s*(libs\.|project\s*\(|platform\s*\()")).ok();
    let mut unread = 0;
    for (i, line) in src.lines().enumerate() {
        if let Some(c) = lit.as_ref().and_then(|re| re.captures(line)) {
            let context = match &c[1] {
                "testImplementation" | "testRuntimeOnly" | "testCompileOnly" | "testCompile" => {
                    "dev"
                }
                "compileOnly" => "optional",
                "annotationProcessor" | "kapt" | "ksp" => "build",
                _ => "runtime",
            };
            let name = format!("{}:{}", &c[2], &c[3]);
            m.deps.push(Dep { name: name.clone(), label: name, context, line: i as u32 + 1 });
        } else if other.as_ref().and_then(|re| re.captures(line)).is_some_and(|c| &c[2] == "libs.")
        {
            unread += 1;
        }
    }
    if unread > 0 {
        not_read.push(format!("{}: {unread} dependencies from a version catalog", m.rel));
    }
}

/// The ecosystem a manifest speaks for, and whether it is one read here.
fn ecosystem(base: &str) -> Option<&'static str> {
    Some(match base {
        "pyproject.toml" => "py",
        "package.json" => "npm",
        "Cargo.toml" => "crate",
        "go.mod" => "go",
        "pom.xml" | "build.gradle" | "build.gradle.kts" => "jvm",
        "Gemfile" => "gem",
        "composer.json" => "php",
        _ if base.ends_with(".csproj") => "dotnet",
        _ if base.ends_with(".gemspec") => "gem",
        _ => return None,
    })
}

/// Every manifest that names a package or a dependency, and what was found
/// and not read.
pub fn read(manifests: &[(String, PathBuf)]) -> (Vec<Manifest>, Vec<String>) {
    let mut out = Vec::new();
    let mut not_read = Vec::new();
    for (rel, abs) in manifests {
        let base = base_of(rel);
        if matches!(base, "setup.py" | "setup.cfg") {
            if let Ok(src) = std::fs::read_to_string(abs) {
                if src.contains("install_requires") {
                    not_read
                        .push(format!("{rel}: install_requires (not read: setup.py is a program)"));
                }
            }
            continue;
        }
        let Some(eco) = ecosystem(base) else { continue };
        let Ok(src) = std::fs::read_to_string(abs) else { continue };
        let mut m = Manifest { rel: rel.clone(), eco, ..Manifest::default() };
        match base {
            "pyproject.toml" => pyproject(&mut m, &src),
            "package.json" => package_json(&mut m, &src, &mut not_read),
            "composer.json" => composer_json(&mut m, &src, &mut not_read),
            "Cargo.toml" => cargo(&mut m, &src),
            "go.mod" => go_mod(&mut m, &src),
            "pom.xml" => pom(&mut m, &src, &mut not_read),
            "build.gradle" | "build.gradle.kts" => gradle(&mut m, &src, &mut not_read),
            "Gemfile" => gemfile(&mut m, &src),
            _ if base.ends_with(".csproj") => csproj(&mut m, &src),
            _ if base.ends_with(".gemspec") => gemspec(&mut m, &src),
            _ => {}
        }
        // (a dependency named twice in one context is one)
        let mut seen = HashSet::new();
        m.deps.retain(|d| seen.insert((d.label.clone(), d.context)));
        if m.name.is_some() || !m.deps.is_empty() || !m.project_refs.is_empty() {
            out.push(m);
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    not_read.sort();
    (out, not_read)
}

/// The ecosystem of a file's language (the resolver's, `Family::ecosystem`).
fn file_ecosystem(node: &Value) -> Option<&'static str> {
    let lang = crate::lang::Lang::from_name(node.get("language")?.as_str()?)?;
    Some(crate::resolve::Family::of(lang).ecosystem())
}

/// The package nodes, the dependency nodes no import made, and the
/// `depends_on` / `includes` edges, for the nodes built so far.
pub fn link(
    manifests: &[Manifest],
    asm: &mut Assembled,
    mut not_read: Vec<String>,
) -> (Vec<Value>, Vec<Value>, ManifestReport) {
    let mut report = ManifestReport { read: manifests.len(), ..ManifestReport::default() };
    let mut nodes: Vec<Value> = Vec::new();
    let mut links: Vec<Value> = Vec::new();
    // each manifest's package node
    let mut pkg_id: Vec<String> = Vec::with_capacity(manifests.len());
    let mut own: BTreeMap<(&str, String), usize> = BTreeMap::new();
    let mut by_rel: HashMap<&str, usize> = HashMap::new();
    for (k, m) in manifests.iter().enumerate() {
        let (label, import) = match &m.name {
            Some((name, import)) => (name.clone(), Some(import.clone())),
            None => {
                let dir = dir_of(&m.rel);
                (if dir.is_empty() { m.rel.clone() } else { dir.to_string() }, None)
            }
        };
        let id = asm.ids.claim(format!("package_{}", slug(&m.rel)));
        if let Some(import) = import {
            own.entry((m.eco, import)).or_insert(k);
        }
        by_rel.insert(m.rel.as_str(), k);
        nodes.push(json!({
            "id": id,
            "label": label,
            "norm_label": label.to_lowercase(),
            "file_type": "package",
            "type": "package",
            "kind": "package",
            "ecosystem": m.eco,
            "source_file": m.rel,
            "source_location": format!("L{}", m.name_line.max(1)),
        }));
        pkg_id.push(id);
    }
    report.packages = nodes.len();
    // the external nodes an import made, by id
    let mut known: HashSet<String> = asm
        .nodes
        .iter()
        .filter(|n| n.get("type").and_then(Value::as_str) == Some("external"))
        .filter_map(|n| n.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let mut made: BTreeMap<String, Value> = BTreeMap::new();
    for (k, m) in manifests.iter().enumerate() {
        let mut targets: BTreeMap<String, (&'static str, u32)> = BTreeMap::new();
        for d in &m.deps {
            let target = match own.get(&(m.eco, d.label.clone())) {
                Some(&j) if j != k => pkg_id[j].clone(),
                Some(_) => continue, // (a package naming itself: a self-reference)
                None => {
                    let id = format!("ext_{}_{}", m.eco, slug(&d.label));
                    if !known.contains(&id) {
                        let claimed = asm.ids.claim(id.clone());
                        made.insert(
                            claimed.clone(),
                            json!({
                                "id": claimed,
                                "label": d.label,
                                "norm_label": d.label.to_lowercase(),
                                "file_type": "concept",
                                "type": "external",
                                "external": true,
                                "source_file": "",
                                "ecosystem": m.eco,
                            }),
                        );
                        known.insert(id.clone());
                        if claimed != id {
                            // (a project node holds the id: this one is new)
                            known.insert(claimed.clone());
                        }
                        claimed
                    } else {
                        id
                    }
                }
            };
            // (one edge per target: the first context the manifest gives)
            targets.entry(target).or_insert((d.context, d.line));
        }
        for (rel, line) in &m.project_refs {
            match by_rel.get(rel.as_str()) {
                Some(&j) if j != k => {
                    targets.entry(pkg_id[j].clone()).or_insert(("runtime", *line));
                }
                _ => not_read.push(format!("{}: a project reference to {rel}, not found", m.rel)),
            }
        }
        for (target, (context, line)) in targets {
            let mut e = crate::graph::assemble::link(&pkg_id[k], &target, RELATION, &m.rel, line);
            e["context"] = json!(context);
            links.push(e);
        }
    }
    report.dependencies = links.len();
    report.declared_only = made.len();
    nodes.extend(made.into_values());
    // each file to the nearest package of its ecosystem
    let mut by_eco: BTreeMap<&str, Vec<(&str, usize)>> = BTreeMap::new();
    for (k, m) in manifests.iter().enumerate() {
        by_eco.entry(m.eco).or_default().push((dir_of(&m.rel), k));
    }
    for n in &asm.nodes {
        if n.get("kind").and_then(Value::as_str) != Some("file") {
            continue;
        }
        let (Some(path), Some(id), Some(eco)) = (
            n.get("source_file").and_then(Value::as_str),
            n.get("id").and_then(Value::as_str),
            file_ecosystem(n),
        ) else {
            continue;
        };
        let Some(cands) = by_eco.get(eco) else { continue };
        let best = cands
            .iter()
            .filter(|(dir, _)| dir.is_empty() || path.starts_with(&format!("{dir}/")))
            .max_by_key(|(dir, k)| (dir.len(), std::cmp::Reverse(*k)));
        if let Some(&(_, k)) = best {
            links.push(crate::graph::assemble::link(&pkg_id[k], id, INCLUDES, path, 1));
        }
    }
    not_read.sort();
    not_read.dedup();
    report.not_read = not_read;
    (nodes, links, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_import_names() {
        assert_eq!(py_import_name("PyYAML"), "yaml");
        assert_eq!(py_import_name("tree-sitter-language-pack"), "tree_sitter_language_pack");
        assert_eq!(py_import_name("zope.interface"), "zope_interface");
        assert_eq!(pep508_name("mcp>=2.1,<3.0"), Some("mcp"));
        assert_eq!(pep508_name("requests[socks] ; python_version<'3.9'"), Some("requests"));
        assert_eq!(pep508_name("  "), None);
    }

    #[test]
    fn toml_arrays_keep_their_lines() {
        let src = "[project]\nname = \"demo\"\ndependencies = [\n  \"a>=1\",  # x\n  'b',\n]\n";
        let e = toml_entries(src);
        let deps = e.iter().find(|e| e.key == "dependencies").unwrap();
        match &deps.val {
            Val::Arr(items) => {
                assert_eq!(items, &vec![("a>=1".to_string(), 4), ("b".to_string(), 5)])
            }
            v => panic!("{v:?}"),
        }
    }
}
