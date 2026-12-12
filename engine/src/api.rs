//! External-package API uses, read from the same facts as the code graph.
//!
//! Imports give the packages and directly imported symbols; references through
//! an import alias give the qualified use sites. Keeping this here means the
//! package-API tool does not need a second set of parsers in graphlore.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;

use crate::facts::{FileFacts, ImportForm};
use crate::lang::Lang;

#[derive(Clone, Debug, Default, Serialize)]
pub struct ApiUses {
    pub packages: BTreeSet<String>,
    pub symbols: BTreeMap<String, BTreeSet<String>>,
    pub paths: BTreeMap<String, BTreeSet<String>>,
}

impl ApiUses {
    fn record(&mut self, package: &str, module: &str, chain: &[String], sep: &str) {
        self.packages.insert(package.to_string());
        if chain.is_empty() {
            return;
        }
        self.symbols.entry(package.to_string()).or_default().insert(chain[0].clone());
        let mut whole = vec![module.to_string()];
        whole.extend(chain.iter().cloned());
        self.paths.entry(package.to_string()).or_default().insert(whole.join(sep));
    }

    fn dotted(&mut self, full: &str, wildcard: bool, sep: &str) {
        let full = full.trim().trim_matches(|c| sep.contains(c));
        if full.is_empty() {
            return;
        }
        if wildcard || !full.contains(sep) {
            self.packages.insert(full.to_string());
            return;
        }
        let at = full.rfind(sep).unwrap();
        self.record(&full[..at], &full[..at], &[full[at + sep.len()..].to_string()], sep);
    }
}

fn js_package(source: &str) -> String {
    let parts: Vec<&str> = source.split('/').collect();
    if source.starts_with('@') {
        parts[..parts.len().min(2)].join("/")
    } else {
        parts[0].to_string()
    }
}

fn js_internal(source: &str) -> bool {
    source.is_empty()
        || source.starts_with('.')
        || source.starts_with('/')
        || source.starts_with('#')
        || source.starts_with('~')
        || source.starts_with("@/")
}

