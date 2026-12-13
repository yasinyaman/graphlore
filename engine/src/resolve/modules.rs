//! How each language's module paths name files, and which names an import
//! binds. Everything else about resolution is shared (`mod.rs`).

use std::collections::{HashMap, HashSet};

use super::{dir_of, normalize, Bind, DefRef, Family, ModRes, Project, Target};
use crate::facts::{DefKind, ImportFact, ImportForm};
use crate::lang::Lang;

/// Directories Python puts on `sys.path` by convention (graphlore's
/// `imports._ROOT_DIR_NAMES`).
const PY_ROOT_DIRS: &[&str] = &["src", "lib", "python", "source", "sources"];
const PY_ROOT_MARKERS: &[&str] = &["pyproject.toml", "setup.py", "setup.cfg"];
const JS_EXTS: &[&str] = &[".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts", ".d.ts"];

/// A tsconfig's `paths`: each pattern with its targets in order.
type TsPaths = Vec<(String, Vec<String>)>;

struct TsConfig {
    dir: String,
    /// `baseUrl`, resolved from the config that writes it
    base_url: Option<String>,
    paths: TsPaths,
    /// what `paths` are relative to: `baseUrl`, else the directory of the
    /// config that writes them
    paths_base: String,
}

/// A tsconfig's `compilerOptions` with what it `extends` under them (the
/// config's own keys win; `paths` is replaced, never merged), up to eight
/// configs deep. `extends` naming a package is not followed.
fn ts_options(p: &Project, rel: &str) -> Option<TsConfig> {
    let mut base_url: Option<String> = None;
    let mut paths: Option<(TsPaths, String)> = None;
    let mut at = rel.to_string();
    let mut seen = HashSet::new();
    for _ in 0..8 {
        if !seen.insert(at.clone()) {
            break;
        }
        let v = read_manifest(p, &at).and_then(|s| jsonc(&s))?;
        let dir = dir_of(&at).to_string();
        let opts = &v["compilerOptions"];
        if base_url.is_none() {
            base_url = opts["baseUrl"].as_str().and_then(|b| normalize(&join(&dir, b)));
        }
        if paths.is_none() {
            if let Some(obj) = opts["paths"].as_object() {
                let mut ps = Vec::new();
                for (k, targets) in obj {
                    let ts = targets
                        .as_array()
                        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                        .unwrap_or_default();
                    ps.push((k.clone(), ts));
                }
                paths = Some((ps, dir.clone()));
            }
        }
        let next = match v["extends"].as_str() {
            Some(e) if e.starts_with('.') => e,
            _ => break,
        };
        let mut next = normalize(&join(&dir, next))?;
        if !next.ends_with(".json") {
            next.push_str(".json");
        }
        at = next;
    }
    let (paths, paths_dir) = paths.unwrap_or_default();
    let paths_base = base_url.clone().unwrap_or(paths_dir);
    Some(TsConfig { dir: dir_of(rel).to_string(), base_url, paths, paths_base })
}

/// What a package.json `exports` / `imports` target gives under the
/// conditions of the importer (Node's PACKAGE_TARGET_RESOLVE).
enum PkgTarget {
    /// a path relative to the package (`./x.js`), `*` replaced
    Path(String),
    /// `null`: the subpath is excluded
    Null,
    /// no condition of an object matched
    NoMatch,
    /// a target that is no relative path (`../x`, a bare name)
    Invalid,
}

/// `v` under `conds`: an object's keys in the order written (the first that
/// is `default` or a condition the importer has, read on past one whose
/// value matches nothing), an array's first valid target.
fn pkg_target(v: &serde_json::Value, rest: &str, conds: &[&str], depth: usize) -> PkgTarget {
    if depth > 8 {
        return PkgTarget::Invalid;
    }
    match v {
        serde_json::Value::String(s) => {
            let ok = s.starts_with("./")
                && !s.split('/').any(|seg| seg == ".." || seg == "node_modules");
            if ok {
                PkgTarget::Path(s.replace('*', rest))
            } else {
                PkgTarget::Invalid
            }
        }
        serde_json::Value::Null => PkgTarget::Null,
        serde_json::Value::Array(a) => {
            let mut last = PkgTarget::Invalid;
            for t in a {
                match pkg_target(t, rest, conds, depth + 1) {
                    PkgTarget::Invalid => continue,
                    PkgTarget::Null => last = PkgTarget::Null,
                    other => return other,
                }
            }
            last
        }
        serde_json::Value::Object(o) => {
            for (k, t) in o {
                if k == "default" || conds.contains(&k.as_str()) {
                    match pkg_target(t, rest, conds, depth + 1) {
                        PkgTarget::NoMatch => continue,
                        other => return other,
                    }
                }
            }
            PkgTarget::NoMatch
        }
        _ => PkgTarget::Invalid,
    }
}

/// The conditions a module path is resolved under: `require` or `import`,
/// then `node`; a TypeScript importer reads `types` too.
fn js_conditions(p: &Project, f: usize, require: bool) -> Vec<&'static str> {
    let path = p.files.decl(f).path();
    let ts = [".ts", ".tsx", ".mts", ".cts"].iter().any(|e| path.ends_with(e));
    let mut c = Vec::new();
    if ts {
        c.push("types");
    }
    c.push(if require { "require" } else { "import" });
    c.push("node");
    c
}

/// A package's `exports` (its own value, as written) for `sub` (`.`,
/// `./x`): the exact key, else the pattern key of the longest prefix; a
/// value that is no map of subpaths is the map of `.`.
fn pkg_exports(exports: &serde_json::Value, sub: &str, conds: &[&str]) -> PkgTarget {
    let subpaths = exports.as_object().filter(|o| o.keys().any(|k| k.starts_with('.')));
    let Some(o) = subpaths else {
        return if sub == "." { pkg_target(exports, "", conds, 0) } else { PkgTarget::NoMatch };
    };
    let keys: Vec<(String, &serde_json::Value)> = o
        .iter()
        .filter(|(k, _)| k.matches('*').count() <= 1)
        .map(|(k, v)| (k.clone(), v))
        .collect();
    match match_pattern(&keys, sub) {
        Some((v, rest)) => pkg_target(v, &rest, conds, 0),
        None => PkgTarget::NoMatch,
    }
}

/// A key of `paths` or `imports` that `spec` matches, with what `*` stands
/// for: an exact key first, then the wildcard key of the longest prefix
/// (TypeScript's `matchPatternOrExact`).
fn match_pattern<'a, T>(keys: &'a [(String, T)], spec: &str) -> Option<(&'a T, String)> {
    if let Some((_, t)) = keys.iter().find(|(k, _)| !k.contains('*') && k == spec) {
        return Some((t, String::new()));
    }
    keys.iter()
        .filter_map(|(k, t)| {
            let (pre, post) = k.split_once('*')?;
            let rest = spec.strip_prefix(pre)?.strip_suffix(post)?;
            (spec.len() >= pre.len() + post.len()).then(|| (pre.len(), t, rest.to_string()))
        })
        .max_by_key(|(n, _, _)| *n)
        .map(|(_, t, rest)| (t, rest))
}

#[derive(Default)]
pub struct ModuleSystems {
    // Python
    py_parts: HashMap<Vec<String>, usize>,
    py_by_last: HashMap<String, Vec<Vec<String>>>,
    py_dirs: HashSet<String>,
    py_roots: HashSet<String>,
    // JS / TS
    tsconfigs: Vec<TsConfig>,
    pub(super) js_packages: Vec<(String, String)>,
    /// a package.json's directory -> its entry files (`types`, `typings`,
    /// `module`, `main`), as written
    js_entries: HashMap<String, Vec<String>>,
    /// a package.json's directory -> its `imports` (`#x` -> target, as
    /// written), the deepest directory first
    js_imports: Vec<(String, Vec<(String, serde_json::Value)>)>,
    /// a package.json's directory -> its `exports`, as written
    js_exports: HashMap<String, serde_json::Value>,
    // Go
    go_modules: Vec<(String, String)>,
    go_dirs: HashMap<String, Vec<usize>>,
    // Rust: file -> (root key, module path); (root key, module path) -> files
    rs_mod: HashMap<usize, (String, Vec<String>)>,
    rs_files: HashMap<(String, Vec<String>), Vec<usize>>,
    pub(super) rs_crates: HashMap<String, String>,
    /// The same by (workspace repository, name): two repositories may each
    /// have a crate of one name.
    pub(super) rs_crates_in: HashMap<(String, String), String>,
    // Cargo manifest directory -> edition 2015 (absence of `edition` included)
    rs_2015: Vec<(String, bool)>,
    // Swift: file -> module; module -> files
    swift_module: HashMap<usize, String>,
    swift_files: HashMap<String, Vec<usize>>,
}

fn read_manifest(p: &Project, rel: &str) -> Option<String> {
    let abs = p.manifests.iter().find(|(r, _)| r == rel).map(|(_, a)| a.clone())?;
    std::fs::read_to_string(abs).ok()
}

/// JSON with comments and trailing commas (tsconfig.json) as plain JSON.
fn jsonc(src: &str) -> Option<serde_json::Value> {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        let c = b[i] as char;
        if in_str {
            out.push(c);
            if c == '\\' && i + 1 < b.len() {
                out.push(b[i + 1] as char);
                i += 2;
                continue;
            }
            if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
        } else if c == '/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if c == '/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
        } else {
            out.push(c);
            i += 1;
        }
    }
    // trailing commas
    let mut cleaned = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    for (k, &c) in chars.iter().enumerate() {
        if c == ',' {
            let next = chars[k + 1..].iter().find(|x| !x.is_whitespace());
            if matches!(next, Some('}') | Some(']')) {
                continue;
            }
        }
        cleaned.push(c);
    }
    serde_json::from_str(&cleaned).ok()
}

