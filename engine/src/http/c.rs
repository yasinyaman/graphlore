//! C routes, after `routes.py`'s `_routes_c`: CivetWeb's
//! `mg_set_request_handler(ctx, "/x", handler, data)`, Ulfius's
//! `ulfius_add_endpoint_by_val(&inst, "GET", prefix, "/x/:id", 0, &cb, data)`,
//! Mongoose's `mg_http_match_uri(hm, "/x")` / `mg_match(hm->uri,
//! mg_str("/x"), NULL)` / `mg_vcmp(&hm->uri, "/x")` (the function testing the
//! URI handles it) and `mg_register_http_endpoint(nc, "/x", handler)`, and
//! libonion's `onion_url_add(urls, "x", handler)`, each read only in a file
//! that includes the framework's header. A path or prefix written as a macro
//! the file `#define`s as a string is that string.
//!
//! Requests: libcurl's `curl_easy_setopt(h, CURLOPT_URL, "http://…")`, its
//! method from the other options the same function sets on the same handle
//! (`CURLOPT_POST` / `CURLOPT_POSTFIELDS`: POST, `CURLOPT_CUSTOMREQUEST`: the
//! method named, `CURLOPT_NOBODY`: HEAD, `CURLOPT_UPLOAD`: PUT; else GET).

use crate::parse::Fields;
use crate::parse::Kinds;
use std::collections::HashMap;

use tree_sitter::Node;

use super::{join_path, path_expr, CallFact, Handler, HttpFacts, Part, PathExpr, RouteFact};
use crate::facts::FileFacts;
use crate::generic::{kids, line, text};
use crate::refs::{innermost, string_value};

const METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

struct Reader<'a> {
    src: &'a [u8],
    facts: &'a FileFacts,
    out: HttpFacts,
    civetweb: bool,
    ulfius: bool,
    mongoose: bool,
    onion: bool,
    curl: bool,
    /// `#define NAME "text"`
    macros: HashMap<String, String>,
    /// libcurl: per (definition, handle), the URL options and the method the
    /// other options say.
    urls: Vec<(Option<usize>, String, Node<'a>, PathExpr)>,
    curl_methods: HashMap<(Option<usize>, String), String>,
}

fn is_string(n: Node) -> bool {
    matches!(n.kind_str(), "string_literal" | "concatenated_string")
}

impl<'a> Reader<'a> {
    fn home(&self, byte: usize) -> Option<usize> {
        innermost(&self.facts.defs, &[byte])[0]
    }

    /// A string literal, a concatenation of them, or a macro defined as one.
    fn string(&self, n: Node) -> Option<String> {
        if is_string(n) {
            if n.kind_str() == "concatenated_string" {
                return Some(kids(n).into_iter().map(|c| string_value(c, self.src)).collect());
            }
            return Some(string_value(n, self.src));
        }
        if n.kind_str() == "identifier" {
            return self.macros.get(&text(n, self.src)).cloned();
        }
        None
    }

    /// `"/x"` as a route's path, without its query part; `NULL` and `""`
    /// are the root.
    fn path(&self, n: Node) -> Option<String> {
        let s = self.string(n)?;
        let s = s.split('?').next().unwrap_or("");
        Some(join_path(&[s]))
    }

    fn handler(&self, h: Node) -> Option<Handler> {
        match h.kind_str() {
            "identifier" => Some(Handler::Path(vec![text(h, self.src)])),
            // `&callback`
            "pointer_expression" => h.by_field("argument").and_then(|a| self.handler(a)),
            "parenthesized_expression" => kids(h).into_iter().next().and_then(|a| self.handler(a)),
            _ => None,
        }
    }

    fn route(&mut self, at: Node, framework: &str, method: &str, path: String, handler: Handler) {
        self.out.routes.push(RouteFact {
            line: line(at),
            framework: framework.to_string(),
            method: method.to_uppercase(),
            path: PathExpr::lit(path),
            router: None,
            handler,
            from_def: self.home(at.start_byte()),
            needs_server_import: false,
        });
    }