/// Read the package surface of an already extracted file.
pub fn from_facts(facts: &FileFacts) -> ApiUses {
    let mut out = ApiUses::default();
    let Some(lang) = facts.lang else { return out };
    let mut aliases: HashMap<String, String> = HashMap::new();
    for import in &facts.imports {
        let module = import.module.as_str();
        match lang {
            Lang::JavaScript | Lang::TypeScript | Lang::Tsx => {
                if js_internal(module) {
                    continue;
                }
                let package = js_package(module);
                out.packages.insert(package);
                if let Some(alias) = &import.alias {
                    aliases.insert(alias.clone(), module.to_string());
                }
                for (name, alias) in &import.names {
                    if name == "*" {
                        continue;
                    }
                    if name == "default" {
                        if let Some(alias) = alias {
                            aliases.insert(alias.clone(), module.to_string());
                        }
                    } else {
                        out.record(&js_package(module), module, std::slice::from_ref(name), ".");
                    }
                }
            }
            Lang::Go => {
                out.packages.insert(module.to_string());
                let local = import
                    .alias
                    .clone()
                    .unwrap_or_else(|| module.rsplit('/').next().unwrap_or(module).to_string());
                if local != "_" && local != "." {
                    aliases.insert(local, module.to_string());
                }
            }
            Lang::Rust => {
                let root = module.split("::").next().unwrap_or(module);
                if matches!(root, "crate" | "self" | "super" | "Self")
                    || facts.local_modules.iter().any(|local| local == root)
                {
                    continue;
                }
                out.packages.insert(root.to_string());
                if import.form == ImportForm::Module && module.contains("::") {
                    let rest = module.strip_prefix(root).unwrap_or(module).trim_start_matches("::");
                    out.record(root, root, &[rest.to_string()], "::");
                }
                for (name, _) in &import.names {
                    if name == "*" {
                        continue;
                    }
                    let whole = format!("{module}::{name}");
                    let rest = whole.strip_prefix(root).unwrap_or(&whole).trim_start_matches("::");
                    out.record(root, root, &[rest.to_string()], "::");
                }
            }
            // (`@import UIKit.UIView;`: the framework `UIKit`, its module `UIView`)
            Lang::ObjC if import.system && crate::lang::objc::is_module_name(module) => {
                match module.split_once('.') {
                    Some((top, rest)) => out.record(top, top, &[rest.to_string()], "."),
                    None => {
                        out.packages.insert(module.to_string());
                    }
                }
            }
            Lang::C | Lang::Cpp | Lang::ObjC => {
                if !import.system {
                    continue;
                }
                if let Some((package, rest)) = module.split_once('/') {
                    out.record(package, package, &[rest.to_string()], "/");
                } else {
                    out.packages.insert(module.to_string());
                }
            }
            Lang::Ruby => {
                // `system` distinguishes require from require_relative here.
                if !import.system || module.starts_with('.') || module.starts_with('/') {
                    continue;
                }
                if let Some((package, rest)) = module.split_once('/') {
                    out.record(package, package, &[rest.to_string()], "/");
                } else {
                    out.packages.insert(module.to_string());
                }
            }
            Lang::Php => {
                // `require 'routes/web.php'` names a file, and a name of the
                // global namespace (`use DateTimeImmutable;`) has no package.
                if import.form == ImportForm::Module || module.trim_matches('\\').is_empty() {
                    continue;
                }
                if import.names.is_empty() {
                    out.dotted(module, import.form == ImportForm::Wildcard, "\\");
                }
                for (name, _) in &import.names {
                    if name != "*" && name != "self" {
                        out.record(module, module, std::slice::from_ref(name), "\\");
                    }
                }
            }
            Lang::CSharp => {
                if import.is_static {
                    // `using static N.T;` exposes T's members; T is the symbol
                    // even though the import itself has wildcard form.
                    out.dotted(module, false, ".");
                } else {
                    out.packages.insert(module.to_string());
                }
            }
            Lang::Swift => out.dotted(module, false, "."),
            Lang::Elixir => {
                // `alias Ecto.Changeset`, `import Ecto.Query, only: [from: 2]`:
                // the package is the module's first segment (a dependency's
                // modules live under its own: Ecto, Phoenix, Jason); whether
                // it is the project's own is graphlore's to say
                let package = module.split('.').next().unwrap_or(module);
                if package.is_empty() {
                    continue;
                }
                if module == package {
                    out.packages.insert(package.to_string());
                } else {
                    out.record(package, package, &[module[package.len() + 1..].to_string()], ".");
                }
                for (name, _) in &import.names {
                    out.record(package, module, std::slice::from_ref(name), ".");
                }
                if let Some(alias) = &import.alias {
                    aliases.insert(alias.clone(), module.to_string());
                }
            }
            Lang::Lua => {
                // `require("socket.http")`: the package is the first segment;
                // whether it is the project's own is graphlore's to say
                let package = module.split('.').next().unwrap_or(module);
                if package.is_empty() {
                    continue;
                }
                match module.strip_prefix(package).map(|r| r.trim_start_matches('.')) {
                    Some(rest) if !rest.is_empty() => {
                        out.record(package, package, &[rest.to_string()], ".")
                    }
                    _ => {
                        out.packages.insert(package.to_string());
                    }
                }
                for (name, _) in &import.names {
                    out.record(package, module, std::slice::from_ref(name), ".");
                }
                if let Some(alias) = &import.alias {
                    aliases.insert(alias.clone(), module.to_string());
                }
            }
            _ => {
                // Java, Kotlin and Scala imports are already split into their
                // module and imported names.
                if import.names.is_empty() {
                    out.packages.insert(module.to_string());
                }
                for (name, _) in &import.names {
                    if name != "*" {
                        out.record(module, module, std::slice::from_ref(name), ".");
                    }
                }
            }
        }
    }

    if matches!(lang, Lang::JavaScript | Lang::TypeScript | Lang::Tsx | Lang::Go | Lang::Lua) {
        let sep = ".";
        for reference in &facts.refs {
            let Some((head, chain)) = reference.path.split_first() else { continue };
            let Some(module) = aliases.get(head) else { continue };
            let chain: Vec<String> = chain
                .iter()
                .filter(|part| *part != "()" && !part.starts_with('['))
                .cloned()
                .collect();
            if chain.is_empty() {
                continue;
            }
            let package = match lang {
                Lang::Go => module.clone(),
                Lang::Lua => module.split('.').next().unwrap_or(module).to_string(),
                _ => js_package(module),
            };
            out.record(&package, module, &chain, sep);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(src: &str, rel: &str) -> ApiUses {
        from_facts(&crate::file_facts(src.as_bytes(), rel))
    }

    #[test]
    fn objective_c_imports_name_their_framework() {
        let uses = read(
            "#import <Foundation/Foundation.h>\n#import \"Cart.h\"\n\
             @import UIKit.UIView;\n@import AFNetworking;\n@implementation I\n@end\n",
            "I.m",
        );
        assert!(uses.packages.contains("Foundation"), "{:?}", uses.packages);
        assert!(uses.packages.contains("UIKit"), "{:?}", uses.packages);
        assert!(uses.packages.contains("AFNetworking"), "{:?}", uses.packages);
        // (a quoted header is the project's, no package)
        assert!(!uses.packages.iter().any(|p| p.contains("Cart")), "{:?}", uses.packages);
    }

    #[test]
    fn elixir_directives_name_their_first_segment() {
        let ex = read(
            "defmodule MyApp.Web do\n  alias Ecto.Changeset\n  import Ecto.Query, only: [from: 2]\n  use Phoenix.Controller\n  require Logger\nend\n",
            "lib/web.ex",
        );
        assert_eq!(ex.packages, BTreeSet::from(["Ecto".into(), "Logger".into(), "Phoenix".into()]));
        assert!(ex.paths["Ecto"].contains("Ecto.Changeset"));
        assert!(ex.paths["Ecto"].contains("Ecto.Query.from"));
        assert!(ex.paths["Phoenix"].contains("Phoenix.Controller"));
        assert!(ex.symbols["Ecto"].contains("from"));
    }

    #[test]
    fn lua_requires_name_their_first_segment() {
        let lua = read(
            "local http = require(\"socket.http\")\nlocal json = require \"cjson\"\nlocal enc = require(\"dkjson\").encode\nhttp.request(\"u\")\njson.decode(\"{}\")\n",
            "a.lua",
        );
        assert_eq!(
            lua.packages,
            BTreeSet::from(["cjson".into(), "dkjson".into(), "socket".into()])
        );
        assert!(lua.paths["socket"].contains("socket.http"));
        assert!(lua.symbols["dkjson"].contains("encode"));
        // (a use through the bound name, `http.request(…)`, is read once
        // Lua's references carry their paths)
    }

    #[test]
    fn imports_and_real_uses_share_the_graphs_facts() {
        let js = read(
            "import got, {HTTPError as E} from 'got';\nimport * as fs from 'node:fs';\nconst {promisify}=require('util');\ngot.extend({}); fs.promises.readFile('x');",
            "a.js",
        );
        assert_eq!(js.symbols["got"], BTreeSet::from(["HTTPError".into(), "extend".into()]));
        assert!(js.paths["node:fs"].contains("node:fs.promises.readFile"));
        assert!(js.symbols["util"].contains("promisify"));

        let go = read(
            "import (r \"github.com/go-resty/resty/v2\"; \"fmt\")\nfunc main(){r.New();fmt.Println()}\nvar x *r.Client",
            "a.go",
        );
        assert_eq!(
            go.symbols["github.com/go-resty/resty/v2"],
            BTreeSet::from(["Client".into(), "New".into()])
        );
        assert!(go.paths["fmt"].contains("fmt.Println"));
    }

    #[test]
    fn import_forms_keep_their_qualified_paths() {
        let rust = read("use a::b::{c,d as e}; extern crate x;", "a.rs");
        assert!(rust.paths["a"].contains("a::b::c"));
        assert!(rust.paths["a"].contains("a::b::d"));
        assert!(rust.packages.contains("x"));

        let java = read("import retrofit2.Retrofit; import java.util.*; class C {}", "C.java");
        assert!(java.symbols["retrofit2"].contains("Retrofit"));
        assert!(java.packages.contains("java.util"));

        let c = read("#include <curl/curl.h>\n#include \"own.h\"", "a.c");
        assert!(c.paths["curl"].contains("curl/curl.h"));
        assert!(!c.packages.contains("own.h"));

        let scala = read("import x.Y, p.q.{Z}", "a.scala");
        assert!(scala.packages.contains("x"));
        assert!(scala.paths["p.q"].contains("p.q.Z"));
    }

    #[test]
    fn a_php_file_path_and_a_global_name_are_no_package() {
        let php = read(
            "<?php\nuse Monolog\\Logger;\nuse Psr\\Log\\{LoggerInterface as L};\nuse DateTimeImmutable;\nuse function strlen;\nrequire __DIR__.'/../vendor/autoload.php';\nrequire_once 'routes/console.php';\ninclude 'x.php';\n",
            "a.php",
        );
        assert_eq!(php.packages, BTreeSet::from(["Monolog".into(), "Psr\\Log".into()]));
        assert!(php.paths["Monolog"].contains("Monolog\\Logger"));
        assert!(php.symbols["Psr\\Log"].contains("LoggerInterface"));
    }
}