/// The first `"…"` after `key` in `src` (Package.swift arguments).
fn quoted_after(src: &str, key: &str) -> Option<String> {
    let at = src.find(key)? + key.len();
    let rest = &src[at..];
    let open = rest.find('"')?;
    if rest[..open].trim() != "" {
        return None;
    }
    let close = rest[open + 1..].find('"')?;
    Some(rest[open + 1..open + 1 + close].to_string())
}

/// `key = "value"` of a TOML section, crudely (Cargo.toml `[package] name`).
fn toml_value(src: &str, section: &str, key: &str) -> Option<String> {
    let mut current = String::new();
    for line in src.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            current = t.trim_matches(|c| c == '[' || c == ']').trim().to_string();
            continue;
        }
        if current != section {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            if k.trim() == key {
                // (a quoted value ends at its closing quote: `"2021"  # note`)
                let v = v.trim();
                let v = match v.chars().next() {
                    Some(q @ ('"' | '\'')) => v[1..].find(q).map_or(v, |end| &v[..end + 2]),
                    _ => v,
                };
                return Some(v.trim_matches('"').trim_matches('\'').to_string());
            }
        }
    }
    None
}

/// A Cargo `edition` value that is the 2015 edition (or none this engine knows).
fn edition_2015(edition: &str) -> bool {
    !matches!(edition, "2018" | "2021" | "2024")
}