    /// The function a Mongoose URI test is written in handles the route.
    fn enclosing_handler(&self, at: Node) -> Option<Handler> {
        self.home(at.start_byte()).map(Handler::Def)
    }

    /// `hm->uri`, `&hm->uri`: a field named `uri`.
    fn is_uri(&self, n: Node) -> bool {
        let n = if n.kind_str() == "pointer_expression" {
            match n.by_field("argument") {
                Some(a) => a,
                None => return false,
            }
        } else {
            n
        };
        n.kind_str() == "field_expression"
            && n.by_field("field").map(|f| text(f, self.src)).as_deref() == Some("uri")
    }

    /// `mg_str("/x")`, or the literal itself.
    fn mg_str(&self, n: Node) -> Option<String> {
        if n.kind_str() == "call_expression" {
            let f = n.by_field("function")?;
            if !matches!(text(f, self.src).as_str(), "mg_str" | "MG_STR" | "mg_str_s") {
                return None;
            }
            let arg = n.by_field("arguments").map(kids)?.into_iter().next()?;
            return self.path(arg);
        }
        self.path(n)
    }

    fn call(&mut self, n: Node<'a>) {
        let src = self.src;
        let Some(f) = n.by_field("function").filter(|f| f.kind_str() == "identifier") else {
            return;
        };
        let name = text(f, src);
        let args: Vec<Node> = n.by_field("arguments").map(kids).unwrap_or_default();
        match name.as_str() {
            "mg_set_request_handler" if self.civetweb => {
                let (Some(p), Some(h)) = (args.get(1), args.get(2)) else { return };
                if let (Some(path), Some(h)) = (self.path(*p), self.handler(*h)) {
                    self.route(n, "civetweb", "ANY", path, h);
                }
            }
            "ulfius_add_endpoint_by_val" if self.ulfius => {
                if args.len() < 6 {
                    return;
                }
                let Some(method) = self.string(args[1]).map(|m| m.to_uppercase()) else { return };
                let method = if method == "*" { "ANY".to_string() } else { method };
                if method != "ANY" && !METHODS.contains(&method.as_str()) {
                    return;
                }
                let prefix = if text(args[2], src) == "NULL" {
                    Some(String::new())
                } else {
                    self.string(args[2])
                };
                let url = if text(args[3], src) == "NULL" {
                    Some(String::new())
                } else {
                    self.string(args[3])
                };
                let (Some(prefix), Some(url)) = (prefix, url) else { return };
                let Some(h) = self.handler(args[5]) else { return };
                let path = join_path(&[&prefix, &url]);
                self.route(n, "ulfius", &method, path, h);
            }
            "mg_http_match_uri" if self.mongoose => {
                let Some(path) = args.get(1).and_then(|p| self.path(*p)) else { return };
                if let Some(h) = self.enclosing_handler(n) {
                    self.route(n, "mongoose", "ANY", path, h);
                }
            }
            "mg_match" | "mg_strcmp" | "mg_vcmp" if self.mongoose => {
                let (Some(a), Some(b)) = (args.first(), args.get(1)) else { return };
                if !self.is_uri(*a) {
                    return;
                }
                let Some(path) = self.mg_str(*b) else { return };
                if let Some(h) = self.enclosing_handler(n) {
                    self.route(n, "mongoose", "ANY", path, h);
                }
            }
            "mg_register_http_endpoint" if self.mongoose => {
                let (Some(p), Some(h)) = (args.get(1), args.get(2)) else { return };
                if let (Some(path), Some(h)) = (self.path(*p), self.handler(*h)) {
                    self.route(n, "mongoose", "ANY", path, h);
                }
            }
            "onion_url_add" | "onion_url_add_with_data" if self.onion => {
                let (Some(p), Some(h)) = (args.get(1), args.get(2)) else { return };
                let Some(raw) = self.string(*p) else { return };
                // a regular expression anchored at its ends: `^static/`, `^$`
                let raw = raw.trim_start_matches('^').trim_end_matches('$');
                if raw.chars().any(|c| "()[]|+*\\.".contains(c)) {
                    return;
                }
                if let Some(h) = self.handler(*h) {
                    self.route(n, "onion", "ANY", join_path(&[raw]), h);
                }
            }
            "curl_easy_setopt" if self.curl => self.curl_option(n, &args),
            _ => {}
        }
    }