impl ModuleSystems {
    pub fn build(p: &Project) -> ModuleSystems {
        let mut m = ModuleSystems::default();
        // Rust crates whose root file the manifest names (`[[bin]] path =
        // "crates/core/main.rs"`): its directory and the file
        let mut rs_roots: Vec<(String, String)> = Vec::new();
        // Cargo manifests: the edition a workspace gives its members, and the
        // crates that take theirs from it
        let mut rs_workspace_editions: Vec<(String, bool)> = Vec::new();
        let mut rs_inherited: Vec<String> = Vec::new();
        for (rel, _) in &p.manifests {
            let base = rel.rsplit('/').next().unwrap_or(rel);
            let dir = dir_of(rel).to_string();
            if PY_ROOT_MARKERS.contains(&base) {
                m.py_roots.insert(dir.clone());
            }
            match base {
                "go.mod" => {
                    if let Some(src) = read_manifest(p, rel) {
                        if let Some(line) =
                            src.lines().find(|l| l.trim_start().starts_with("module "))
                        {
                            let module =
                                line.trim_start()[7..].trim().trim_matches('"').to_string();
                            m.go_modules.push((module, dir.clone()));
                        }
                    }
                }
                "tsconfig.json" | "jsconfig.json" => {
                    if let Some(ts) = ts_options(p, rel) {
                        m.tsconfigs.push(ts);
                    }
                }
                "package.json" => {
                    if let Some(v) = read_manifest(p, rel)
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    {
                        if let Some(name) = v["name"].as_str() {
                            m.js_packages.push((name.to_string(), dir.clone()));
                        }
                        let entries: Vec<String> = ["types", "typings", "module", "main"]
                            .iter()
                            .filter_map(|k| v[*k].as_str().map(String::from))
                            .collect();
                        if !entries.is_empty() {
                            m.js_entries.insert(dir.clone(), entries);
                        }
                        if let Some(obj) = v["imports"].as_object() {
                            let imports: Vec<(String, serde_json::Value)> = obj
                                .iter()
                                .filter(|(k, _)| k.starts_with('#'))
                                .map(|(k, t)| (k.clone(), t.clone()))
                                .collect();
                            if !imports.is_empty() {
                                m.js_imports.push((dir.clone(), imports));
                            }
                        }
                        if !v["exports"].is_null() {
                            m.js_exports.insert(dir.clone(), v["exports"].clone());
                        }
                    }
                }
                "Cargo.toml" => {
                    if let Some(src) = read_manifest(p, rel) {
                        if let Some(e) = toml_value(&src, "workspace.package", "edition") {
                            rs_workspace_editions.push((dir.clone(), edition_2015(&e)));
                        }
                        // (a virtual manifest, `[workspace]` alone, is no crate)
                        if toml_value(&src, "package", "name").is_some() {
                            match toml_value(&src, "package", "edition") {
                                Some(e) if e.starts_with('{') && e.contains("workspace") => {
                                    rs_inherited.push(dir.clone());
                                }
                                Some(e) => m.rs_2015.push((dir.clone(), edition_2015(&e))),
                                None if toml_value(&src, "package", "edition.workspace")
                                    .is_some_and(|v| v == "true") =>
                                {
                                    rs_inherited.push(dir.clone());
                                }
                                // rustc's default without an `edition` key
                                None => m.rs_2015.push((dir.clone(), true)),
                            }
                        }
                        let name = toml_value(&src, "lib", "name")
                            .or_else(|| toml_value(&src, "package", "name"));
                        if let Some(name) = name {
                            let key = if dir.is_empty() {
                                "src".to_string()
                            } else {
                                format!("{dir}/src")
                            };
                            let name = name.replace('-', "_");
                            m.rs_crates_in.insert(
                                (p.repo_of_path(&dir).to_string(), name.clone()),
                                key.clone(),
                            );
                            m.rs_crates.insert(name, key);
                        }
                        for section in ["lib", "bin"] {
                            let Some(path) = toml_value(&src, section, "path") else { continue };
                            let full = if dir.is_empty() { path } else { format!("{dir}/{path}") };
                            let at = dir_of(&full).to_string();
                            let conventional = at.rsplit('/').next().is_some_and(|d| {
                                matches!(d, "src" | "tests" | "examples" | "benches" | "bin")
                            });
                            if full.ends_with(".rs") && !at.is_empty() && !conventional {
                                rs_roots.push((at, full));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // `edition.workspace = true`: the edition `[workspace.package]` states in
        // the nearest manifest at or above the crate. A workspace root outside
        // the project says nothing; a crate that inherits is no 2015 crate
        // then (inheritance is younger than the 2021 edition).
        for dir in rs_inherited {
            let old = rs_workspace_editions
                .iter()
                .filter(|(ws, _)| ws.is_empty() || dir == *ws || dir.starts_with(&format!("{ws}/")))
                .max_by_key(|(ws, _)| ws.len())
                .is_some_and(|(_, old)| *old);
            m.rs_2015.push((dir, old));
        }
        m.go_modules.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
        m.tsconfigs.sort_by_key(|t| std::cmp::Reverse(t.dir.len()));
        m.js_imports.sort_by_key(|(dir, _)| std::cmp::Reverse(dir.len()));
        let swift_pkgs: Vec<String> = p
            .manifests
            .iter()
            .filter(|(r, _)| r.ends_with("Package.swift"))
            .map(|(r, _)| dir_of(r).to_string())
            .collect();
        // targets with their own `path:` (`.target(name: "X", path: "Source")`)
        let mut swift_targets: Vec<(String, String)> = Vec::new();
        for (rel, _) in p.manifests.iter().filter(|(r, _)| r.ends_with("Package.swift")) {
            let Some(src) = read_manifest(p, rel) else { continue };
            let dir = dir_of(rel);
            for chunk in src.split(".target(").chain(src.split(".testTarget(")).skip(1) {
                let name = quoted_after(chunk, "name:");
                let path = quoted_after(chunk.split(".target(").next().unwrap_or(chunk), "path:");
                if let Some(name) = name {
                    let path = path.unwrap_or_else(|| format!("Sources/{name}"));
                    swift_targets.push((join(dir, &path), name));
                }
            }
        }
        swift_targets.sort_by_key(|(d, _)| std::cmp::Reverse(d.len()));
        swift_targets.dedup();
        for (fi, f) in p.files.iter().enumerate() {
            let Some(lang) = f.lang else { continue };
            let path = f.path.as_str();
            match lang {
                Lang::Python => {
                    let stem = path.rsplit_once('.').map(|x| x.0).unwrap_or(path);
                    let mut parts: Vec<String> = stem.split('/').map(String::from).collect();
                    if parts.last().is_some_and(|x| x == "__init__") {
                        parts.pop();
                    }
                    if let Some(last) = parts.last() {
                        m.py_by_last.entry(last.clone()).or_default().push(parts.clone());
                    }
                    // a .py next to a .pyi: the module is the .py; a package
                    // before a module of its name in one directory
                    // (`pkg/__init__.py` over `pkg.py`: FileFinder looks for
                    // the directory first)
                    let package = stem.ends_with("__init__");
                    match m.py_parts.entry(parts) {
                        std::collections::hash_map::Entry::Vacant(v) => {
                            v.insert(fi);
                        }
                        std::collections::hash_map::Entry::Occupied(mut o) => {
                            let had = p.files[*o.get()].path.rsplit_once('.').map(|x| x.0);
                            if package && !had.is_some_and(|h| h.ends_with("__init__")) {
                                o.insert(fi);
                            }
                        }
                    }
                    let mut d = dir_of(path);
                    while !d.is_empty() {
                        m.py_dirs.insert(d.to_string());
                        d = dir_of(d);
                    }
                }
                Lang::Go => m.go_dirs.entry(dir_of(path).to_string()).or_default().push(fi),
                Lang::Rust => {
                    let named = rs_roots
                        .iter()
                        .filter(|(dir, _)| path.starts_with(&format!("{dir}/")))
                        .max_by_key(|(dir, _)| dir.len())
                        .filter(|(dir, _)| {
                            // (a crate of its own below it keeps its own root)
                            !path[dir.len() + 1..].split('/').any(|d| d == "src")
                        });
                    let (key, modpath) = match named {
                        Some((dir, root)) => {
                            let mut module: Vec<String> = path[dir.len() + 1..]
                                .split('/')
                                .map(|s| s.trim_end_matches(".rs").to_string())
                                .collect();
                            if path == root || module.last().is_some_and(|m| m == "mod") {
                                module.pop();
                            }
                            (dir.clone(), module)
                        }
                        None => rust_module_path(path),
                    };
                    m.rs_files.entry((key.clone(), modpath.clone())).or_default().push(fi);
                    m.rs_mod.insert(fi, (key, modpath));
                }
                Lang::Swift => {
                    let by_target = swift_targets
                        .iter()
                        .find(|(d, _)| path.starts_with(&format!("{d}/")))
                        .map(|(_, n)| n.clone());
                    let module = by_target
                        .or_else(|| {
                            swift_pkgs.iter().find_map(|pkg| {
                                let pre =
                                    if pkg.is_empty() { String::new() } else { format!("{pkg}/") };
                                let rest = path.strip_prefix(&pre)?;
                                let mut it = rest.split('/');
                                match (it.next(), it.next()) {
                                    (Some("Sources" | "Tests"), Some(m)) => Some(m.to_string()),
                                    _ => None,
                                }
                            })
                        })
                        .unwrap_or_default();
                    m.swift_files.entry(module.clone()).or_default().push(fi);
                    m.swift_module.insert(fi, module);
                }
                _ => {}
            }
        }
        // `#[path]` changes both the file a declaration selects and the logical
        // module path of that file. An outlined module directly in `util.rs`
        // is relative to src/, while one in its inline `mod inner` is relative
        // to src/util/inner/; `inline` is exactly that extra directory chain.
        let mut moves = Vec::new();
        for (fi, f) in p.files.iter().enumerate() {
            if f.lang != Some(Lang::Rust) {
                continue;
            }
            let Some((key, modpath)) = m.rs_mod.get(&fi).cloned() else { continue };
            for (inline, name, explicit) in &f.module_paths {
                let dir = inline.iter().fold(dir_of(&f.path).to_string(), |d, part| join(&d, part));
                let Some(target_path) = normalize(&join(&dir, explicit)) else { continue };
                let Some(&target) = p.by_path.get(target_path.as_str()) else { continue };
                let mut logical = modpath.clone();
                logical.extend(inline.iter().cloned());
                logical.push(name.clone());
                moves.push((target, key.clone(), logical));
            }
        }
        for (target, key, logical) in moves {
            if let Some((old_key, old_path)) = m.rs_mod.remove(&target) {
                if let Some(files) = m.rs_files.get_mut(&(old_key.clone(), old_path.clone())) {
                    files.retain(|&f| f != target);
                    if files.is_empty() {
                        m.rs_files.remove(&(old_key, old_path));
                    }
                }
            }
            // A conventional `c.rs` beside `#[path = "other.rs"] mod c;`
            // is not a second definition of c: only the selected file is.
            if let Some(existing) = m.rs_files.remove(&(key.clone(), logical.clone())) {
                for old in existing {
                    if old != target {
                        m.rs_mod.remove(&old);
                    }
                }
            }
            m.rs_files.insert((key.clone(), logical.clone()), vec![target]);
            m.rs_mod.insert(target, (key, logical));
        }
        m
    }

    /// A Rust file's crate and module path in it.
    pub(super) fn rust_module(&self, f: usize) -> Option<(&str, &[String])> {
        self.rs_mod.get(&f).map(|(k, path)| (k.as_str(), path.as_slice()))
    }

    pub fn crate_of(&self, f: usize) -> Option<&str> {
        self.rs_mod.get(&f).map(|(k, _)| k.as_str())
    }

    pub(super) fn rust_2015(&self, p: &Project, f: usize) -> bool {
        let path = p.files.decl(f).path();
        self.rs_2015
            .iter()
            .filter(|(dir, _)| {
                dir.is_empty() || path == dir || path.starts_with(&format!("{dir}/"))
            })
            .max_by_key(|(dir, _)| dir.len())
            .map(|(_, old)| *old)
            // rustc's default edition is 2015, also without a Cargo manifest.
            .unwrap_or(true)
    }
}

/// A Rust file's root key and module path: `crate/src/a/b.rs` -> (`crate/src`,
/// [a, b]); `src/lib.rs`, `src/main.rs` and `a/mod.rs` stand for their
/// directory's module.
fn rust_module_path(path: &str) -> (String, Vec<String>) {
    let parts: Vec<&str> = path.split('/').collect();
    let root_at = parts
        .iter()
        .rposition(|p| matches!(*p, "src" | "tests" | "examples" | "benches"))
        .unwrap_or(0);
    let (key, rest) =
        if parts.len() > 1 && matches!(parts[root_at], "src" | "tests" | "examples" | "benches") {
            (parts[..=root_at].join("/"), &parts[root_at + 1..])
        } else {
            (dir_of(path).to_string(), &parts[parts.len() - 1..])
        };
    let mut module: Vec<String> =
        rest.iter().map(|s| s.trim_end_matches(".rs").to_string()).collect();
    if module.first().is_some_and(|m| m == "bin") && module.len() == 2 {
        module.clear();
    }
    if module.last().is_some_and(|m| matches!(m.as_str(), "mod" | "lib" | "main")) {
        module.pop();
    }
    (key, module)
}

// ---- Python ---------------------------------------------------------------

fn py_package(p: &Project, dir: &str) -> bool {
    let pre = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    p.by_path.contains_key(format!("{pre}__init__.py").as_str())
        || p.by_path.contains_key(format!("{pre}__init__.pyi").as_str())
}

fn py_root_like(p: &Project, dir: &str, importer: &str) -> bool {
    dir.is_empty()
        || importer.starts_with(&format!("{dir}/"))
        || PY_ROOT_DIRS.contains(&dir.rsplit('/').next().unwrap_or(dir).to_lowercase().as_str())
        || p.modsys.py_roots.contains(dir)
}

fn py_resolve(p: &Project, f: usize, module: &str) -> ModRes {
    let level = module.chars().take_while(|c| *c == '.').count();
    let dotted: Vec<String> =
        module[level..].split('.').filter(|s| !s.is_empty()).map(String::from).collect();
    let importer = p.files.decl(f).path().as_str();
    let m = &p.modsys;
    if level > 0 {
        let mut base: Vec<String> =
            dir_of(importer).split('/').filter(|s| !s.is_empty()).map(String::from).collect();
        if level - 1 > base.len() {
            return ModRes::Missing;
        }
        base.truncate(base.len() - (level - 1));
        base.extend(dotted);
        if let Some(&fi) = m.py_parts.get(&base) {
            return ModRes::Target(Target::Module(vec![fi]));
        }
        let d = base.join("/");
        return if m.py_dirs.contains(&d) {
            ModRes::Target(Target::Dir(d))
        } else {
            ModRes::Missing
        };
    }
    let Some(last) = dotted.last() else { return ModRes::Missing };
    let n = dotted.len();
    let mut found = Vec::new();
    for parts in m.py_by_last.get(last).into_iter().flatten() {
        if parts.len() < n || parts[parts.len() - n..] != dotted[..] {
            continue;
        }
        let root = parts[..parts.len() - n].join("/");
        if !py_package(p, &root) && (n > 1 || py_root_like(p, &root, importer)) {
            found.push(m.py_parts[parts]);
        }
    }
    found.sort();
    found.dedup();
    // In a workspace a module of the importer's own repository is the one
    // meant; another repository's counts only as a package of its own
    // (`common_lib.models`), never as a loose module (`utils`).
    if found.iter().any(|g| p.repo[*g] != p.repo[f]) {
        if found.iter().any(|g| p.repo[*g] == p.repo[f]) {
            found.retain(|g| p.repo[*g] == p.repo[f]);
        } else {
            found.retain(|g| {
                let parts = py_file_parts(p, *g);
                n > 1 && py_package(p, &parts[..parts.len() + 1 - n].join("/"))
            });
        }
    }
    match found.len() {
        1 => ModRes::Target(Target::Module(found)),
        0 => {
            // a namespace package: a directory of modules with no __init__.py
            let tail = dotted.join("/");
            let mut dirs: Vec<&String> = m
                .py_dirs
                .iter()
                .filter(|d| {
                    (*d == &tail || d.ends_with(&format!("/{tail}")))
                        && py_root_like(
                            p,
                            d[..d.len() - tail.len()].trim_end_matches('/'),
                            importer,
                        )
                        && !py_package(p, d.as_str())
                })
                .collect();
            // in a workspace, a namespace package of another repository
            // is never the importer's
            dirs.retain(|d| p.repo_of_path(d) == p.repo[f]);
            if dirs.len() == 1 {
                ModRes::Target(Target::Dir(dirs[0].clone()))
            } else {
                ModRes::Ext(dotted.join("."))
            }
        }
        _ => ModRes::Missing,
    }
}

fn py_file_parts(p: &Project, f: usize) -> Vec<String> {
    let path = &p.files.decl(f).path();
    let stem = path.rsplit_once('.').map(|x| x.0).unwrap_or(path);
    let mut parts: Vec<String> = stem.split('/').map(String::from).collect();
    if parts.last().is_some_and(|x| x == "__init__") {
        parts.pop();
    }
    parts
}

/// A Python module's child module, or a Rust module's child module.
pub fn submodule(p: &Project, files: &[usize], name: &str) -> Option<Target> {
    let &f = files.first()?;
    match p.family[f]? {
        Family::Python => {
            let path = &p.files.decl(f).path();
            if !path.ends_with("__init__.py") && !path.ends_with("__init__.pyi") {
                return None;
            }
            let mut parts = py_file_parts(p, f);
            parts.push(name.to_string());
            if let Some(&g) = p.modsys.py_parts.get(&parts) {
                return Some(Target::Module(vec![g]));
            }
            let d = parts.join("/");
            p.modsys.py_dirs.contains(&d).then_some(Target::Dir(d))
        }
        Family::Rust => {
            let (key, path) = p.modsys.rs_mod.get(&f)?;
            let mut child = path.clone();
            child.push(name.to_string());
            p.modsys.rs_files.get(&(key.clone(), child)).map(|fs| Target::Module(fs.clone()))
        }
        _ => None,
    }
}

/// A file-backed `mod` declared inside a Rust inline `mod` block.
pub fn inline_submodule(p: &Project, ns: DefRef, name: &str) -> Option<Target> {
    if p.family[ns.0] != Some(Family::Rust) {
        return None;
    }
    let (key, path) = p.modsys.rs_mod.get(&ns.0)?;
    let mut child = path.clone();
    let mut at = Some(ns.1);
    while let Some(i) = at {
        let d = p.def((ns.0, i));
        if d.kind == DefKind::Namespace {
            child.push(d.name.clone());
        }
        at = d.parent;
    }
    // The walk above went from the innermost namespace outwards.
    let file_len = path.len();
    child[file_len..].reverse();
    child.push(name.to_string());
    p.modsys.rs_files.get(&(key.clone(), child)).map(|fs| Target::Module(fs.clone()))
}

pub fn dir_member(p: &Project, dir: &str, name: &str) -> Option<Target> {
    let mut parts: Vec<String> = dir.split('/').map(String::from).collect();
    parts.push(name.to_string());
    if let Some(&g) = p.modsys.py_parts.get(&parts) {
        return Some(Target::Module(vec![g]));
    }
    let d = parts.join("/");
    p.modsys.py_dirs.contains(&d).then_some(Target::Dir(d))
}

// ---- JS / TS --------------------------------------------------------------

fn js_file(p: &Project, base: &str) -> Option<usize> {
    js_file_in(p, base, 0)
}

fn js_file_in(p: &Project, base: &str, depth: usize) -> Option<usize> {
    let base = normalize(base)?;
    let is_js = |i: usize| p.family[i] == Some(Family::Ecma);
    if let Some(&i) = p.by_path.get(base.as_str()) {
        if is_js(i) {
            return Some(i);
        }
    }
    // `./x.mjs` written in TypeScript names `x.mts`, `./x.cjs` `x.cts`,
    // `./x.js` `x.ts` (TypeScript's extension substitution, before any other)
    let substituted: &[(&str, &[&str])] = &[
        (".mjs", &[".mts", ".d.mts"]),
        (".cjs", &[".cts", ".d.cts"]),
        (".js", &[".ts", ".tsx", ".d.ts"]),
        (".jsx", &[".tsx", ".d.ts"]),
    ];
    for (js, tss) in substituted {
        if let Some(stem) = base.strip_suffix(js) {
            for ext in *tss {
                if let Some(&i) = p.by_path.get(format!("{stem}{ext}").as_str()) {
                    if is_js(i) {
                        return Some(i);
                    }
                }
            }
            break;
        }
    }
    let stripped = [".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx"]
        .iter()
        .find_map(|e| base.strip_suffix(e))
        .unwrap_or(&base)
        .to_string();
    for cand in [&base, &stripped] {
        for ext in JS_EXTS {
            if let Some(&i) = p.by_path.get(format!("{cand}{ext}").as_str()) {
                if is_js(i) {
                    return Some(i);
                }
            }
        }
    }
    // a directory with a package.json: the entry it names, before `index`
    if depth < 2 {
        if let Some(entries) = p.modsys.js_entries.get(base.as_str()) {
            for e in entries {
                if let Some(i) = js_file_in(p, &join(&base, e), depth + 1) {
                    return Some(i);
                }
            }
        }
    }
    for ext in JS_EXTS {
        let idx =
            if base.is_empty() { format!("index{ext}") } else { format!("{base}/index{ext}") };
        if let Some(&i) = p.by_path.get(idx.as_str()) {
            if is_js(i) {
                return Some(i);
            }
        }
    }
    None
}

/// A directory as a module (`./m/`): the entry its package.json names,
/// else its `index`.
fn js_index(p: &Project, dir: &str) -> Option<usize> {
    let dir = normalize(dir)?;
    for e in p.modsys.js_entries.get(dir.as_str()).into_iter().flatten() {
        if let Some(i) = js_file_in(p, &join(&dir, e), 1) {
            return Some(i);
        }
    }
    JS_EXTS.iter().find_map(|ext| {
        let idx = if dir.is_empty() { format!("index{ext}") } else { format!("{dir}/index{ext}") };
        p.by_path.get(idx.as_str()).copied().filter(|&i| p.family[i] == Some(Family::Ecma))
    })
}

/// What a JS / TS module path written in file `f` names.
pub(super) fn js_spec(p: &Project, f: usize, spec: &str) -> ModRes {
    js_resolve(p, f, spec, false)
}

/// The file a relative JS / TS module path written in file `from` names.
pub(super) fn js_relative(p: &Project, from: &str, spec: &str) -> Option<usize> {
    js_file(p, &join(dir_of(from), spec))
}

fn js_package_root(spec: &str) -> String {
    let spec = spec.strip_prefix("node:").unwrap_or(spec);
    let mut it = spec.split('/');
    match it.next() {
        Some(scope) if scope.starts_with('@') => match it.next() {
            Some(name) => format!("{scope}/{name}"),
            None => scope.to_string(),
        },
        Some(name) => name.to_string(),
        None => spec.to_string(),
    }
}

fn join(dir: &str, rel: &str) -> String {
    if dir.is_empty() {
        rel.to_string()
    } else {
        format!("{dir}/{rel}")
    }
}

/// The ambient module a project file declares under `spec` (`declare
/// module 'spec' { … }` at the top of a script, or of a `.d.ts`), which is
/// no augmentation of a file: the first of several.
fn js_ambient_module(p: &Project, spec: &str) -> Option<DefRef> {
    for quoted in [format!("'{spec}'"), format!("\"{spec}\"")] {
        let key = super::qual_key(Family::Ecma, &quoted);
        let found = p.by_qual.get(&key).into_iter().flatten().copied().find(|r| {
            p.family[r.0] == Some(Family::Ecma)
                && p.def(*r).kind == DefKind::Namespace
                && p.def(*r).parent.is_none()
        });
        if found.is_some() {
            return found;
        }
    }
    None
}

fn js_resolve(p: &Project, f: usize, spec: &str, require: bool) -> ModRes {
    let importer = p.files.decl(f).path().as_str();
    if spec.starts_with('.') {
        // `./m/`: the directory, never the file `m.js`
        let at = join(dir_of(importer), spec);
        let found = match at.strip_suffix('/') {
            Some(dir) => js_index(p, dir),
            None => js_file(p, &at),
        };
        return match found {
            Some(i) => ModRes::Target(Target::Module(vec![i])),
            None => ModRes::Missing,
        };
    }
    // `declare module 'x' { … }` written in a file of the project: the
    // compiler asks the ambient modules before any file (checker
    // `resolveExternalModule`)
    if let Some(d) = js_ambient_module(p, spec) {
        return ModRes::Target(Target::Def(d));
    }
    // the nearest tsconfig / jsconfig above the importer
    for ts in &p.modsys.tsconfigs {
        if !(ts.dir.is_empty() || importer.starts_with(&format!("{}/", ts.dir))) {
            continue;
        }
        // (the exact pattern, else the longest prefix; its targets in order)
        if let Some((targets, rest)) = match_pattern(&ts.paths, spec) {
            for t in targets {
                if let Some(i) = js_file(p, &join(&ts.paths_base, &t.replace('*', &rest))) {
                    return ModRes::Target(Target::Module(vec![i]));
                }
            }
        }
        if let Some(base) = &ts.base_url {
            if let Some(i) = js_file(p, &join(base, spec)) {
                return ModRes::Target(Target::Module(vec![i]));
            }
        }
        break;
    }
    // `#x`: the `imports` of the nearest package.json above the importer
    if spec.starts_with('#') {
        for (dir, imports) in &p.modsys.js_imports {
            if !(dir.is_empty() || importer.starts_with(&format!("{dir}/"))) {
                continue;
            }
            let conds = js_conditions(p, f, require);
            let keys: Vec<(String, &serde_json::Value)> =
                imports.iter().map(|(k, v)| (k.clone(), v)).collect();
            if let Some((target, rest)) = match_pattern(&keys, spec) {
                if let PkgTarget::Path(t) = pkg_target(target, &rest, &conds, 0) {
                    if let Some(i) = js_file(p, &join(dir, &t)) {
                        return ModRes::Target(Target::Module(vec![i]));
                    }
                }
            }
            return ModRes::Missing;
        }
    }
    // a workspace package of the repository
    let root = js_package_root(spec);
    // (two repositories of a workspace may each have a package of the name:
    // the importer's own first)
    let mut packages: Vec<&(String, String)> =
        p.modsys.js_packages.iter().filter(|(name, _)| *name == root).collect();
    packages.sort_by_key(|(_, dir)| p.repo_of_path(dir) != p.repo[f]);
    for (name, dir) in packages {
        if *name == root {
            let rest = spec[root.len()..].trim_start_matches('/');
            // a package with `exports` gives only what they map
            if let Some(exports) = p.modsys.js_exports.get(dir.as_str()) {
                let sub = if rest.is_empty() { ".".to_string() } else { format!("./{rest}") };
                let conds = js_conditions(p, f, require);
                if let PkgTarget::Path(t) = pkg_exports(exports, &sub, &conds) {
                    if let Some(i) = js_file(p, &join(dir, &t)) {
                        return ModRes::Target(Target::Module(vec![i]));
                    }
                }
                // (a path the exports do not give is no file of the
                // package: what it names is nothing of the project's)
                return ModRes::Ext(root);
            }
            let cands: Vec<String> = if rest.is_empty() {
                ["src/index", "index", "lib/index", "src/main", "main"]
                    .iter()
                    .map(|x| join(dir, x))
                    .collect()
            } else {
                vec![join(dir, rest), join(dir, &format!("src/{rest}"))]
            };
            if let Some(i) = cands.iter().find_map(|c| js_file(p, c)) {
                return ModRes::Target(Target::Module(vec![i]));
            }
        }
    }
    // `@/x`, `~/x`: the source root
    if let Some(rest) = spec.strip_prefix("@/").or_else(|| spec.strip_prefix("~/")) {
        for base in ["src", ""] {
            if let Some(i) = js_file(p, &join(base, rest)) {
                return ModRes::Target(Target::Module(vec![i]));
            }
        }
        return ModRes::Missing;
    }
    if spec.starts_with('/') || spec.starts_with('#') {
        return ModRes::Missing;
    }
    ModRes::Ext(root)
}

// ---- Go -------------------------------------------------------------------

fn go_resolve(p: &Project, f: usize, path: &str) -> ModRes {
    // (the longest module path first; of one path in two repositories of a
    // workspace, the importer's own)
    let mut modules: Vec<&(String, String)> = p.modsys.go_modules.iter().collect();
    modules.sort_by_key(|(module, dir)| {
        (std::cmp::Reverse(module.len()), p.repo_of_path(dir) != p.repo[f])
    });
    for (module, dir) in modules {
        let rest = if path == module {
            ""
        } else if let Some(r) = path.strip_prefix(&format!("{module}/")) {
            r
        } else {
            continue;
        };
        let d = join(dir, rest);
        let files: Vec<usize> = p
            .modsys
            .go_dirs
            .get(&d)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&i| !p.files.decl(i).path().ends_with("_test.go"))
            .collect();
        return if files.is_empty() {
            ModRes::Missing
        } else {
            ModRes::Target(Target::Module(files))
        };
    }
    ModRes::Ext(path.to_string())
}

// ---- namespaces (JVM, C#, PHP) ---------------------------------------------

pub(crate) fn ns_target(p: &Project, fam: Family, f: usize, name: &str) -> Option<Target> {
    // C# `using IntBox = Lib.Box<int>;`: the alias target is the generic
    // type of the written arity; its arguments are not part of its FQN.
    let (name, arity) = if fam == Family::CSharp {
        name.rfind('<')
            .filter(|_| name.ends_with('>'))
            .map(|at| {
                let args = &name[at + 1..name.len() - 1];
                (&name[..at], Some(args.split(',').count()))
            })
            .unwrap_or((name, None))
    } else {
        (name, None)
    };
    let dotted = name.replace('\\', ".").trim_start_matches('.').to_string();
    let is_package = p.namespaces.contains(&(fam, dotted.clone()));
    // (a Java `module com.acme { … }` in module-info.java declares no type:
    // where a package has the name, the import means the package)
    let mut cands: Vec<DefRef> = p
        .fqn
        .get(&dotted)
        .into_iter()
        .flatten()
        .copied()
        .filter(|r| {
            p.family[r.0] == Some(fam)
                && !(is_package && matches!(p.def(*r).kind, DefKind::Module | DefKind::Namespace))
                && arity.is_none_or(|n| p.def(*r).rare().type_params.len() == n)
        })
        .collect();
    // two repositories of a workspace defining one fully qualified name:
    // the importer's own
    if cands.iter().any(|r| p.repo[r.0] == p.repo[f]) {
        cands.retain(|r| p.repo[r.0] == p.repo[f]);
    }
    let found = p.best(cands);
    if let Some(d) = found {
        return Some(Target::Def(d));
    }
    // Kotlin `import lib.Repo.Companion.make`: the companion's members are
    // the class's
    if !is_package && fam == Family::Jvm {
        if let Some((outer, last)) = dotted.rsplit_once('.') {
            if let Some(Target::Def(c)) = ns_target(p, fam, f, outer) {
                if p.def(c).rare().companion.as_deref() == Some(last) {
                    return Some(Target::Def(c));
                }
            }
        }
    }
    is_package.then_some(Target::Ns(dotted))
}

// ---- Rust -----------------------------------------------------------------

/// The module above a Rust file's module.
pub fn rust_parent(p: &Project, f: usize) -> Option<Target> {
    let (key, path) = p.modsys.rs_mod.get(&f)?;
    let mut up = path.clone();
    up.pop()?;
    p.modsys.rs_files.get(&(key.clone(), up)).map(|fs| Target::Module(fs.clone()))
}

pub fn crate_root(p: &Project, f: usize) -> Option<Target> {
    let (key, _) = p.modsys.rs_mod.get(&f)?;
    p.modsys.rs_files.get(&(key.clone(), Vec::new())).map(|fs| Target::Module(fs.clone()))
}

fn rust_path(p: &Project, f: usize, segs: &[String]) -> ModRes {
    let Some((first, rest)) = segs.split_first() else {
        return ModRes::Target(Target::Module(vec![f]));
    };
    let (key, modpath) = match p.modsys.rs_mod.get(&f) {
        Some(x) => x.clone(),
        None => return ModRes::Missing,
    };
    let t = match first.as_str() {
        "crate" => match crate_root(p, f) {
            Some(t) => t,
            None => return ModRes::Missing,
        },
        "::" => {
            if p.modsys.rust_2015(p, f) {
                match crate_root(p, f) {
                    Some(t) => t,
                    None => return ModRes::Missing,
                }
            } else {
                // Since 2018, `::name` starts in the extern prelude.
                return rest.first().map(|s| ModRes::Ext(s.clone())).unwrap_or(ModRes::Missing);
            }
        }
        "self" => Target::Module(vec![f]),
        "super" => {
            let mut up = modpath.clone();
            let mut r = rest;
            up.pop();
            while r.first().is_some_and(|s| s == "super") {
                up.pop();
                r = &r[1..];
            }
            let files = p.modsys.rs_files.get(&(key.clone(), up)).cloned().unwrap_or_default();
            if files.is_empty() {
                return ModRes::Missing;
            }
            return walk(p, Target::Module(files), r);
        }
        name => {
            let here = Target::Module(vec![f]);
            if let Some(t) = p.member(&here, name, 0).map(|t| match &t {
                // (`agent` beside `fn agent()`: the module, as in `rust_segment`)
                Target::Def(r) if p.def(*r).kind.is_callable() => {
                    submodule(p, &[f], name).unwrap_or(t)
                }
                _ => t,
            }) {
                t
            } else if let Some(k) = p
                .modsys
                .rs_crates_in
                .get(&(p.repo[f].clone(), name.to_string()))
                .or_else(|| p.modsys.rs_crates.get(name))
            {
                match p.modsys.rs_files.get(&(k.clone(), Vec::new())) {
                    Some(fs) => Target::Module(fs.clone()),
                    None => return ModRes::Missing,
                }
            } else {
                return ModRes::Ext(name.to_string());
            }
        }
    };
    walk(p, t, rest)
}

/// Edition 2015: a `use` path starts at the crate root. A first name the
/// root does not have is a crate (`extern crate` puts it there, and the
/// engine reads no such binding): the project's own, or a library.
fn rust_2015_path(p: &Project, f: usize, segs: &[String]) -> ModRes {
    let mut rooted = vec!["crate".to_string()];
    rooted.extend(segs.iter().cloned());
    let found = rust_path(p, f, &rooted);
    if matches!(found, ModRes::Target(_)) {
        return found;
    }
    let Some((first, rest)) = segs.split_first() else { return found };
    if crate_root(p, f).is_some_and(|root| p.member(&root, first, 0).is_some()) {
        return found;
    }
    let krate = p
        .modsys
        .rs_crates_in
        .get(&(p.repo[f].clone(), first.clone()))
        .or_else(|| p.modsys.rs_crates.get(first.as_str()))
        .and_then(|k| p.modsys.rs_files.get(&(k.clone(), Vec::new())));
    match krate {
        Some(fs) => walk(p, Target::Module(fs.clone()), rest),
        None => ModRes::Ext(first.clone()),
    }
}

fn walk(p: &Project, mut t: Target, segs: &[String]) -> ModRes {
    for s in segs {
        match rust_segment(p, &t, s) {
            Some(x) => t = x,
            None => return ModRes::Missing,
        }
    }
    ModRes::Target(t)
}

/// One name of a Rust module path (what a `use` imports from, or a module it
/// imports): a module is in the type namespace, so a module of the name comes
/// before a function of it (`mod agent;` beside `pub fn agent()`:
/// `use crate::agent::Agent;` is the module's, r[names.namespaces.kinds]).
fn rust_segment(p: &Project, t: &Target, name: &str) -> Option<Target> {
    let found = p.member(t, name, 2);
    let callable = matches!(&found, Some(Target::Def(r)) if p.def(*r).kind.is_callable());
    if callable {
        if let Target::Module(files) = t {
            if let Some(sub) = submodule(p, files, name) {
                return Some(sub);
            }
        }
    }
    found
}

// ---- C / C++, Ruby, PHP files ------------------------------------------------

/// A file named by a path suffix, unique (or the one sharing the longest
/// directory prefix with the importer).
fn by_suffix(p: &Project, f: usize, rel: &str, fam: Family) -> Option<usize> {
    let want = format!("/{rel}");
    let cands: Vec<usize> = p
        .files
        .iter()
        .enumerate()
        .filter(|(i, x)| p.family[*i] == Some(fam) && (x.path == rel || x.path.ends_with(&want)))
        .map(|(i, _)| i)
        .collect();
    match cands.len() {
        0 => None,
        1 => Some(cands[0]),
        _ => {
            let here: Vec<&str> = p.files.decl(f).path().split('/').collect();
            let score = |i: &usize| {
                p.files.decl(*i).path().split('/').zip(&here).take_while(|(a, b)| a == *b).count()
            };
            let best = cands.iter().map(score).max()?;
            let top: Vec<usize> = cands.iter().copied().filter(|i| score(i) == best).collect();
            (top.len() == 1).then(|| top[0])
        }
    }
}

fn file_target(i: Option<usize>) -> ModRes {
    i.map(|i| ModRes::Target(Target::Module(vec![i]))).unwrap_or(ModRes::Missing)
}

/// What an import's module names, per language.
pub fn resolve_import(p: &Project, fam: Family, f: usize, imp: &ImportFact) -> ModRes {
    let importer = p.files.decl(f).path().as_str();
    match fam {
        Family::Python => py_resolve(p, f, &imp.module),
        Family::Ecma => js_resolve(p, f, &imp.module, imp.require),
        Family::Go => go_resolve(p, f, &imp.module),
        Family::Jvm | Family::CSharp => match ns_target(p, fam, f, &imp.module) {
            Some(t) => ModRes::Target(t),
            None if imp.module.is_empty() => ModRes::Missing,
            None => ModRes::Ext(imp.module.clone()),
        },
        Family::Php => {
            if imp.form == ImportForm::Module {
                let rel = imp.module.trim_start_matches('/');
                let cand = normalize(&join(dir_of(importer), rel))
                    .and_then(|c| p.by_path.get(c.as_str()).copied())
                    .or_else(|| p.by_path.get(rel).copied())
                    .or_else(|| by_suffix(p, f, rel, fam));
                return file_target(cand);
            }
            match ns_target(p, fam, f, &imp.module) {
                Some(t) => ModRes::Target(t),
                None if imp.module.is_empty() => ModRes::Target(Target::Ns(String::new())),
                None => ModRes::Ext(imp.module.clone()),
            }
        }
        Family::Rust => {
            let segs: Vec<String> =
                imp.module.split("::").filter(|s| !s.is_empty()).map(String::from).collect();
            let old = p.modsys.rust_2015(p, f);
            if segs.is_empty() && imp.form == ImportForm::From {
                // `use foo;`: foo is the thing imported, a module or a crate
                let name = imp.names.first().map(|n| n.0.clone()).unwrap_or_default();
                let found = if old {
                    rust_2015_path(p, f, std::slice::from_ref(&name))
                } else {
                    rust_path(p, f, std::slice::from_ref(&name))
                };
                return match found {
                    ModRes::Target(t) => ModRes::Target(Target::Module(match t {
                        Target::Module(fs) => fs,
                        _ => vec![f],
                    })),
                    other => other,
                };
            }
            if old
                && segs.first().is_some_and(|s| {
                    !matches!(s.as_str(), "crate" | "self" | "super" | "std" | "core" | "alloc")
                })
            {
                return rust_2015_path(p, f, &segs);
            }
            // (2018: `use m::f;` in `mod a { … }` is `a`'s own `m` first)
            if !old && !imp.within.is_empty() {
                let mut inner: Vec<String> = imp.within.clone();
                inner.extend(segs.iter().cloned());
                if let ModRes::Target(t) = walk(p, Target::Module(vec![f]), &inner) {
                    return ModRes::Target(t);
                }
            }
            rust_path(p, f, &segs)
        }
        Family::Ruby => {
            let m = imp.module.trim_end_matches(".rb");
            if !imp.system {
                return file_target(
                    normalize(&join(dir_of(importer), &format!("{m}.rb")))
                        .and_then(|c| p.by_path.get(c.as_str()).copied()),
                );
            }
            let cand = p
                .by_path
                .get(format!("lib/{m}.rb").as_str())
                .copied()
                .or_else(|| p.by_path.get(format!("{m}.rb").as_str()).copied())
                .or_else(|| by_suffix(p, f, &format!("lib/{m}.rb"), fam));
            match cand {
                Some(i) => ModRes::Target(Target::Module(vec![i])),
                None => ModRes::Ext(m.split('/').next().unwrap_or(m).to_string()),
            }
        }
        Family::Swift => match p.modsys.swift_files.get(&imp.module) {
            Some(fs) if !imp.module.is_empty() => ModRes::Target(Target::Module(fs.clone())),
            _ => ModRes::Ext(imp.module.clone()),
        },
        Family::C if p.files.decl(f).lang() == Some(Lang::ObjC) => objc_import(p, f, imp),
        Family::C => {
            let local = (!imp.system)
                .then(|| normalize(&join(dir_of(importer), &imp.module)))
                .flatten()
                .and_then(|c| p.by_path.get(c.as_str()).copied());
            match local.or_else(|| by_suffix(p, f, &imp.module, fam)) {
                Some(i) => ModRes::Target(Target::Module(vec![i])),
                None if imp.system => ModRes::Ext(imp.module.clone()),
                None => ModRes::Missing,
            }
        }
        // `require("a.b")`: `a/b.lua` or `a/b/init.lua` on `package.path`,
        // whose roots a project sets (`./?.lua`, `lua/`, `src/`): from the
        // root first, then a path ending so (Lua 5.4 §6.3)
        // `alias A.B`, `import A.B`: the module `defmodule A.B` defines,
        // wherever it is (Elixir's modules are named, not found by path)
        Family::Elixir => elixir_module(p, f, imp),
        Family::Lua => {
            let m = imp.module.replace('.', "/");
            let file = format!("{m}.lua");
            let init = format!("{m}/init.lua");
            let cand = p
                .by_path
                .get(file.as_str())
                .or_else(|| p.by_path.get(init.as_str()))
                .copied()
                .or_else(|| by_suffix(p, f, &file, fam))
                .or_else(|| by_suffix(p, f, &init, fam));
            match cand {
                Some(i) => ModRes::Target(Target::Module(vec![i])),
                None if m.is_empty() => ModRes::Missing,
                None => ModRes::Ext(imp.module.split('.').next().unwrap_or(&m).to_string()),
            }
        }
    }
}

/// What an Objective-C import names. A header is found as C finds one (a
/// quoted path from the importer's directory first, then by the end of its
/// path, as Xcode's header maps and a framework's `include/Fw/` do); a
/// `<Fw/X.h>` of a framework the project holds a directory of is its header
/// `X.h` (a framework's headers are copied flat), and of any other the
/// framework `Fw`, external (`UIKit` of `<UIKit/UIKit.h>`). `@import M.Sub;` is the umbrella header
/// `M/M.h` when the project has it, else the framework `M`, external.
fn objc_import(p: &Project, f: usize, imp: &ImportFact) -> ModRes {
    let fam = Family::C;
    if imp.system && crate::lang::objc::is_module_name(&imp.module) {
        let top = imp.module.split('.').next().unwrap_or(&imp.module);
        if top.is_empty() {
            return ModRes::Missing;
        }
        return match by_suffix(p, f, &format!("{top}/{top}.h"), fam) {
            Some(i) => ModRes::Target(Target::Module(vec![i])),
            None => ModRes::Ext(top.to_string()),
        };
    }
    let importer = p.files.decl(f).path().as_str();
    let local = (!imp.system)
        .then(|| normalize(&join(dir_of(importer), &imp.module)))
        .flatten()
        .and_then(|c| p.by_path.get(c.as_str()).copied());
    if let Some(i) = local.or_else(|| by_suffix(p, f, &imp.module, fam)) {
        return ModRes::Target(Target::Module(vec![i]));
    }
    if !imp.system {
        return ModRes::Missing;
    }
    let Some((fw, header)) = imp.module.split_once('/') else {
        return ModRes::Ext(imp.module.clone());
    };
    // (the project's own framework, a directory of its own: its headers are
    // copied flat into `Fw.framework/Headers`, so `<Fw/X.h>` is its `X.h`
    // wherever the sources keep it; ambiguous, it names nothing)
    let inner = format!("/{fw}/");
    let lead = format!("{fw}/");
    let own = p.files.iter().any(|x| x.path.starts_with(&lead) || x.path.contains(&inner));
    if own {
        return match by_suffix(p, f, header, fam) {
            Some(i) => ModRes::Target(Target::Module(vec![i])),
            None => ModRes::Missing,
        };
    }
    ModRes::Ext(fw.to_string())
}

/// The module an Elixir directive names. Its first segment is expanded
/// first, as the compiler does (`Macro.expand` of an alias): by the alias
/// in force where it is written (`alias MyApp.Accounts` then `alias
/// Accounts.User` is `MyApp.Accounts.User`), else by a module nested in one
/// around it (`defmodule A do defmodule B …` makes `B` `A.B` in `A`). A name
/// the project has modules under (`MyApp` of `MyApp.Repo`) and no module of
/// is the project's, unread; any other is external, under its first segment.
fn elixir_module(p: &Project, f: usize, imp: &ImportFact) -> ModRes {
    let name = elixir_expand(p, f, imp.byte, &imp.module);
    if let Some(r) = elixir_module_def(p, &name) {
        return ModRes::Target(Target::Def(r));
    }
    let first = name.split('.').next().unwrap_or(&name);
    if first.is_empty()
        || p.namespaces.contains(&(Family::Elixir, name.clone()))
        || p.namespaces.contains(&(Family::Elixir, first.to_string()))
    {
        return ModRes::Missing;
    }
    ModRes::Ext(first.to_string())
}

/// The project's Elixir module (`defmodule`, `defprotocol`, `defimpl`) of
/// a full name.
pub(crate) fn elixir_module_def(p: &Project, name: &str) -> Option<DefRef> {
    let found: Vec<DefRef> = p
        .by_qual
        .get(name)
        .into_iter()
        .flatten()
        .copied()
        .filter(|r| {
            p.family[r.0] == Some(Family::Elixir)
                && matches!(p.def(*r).kind, DefKind::Module | DefKind::Interface)
        })
        .collect();
    p.best(found)
}

/// The full name of a module written at `byte` of file `f`
/// (`elixir_aliases:expand`): `Elixir.A.B` is `A.B` as it stands; else the
/// first segment is expanded by the alias in force there (an `alias`, a
/// `require …, as:`, or a module nested in one around `byte` and defined
/// before it, the latest of them), and the rest is kept.
pub(crate) fn elixir_expand(p: &Project, f: usize, byte: usize, written: &str) -> String {
    if let Some(absolute) = written.strip_prefix("Elixir.") {
        return absolute.to_string();
    }
    let (head, rest) = match written.split_once('.') {
        Some((h, r)) => (h, Some(r)),
        None => (written, None),
    };
    let join_rest = |base: &str| match rest {
        Some(r) => format!("{base}.{r}"),
        None => base.to_string(),
    };
    let facts = p.files.decl(f);
    let in_force = |other: &ImportFact| {
        other.byte < byte && other.scope.is_none_or(|(lo, hi)| lo <= byte && byte < hi)
    };
    // (an alias does not expand itself: `alias Foo` binds `Foo` to `Foo`;
    // the module it names is expanded where it is written)
    let by_alias = facts
        .imports()
        .iter()
        .filter(|o| o.alias.as_deref() == Some(head) && in_force(o))
        .max_by_key(|o| o.byte)
        .map(|o| (o.byte, o));
    // (`defmodule Inner` in `Main` aliases `Inner` to `Main.Inner` in
    // `Main`, from its `defmodule` on; a dotted `Inner.Deep` its first
    // segment)
    let defs = facts.defs();
    let by_nesting = defs
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            matches!(d.kind, DefKind::Module | DefKind::Interface)
                && d.start_byte <= byte
                && byte < d.end_byte
        })
        .filter_map(|(i, around)| {
            let short = format!("{}.{head}", around.qualname);
            defs.iter()
                .find(|m| {
                    m.parent == Some(i)
                        && matches!(m.kind, DefKind::Module | DefKind::Interface)
                        && m.start_byte < byte
                        && (m.qualname == short
                            || m.qualname
                                .strip_prefix(short.as_str())
                                .is_some_and(|s| s.starts_with('.')))
                })
                .map(|m| (m.start_byte, short))
        })
        .max_by_key(|(b, _)| *b);
    match (by_alias, by_nesting) {
        (Some((ab, o)), nested) if nested.as_ref().is_none_or(|(nb, _)| ab > *nb) => {
            join_rest(&elixir_expand(p, f, o.byte, &o.module))
        }
        (_, Some((_, short))) => join_rest(&short),
        _ => written.to_string(),
    }
}

/// Whether an import makes all of its module's names visible.
pub fn is_star(fam: Family, imp: &ImportFact) -> bool {
    match fam {
        Family::C | Family::Swift => imp.form == ImportForm::Module,
        _ => false,
    }
}

/// The local names an import binds.
pub fn bindings(
    p: &Project,
    fam: Family,
    f: usize,
    imp: &ImportFact,
    t: &Target,
) -> Vec<(String, Bind)> {
    let mut out = Vec::new();
    match imp.form {
        ImportForm::Module => match fam {
            Family::Python => match &imp.alias {
                Some(a) => out.push((a.clone(), Bind::T(t.clone()))),
                None => {
                    // `import a.b.c` binds `a`
                    let first = imp.module.split('.').next().unwrap_or("").to_string();
                    let head = if first == imp.module {
                        t.clone()
                    } else {
                        match py_resolve(p, f, &first) {
                            ModRes::Target(x) => x,
                            ModRes::Ext(l) => Target::Ext(p.ext(&l, fam.ecosystem()), Vec::new()),
                            ModRes::Missing => return out,
                        }
                    };
                    out.push((first, Bind::T(head)));
                }
            },
            Family::Go => {
                let name = imp.alias.clone().unwrap_or_else(|| match t {
                    Target::Module(fs) => fs
                        .first()
                        .and_then(|&i| p.files.decl(i).package().clone())
                        .unwrap_or_else(|| go_last(&imp.module)),
                    _ => go_last(&imp.module),
                });
                if name != "_" {
                    out.push((name, Bind::T(t.clone())));
                }
            }
            // (Scala `import lib as l`: the package by another name)
            Family::Rust | Family::CSharp | Family::Ecma | Family::Jvm | Family::Lua => {
                // (Lua `require("m").f()`: the call is a name of its own, one
                // no identifier can spell, which the callee's path leads with)
                if fam == Family::Lua {
                    out.push((format!("require:{}", imp.module), Bind::T(t.clone())));
                }
                if let Some(a) = &imp.alias {
                    out.push((a.clone(), Bind::T(t.clone())));
                } else if fam == Family::Rust {
                    let last = imp.module.rsplit("::").next().unwrap_or("").to_string();
                    if !last.is_empty() {
                        out.push((last, Bind::T(t.clone())));
                    }
                }
            }
            _ => {}
        },
        ImportForm::From => {
            for (name, alias) in &imp.names {
                let local = alias.clone().unwrap_or_else(|| name.clone());
                if fam == Family::Rust && imp.module.is_empty() {
                    out.push((local, Bind::T(t.clone())));
                } else {
                    out.push((local, Bind::Member(t.clone(), name.clone())));
                }
            }
        }
        // `const m = await import('./m.js')`, `const { f } = await import(…)`
        ImportForm::Dynamic => {
            if let Some(a) = &imp.alias {
                out.push((a.clone(), Bind::T(t.clone())));
            }
            for (name, alias) in &imp.names {
                let local = alias.clone().unwrap_or_else(|| name.clone());
                out.push((local, Bind::Member(t.clone(), name.clone())));
            }
        }
        _ => {}
    }
    out
}

fn go_last(path: &str) -> String {
    let mut segs: Vec<&str> = path.split('/').collect();
    if segs.len() > 1
        && segs
            .last()
            .is_some_and(|s| s.starts_with('v') && s[1..].chars().all(|c| c.is_ascii_digit()))
    {
        segs.pop();
    }
    segs.last().unwrap_or(&path).replace('-', "_")
}

/// A name a JS/TS module exports without defining it: `export { a as b }`,
/// `export default X`, `export … from`.
pub fn reexport(p: &Project, f: usize, name: &str, depth: usize) -> Option<Target> {
    // (Lua: what a chunk returns is its `default`, Lua 5.4 §6.3)
    if p.family[f] == Some(Family::Lua) {
        let facts = &p.files[f];
        let (local, _) =
            facts.exports.iter().find(|(local, exported)| exported == name && local != name)?;
        // (`return build`: the name as the chunk's end sees it, a local of
        // the chunk included)
        let end = facts.defs.iter().filter_map(|d| d.rare().scope_bytes).map(|(_, hi)| hi).max();
        let saved = end.map(|hi| p.site.replace(Some((f, hi.saturating_sub(1)))));
        let found = p.member(&Target::Module(vec![f]), local, depth);
        if let Some(site) = saved {
            *p.site.borrow_mut() = site;
        }
        return found;
    }
    if p.family[f] != Some(Family::Ecma) {
        return None;
    }
    let facts = &p.files[f];
    for (local, exported) in &facts.exports {
        if exported == name && local != name {
            if let Some(t) = p.member(&Target::Module(vec![f]), local, depth) {
                return Some(t);
            }
        }
    }
    for (i, imp) in facts.imports.iter().enumerate() {
        if imp.form != ImportForm::ReExport {
            continue;
        }
        let ModRes::Target(m) = &p.scopes[f].modules[i] else { continue };
        if imp.names.is_empty() && imp.alias.is_none() {
            if let Some(t) = p.member(m, name, depth) {
                return Some(t);
            }
        }
        for (orig, alias) in &imp.names {
            if alias.as_deref().unwrap_or(orig) == name {
                return p.member(m, orig, depth);
            }
        }
        if imp.alias.as_deref() == Some(name) {
            return Some(m.clone());
        }
    }
    None
}

/// Names visible without an import: the package, namespace or module a file
/// shares with others; Ruby's constants.
pub fn scope_lookup(
    p: &Project,
    fam: Family,
    f: usize,
    d: Option<usize>,
    name: &str,
) -> Option<Target> {
    match fam {
        // JS / TS: the global scope, the top level of every script (a file
        // that imports and exports nothing) and what `declare global { … }`
        // declares in a module (checker `globals`)
        Family::Ecma => {
            let files: Vec<usize> = p.top_files_of(name).into_iter().filter(|&g| g != f).collect();
            let found: Vec<DefRef> = files
                .iter()
                .flat_map(|&g| p.top_named(g, name).into_iter().map(move |d| (g, d)))
                .filter(|r| p.family[r.0] == Some(Family::Ecma))
                .filter(|r| !p.ecma_module(r.0) || p.def(*r).global)
                .filter(|r| {
                    p.def(*r).rare().scope_lines.is_none() && p.def(*r).kind != DefKind::Method
                })
                .collect();
            p.best(found).map(Target::Def)
        }
        Family::Go => {
            let pkg = p.files.decl(f).package().clone().unwrap_or_default();
            let dir = dir_of(p.files.decl(f).path()).to_string();
            let files: Vec<usize> =
                p.go_pkg_files(&(dir, pkg)).iter().copied().filter(|&g| g != f).collect();
            p.top_in(&files, name).map(Target::Def)
        }
        Family::Jvm | Family::CSharp | Family::Php => {
            let mut spaces: Vec<String> = Vec::new();
            let defs = &p.files.decl(f).defs();
            let mut cur = d;
            while let Some(x) = cur {
                if defs[x].kind == crate::facts::DefKind::Namespace {
                    spaces.push(defs[x].qualname.clone());
                    // C# `namespace Shop.Core { … }`: `Shop`'s names too, as
                    // for a file-scoped `namespace Shop.Core;` below
                    if fam == Family::CSharp {
                        let q = defs[x].qualname.replace("::", ".");
                        let mut parts: Vec<&str> = q.split('.').collect();
                        parts.pop();
                        while !parts.is_empty() {
                            spaces.push(parts.join("."));
                            parts.pop();
                        }
                    }
                }
                cur = defs[x].parent;
            }
            if let Some(pkg) = &p.files.decl(f).package() {
                let pkg = pkg.replace('\\', ".");
                let mut parts: Vec<&str> = pkg.split('.').collect();
                while !parts.is_empty() {
                    spaces.push(parts.join("."));
                    if fam != Family::CSharp {
                        break;
                    }
                    parts.pop();
                }
            }
            spaces.push(String::new());
            // (PHP: from a namespace, only a function or a constant falls back
            // to the global one, never a class: spec 18-namespaces.md)
            let namespaced_php = fam == Family::Php && p.files.decl(f).package().is_some();
            for ns in spaces {
                let key = if ns.is_empty() { name.to_string() } else { format!("{ns}.{name}") };
                let found = p
                    .fqn
                    .get(&key)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|r| p.family[r.0] == Some(fam))
                    .filter(|r| {
                        !(namespaced_php && ns.is_empty() && p.def(*r).kind.is_class_like())
                    })
                    // (Kotlin: a private top-level declaration is its file's;
                    // Scala: its package's, reference toplevel-definitions.md)
                    .filter(|r| {
                        r.0 == f
                            || !(p.def(*r).private && p.def(*r).parent.is_none())
                            || p.files.decl(r.0).lang() == Some(crate::lang::Lang::Scala)
                    });
                if let Some(r) = p.best(found) {
                    return Some(Target::Def(r));
                }
            }
            None
        }
        Family::Ruby => {
            // lexical nesting, then the top level
            let defs = &p.files.decl(f).defs();
            let mut prefixes = Vec::new();
            let mut cur = d;
            while let Some(x) = cur {
                if defs[x].kind.is_class_like() {
                    prefixes.push(format!("{}.", defs[x].qualname.replace("::", ".")));
                }
                cur = defs[x].parent;
            }
            prefixes.push(String::new());
            for pre in prefixes {
                let key = format!("{pre}{name}");
                let found = p
                    .by_qual
                    .get(&key)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|r| p.family[r.0] == Some(fam))
                    // a constant is found wherever it is written (autoload);
                    // a method at another file's top level only when this
                    // file requires that one
                    .filter(|r| {
                        !pre.is_empty()
                            || r.0 == f
                            || !p.def(*r).kind.is_callable()
                            || p.scopes[f].imported.contains(&r.0)
                    });
                if let Some(r) = p.best(found) {
                    return Some(Target::Def(r));
                }
            }
            None
        }
        Family::Swift => {
            let module = p.modsys.swift_module.get(&f)?;
            let files: Vec<usize> =
                p.modsys.swift_files.get(module)?.iter().copied().filter(|&g| g != f).collect();
            p.top_in(&files, name).map(Target::Def)
        }
        Family::Rust => submodule(p, &[f], name),
        _ => None,
    }
}

/// The edges an import statement makes: `(target, relation, context)`.
pub fn import_edges(
    p: &Project,
    fam: Family,
    _f: usize,
    imp: &ImportFact,
    res: &ModRes,
    used: &HashSet<usize>,
) -> Vec<(Target, &'static str, &'static str)> {
    let mut out = Vec::new();
    let t = match res {
        ModRes::Target(t) => t.clone(),
        ModRes::Ext(label) => Target::Ext(p.ext(label, fam.ecosystem()), Vec::new()),
        ModRes::Missing => return out,
    };
    let module_rel = |fam: Family, form: ImportForm| -> &'static str {
        match (fam, form) {
            (_, ImportForm::Dynamic) => "dynamic_import",
            (_, ImportForm::ReExport) => "re_exports",
            (Family::Python, ImportForm::Module) => "imports",
            (Family::Python | Family::Ecma | Family::Go | Family::Rust, _) => "imports_from",
            _ => "imports",
        }
    };
    let rel = module_rel(fam, imp.form);
    let symbol_rel = if imp.form == ImportForm::ReExport {
        "re_exports"
    } else if fam == Family::Rust {
        "imports_from"
    } else {
        "imports"
    };
    let context = if imp.form == ImportForm::ReExport { "re-export" } else { "import" };
    let used_or = |all: &[usize]| -> Vec<usize> {
        if used.is_empty() {
            all.to_vec()
        } else {
            // (in file order: a set's own order differs from run to run)
            let mut files: Vec<usize> = used.iter().copied().collect();
            files.sort_unstable();
            files
        }
    };
    match &t {
        Target::Ext(e, _) => {
            // one node per external module (Python, JS, Go, Rust, Ruby,
            // Swift, C) or per imported name (JVM, C#, PHP)
            let per_name = matches!(fam, Family::Jvm | Family::CSharp | Family::Php);
            if per_name && imp.form == ImportForm::From {
                for (name, _) in &imp.names {
                    out.push((Target::Ext(*e, vec![name.clone()]), symbol_rel, context));
                }
            } else {
                out.push((Target::Ext(*e, Vec::new()), rel, context));
            }
        }
        Target::Module(fs) => {
            let package_like = matches!(fam, Family::Go | Family::Swift);
            let files = if package_like { used_or(fs) } else { fs.clone() };
            let file_edge = !(matches!(fam, Family::Rust)
                && imp.form == ImportForm::From
                && !imp.names.is_empty());
            if file_edge && !(fam == Family::Swift && used.is_empty()) {
                out.push((Target::Module(files), rel, context));
            }
            if matches!(imp.form, ImportForm::From | ImportForm::ReExport) {
                for (name, _) in &imp.names {
                    if name == "default" || name == "*" {
                        continue;
                    }
                    // the definition, through re-exports (`export … from`,
                    // a package's `from .impl import X`)
                    let found = p.top_in(fs, name).map(Target::Def).or_else(|| {
                        matches!(fam, Family::Python | Family::Ecma)
                            .then(|| p.member(&t, name, 3))
                            .flatten()
                            .filter(|x| matches!(x, Target::Def(_)))
                    });
                    if let Some(Target::Def(d)) = found {
                        out.push((Target::Def(d), symbol_rel, context));
                    } else if let Some(sub) = submodule(p, fs, name) {
                        if let Target::Module(g) = sub {
                            let ctx =
                                if fam == Family::Python { "submodule_import" } else { context };
                            out.push((Target::Module(g), rel, ctx));
                        }
                    } else if fam == Family::Rust {
                        // re-exported or nested: the module file stands for it
                        if let Some(Target::Def(d)) = p.member(&t, name, 3) {
                            out.push((Target::Def(d), symbol_rel, context));
                        } else {
                            out.push((Target::Module(fs.clone()), rel, context));
                        }
                    }
                }
            }
        }
        Target::Dir(d) => {
            for (name, _) in &imp.names {
                if let Some(Target::Module(g)) = dir_member(p, d, name) {
                    out.push((Target::Module(g), rel, "submodule_import"));
                }
            }
        }
        Target::Ns(_) => {
            // a package or namespace: the files a use reached through it,
            // and each name it imports
            if imp.form == ImportForm::From {
                for (name, _) in &imp.names {
                    match p.member(&t, name, 2) {
                        Some(Target::Def(d)) => out.push((Target::Def(d), symbol_rel, context)),
                        Some(Target::Ns(_)) | None => {}
                        Some(other) => out.push((other, symbol_rel, context)),
                    }
                }
            } else if !used.is_empty() {
                // (in file order: a set's own order differs from run to run)
                let mut files: Vec<usize> = used.iter().copied().collect();
                files.sort_unstable();
                out.push((Target::Module(files), rel, context));
            }
        }
        Target::Def(d) => {
            // a static or aliased import of a type, or a Rust item
            if imp.form == ImportForm::From {
                for (name, _) in &imp.names {
                    if let Some(Target::Def(m)) = p.member(&t, name, 2) {
                        out.push((Target::Def(m), symbol_rel, context));
                    }
                }
            } else {
                out.push((Target::Def(*d), symbol_rel, context));
            }
        }
    }
    out
}