    fn curl_option(&mut self, n: Node<'a>, args: &[Node<'a>]) {
        let src = self.src;
        let (Some(handle), Some(opt), Some(value)) = (args.first(), args.get(1), args.get(2))
        else {
            return;
        };
        let key = (self.home(n.start_byte()), text(*handle, src));
        match text(*opt, src).as_str() {
            "CURLOPT_URL" => {
                let url = if is_string(*value) {
                    path_expr(*value, src)
                } else {
                    self.string(*value).map(PathExpr::lit)
                };
                let Some(url) = url else { return };
                if url.0.iter().any(|p| matches!(p, Part::Lit(_))) {
                    self.urls.push((key.0, key.1, n, url));
                }
            }
            "CURLOPT_POST"
            | "CURLOPT_POSTFIELDS"
            | "CURLOPT_COPYPOSTFIELDS"
            | "CURLOPT_MIMEPOST"
            | "CURLOPT_HTTPPOST" => {
                self.curl_methods.entry(key).or_insert_with(|| "POST".to_string());
            }
            "CURLOPT_NOBODY" => {
                self.curl_methods.entry(key).or_insert_with(|| "HEAD".to_string());
            }
            "CURLOPT_UPLOAD" | "CURLOPT_PUT" => {
                self.curl_methods.entry(key).or_insert_with(|| "PUT".to_string());
            }
            "CURLOPT_CUSTOMREQUEST" => {
                if let Some(m) = self.string(*value).map(|m| m.to_uppercase()) {
                    if METHODS.contains(&m.as_str()) {
                        // the custom request names the method, whatever else is set
                        self.curl_methods.insert(key, m);
                    }
                }
            }
            _ => {}
        }
    }

    fn walk(&mut self, n: Node<'a>) {
        if n.kind_str() == "call_expression" {
            self.call(n);
        }
        for c in kids(n) {
            self.walk(c);
        }
    }

    /// `#define NAME "text"` anywhere in the file.
    fn defines(&mut self, n: Node) {
        if n.kind_str() == "preproc_def" {
            if let (Some(name), Some(value)) = (n.by_field("name"), n.by_field("value")) {
                let v = text(value, self.src);
                let v = v.trim();
                if v.len() >= 2
                    && v.starts_with('"')
                    && v.ends_with('"')
                    && !v[1..v.len() - 1].contains('"')
                {
                    self.macros.insert(text(name, self.src), v[1..v.len() - 1].to_string());
                }
            }
        }
        for c in kids(n) {
            self.defines(c);
        }
    }
}

pub fn read(root: Node, src: &[u8], facts: &FileFacts) -> HttpFacts {
    let includes = |name: &str| {
        facts.imports.iter().any(|i| {
            let file = i.module.rsplit('/').next().unwrap_or("");
            i.module.split('/').next() == Some(name) || file.starts_with(name)
        })
    };
    let mut r = Reader {
        src,
        facts,
        out: HttpFacts::default(),
        civetweb: includes("civetweb"),
        ulfius: includes("ulfius"),
        mongoose: includes("mongoose"),
        onion: includes("onion"),
        curl: includes("curl"),
        macros: HashMap::new(),
        urls: Vec::new(),
        curl_methods: HashMap::new(),
    };
    if !(r.civetweb || r.ulfius || r.mongoose || r.onion || r.curl) {
        return r.out;
    }
    r.defines(root);
    r.walk(root);
    let urls = std::mem::take(&mut r.urls);
    for (home, handle, at, url) in urls {
        let method = r.curl_methods.get(&(home, handle)).cloned().unwrap_or_else(|| "GET".into());
        r.out.calls.push(CallFact {
            line: line(at),
            method: Some(method),
            url,
            client: None,
            from_def: home,
        });
    }
    r.out
}
