//! C++ routes, after `routes.py`'s `_routes_cpp`: cpp-httplib's
//! `svr.Get("/users/:id", handler)` (`Post`, `Put`, `Patch`, `Delete`,
//! `Options`), Crow's `CROW_ROUTE(app, "/add/<int>")(handler)` with its
//! `.methods("POST"_method)`, and Drogon's `app().registerHandler("/x",
//! handler, {Get, Post})`, each read only in a file that includes the
//! framework's header.
//!
//! cpp-httplib's client is written like its server (`cli.Get("/hi")`): a
//! receiver declared a `Server` registers routes, one declared a `Client` makes
//! requests (its constructor's URL is the base), and a receiver the file does
//! not declare registers a route only when it is handed a lambda. The other
//! requests: cpr's `cpr::Get(cpr::Url{"http://…"})`.

use crate::parse::Fields;
use crate::parse::Kinds;
use std::collections::HashSet;

use tree_sitter::Node;

use super::{
    join_path, path_expr, CallFact, ClientBase, Handler, HttpFacts, Part, PathExpr, RouteFact,
};
use crate::facts::FileFacts;
use crate::generic::{kids, line, text};
use crate::refs::{innermost, string_value};

const HTTPLIB_VERBS: &[&str] = &["Get", "Post", "Put", "Patch", "Delete", "Options"];
const CPR_VERBS: &[&str] = &["Get", "Post", "Put", "Patch", "Delete", "Head", "Options"];

struct Reader<'a> {
    src: &'a [u8],
    facts: &'a FileFacts,
    out: HttpFacts,
    httplib: bool,
    crow: bool,
    drogon: bool,
    cpr: bool,
    servers: HashSet<String>,
    clients: HashSet<String>,
}

fn is_string(n: Node) -> bool {
    matches!(n.kind_str(), "string_literal" | "raw_string_literal" | "concatenated_string")
}

/// A route's path as written, without its query part (Drogon
/// `"/test?username={name}"`).
fn route_path(n: Node, src: &[u8]) -> Option<String> {
    if !is_string(n) {
        return None;
    }
    let p = string_value(n, src);
    let p = p.split('?').next().unwrap_or("");
    Some(join_path(&[p]))
}

impl Reader<'_> {
    fn home(&self, byte: usize) -> Option<usize> {
        innermost(&self.facts.defs, &[byte])[0]
    }

    fn handler(&self, h: Node) -> Option<Handler> {
        let src = self.src;
        match h.kind_str() {
            "lambda_expression" => Some(Handler::Inline),
            "identifier" => Some(Handler::Path(vec![text(h, src)])),
            "qualified_identifier" => {
                Some(Handler::Path(text(h, src).split("::").map(str::to_string).collect()))
            }
            // `&Api::list`
            "pointer_expression" => h.by_field("argument").and_then(|a| self.handler(a)),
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

    /// `httplib::Server svr;`, `httplib::Client cli("http://…");`
    fn declaration(&mut self, n: Node) {
        let src = self.src;
        let Some(ty) = n.by_field("type").map(|t| text(t, src)) else { return };
        let last = ty.rsplit("::").next().unwrap_or("").trim();
        let server = matches!(last, "Server" | "SSLServer");
        let client = matches!(last, "Client" | "SSLClient");
        if !server && !client {
            return;
        }
        for d in kids(n) {
            let (name, args) = match d.kind_str() {
                "identifier" => (d, None),
                "init_declarator" => match d.by_field("declarator") {
                    Some(x) => (x, d.by_field("value")),
                    None => continue,
                },
                _ => continue,
            };
            let name = text(name, src);
            if server {
                self.servers.insert(name);
                continue;
            }
            let base = args
                .filter(|a| a.kind_str() == "argument_list")
                .and_then(|a| kids(a).into_iter().next())
                .and_then(|u| path_expr(u, src));
            if let Some(base) = base {
                self.out.bases.push(ClientBase { name: name.clone(), base });
            }
            self.clients.insert(name);
        }
    }

    fn call(&mut self, n: Node) {
        let src = self.src;
        let Some(f) = n.by_field("function") else { return };
        let args: Vec<Node> = n.by_field("arguments").map(kids).unwrap_or_default();
        match f.kind_str() {
            "field_expression" => {
                let (Some(recv), Some(field)) = (f.by_field("argument"), f.by_field("field"))
                else {
                    return;
                };
                let method = text(field, src);
                if self.httplib && HTTPLIB_VERBS.contains(&method.as_str()) {
                    self.httplib_call(n, recv, &method, &args);
                } else if self.drogon && method == "registerHandler" {
                    self.drogon_handler(n, &args);
                }
            }
            "call_expression" if self.crow => self.crow_route(n, f, &args),
            "qualified_identifier" if self.cpr => self.cpr_call(n, f, &args),
            _ => {}
        }
    }

    fn httplib_call(&mut self, n: Node, recv: Node, method: &str, args: &[Node]) {
        let src = self.src;
        let name = text(recv, src);
        let Some(first) = args.first() else { return };
        let handler = args.get(1).filter(|_| args.len() == 2).and_then(|h| self.handler(*h));
        let lambda = args.get(1).is_some_and(|h| h.kind_str() == "lambda_expression");
        let server = self.servers.contains(&name);
        let client = self.clients.contains(&name);
        if (server && handler.is_some()) || (!client && lambda) {
            if let (Some(path), Some(h)) = (route_path(*first, src), handler) {
                self.route(n, "httplib", method, path, h);
            }
            return;
        }
        if !client {
            return;
        }
        let Some(url) = path_expr(*first, src) else { return };
        if !url.0.iter().any(|p| matches!(p, Part::Lit(_))) {
            return;
        }
        self.out.calls.push(CallFact {
            line: line(n),
            method: Some(method.to_uppercase()),
            url,
            client: Some(vec![name]),
            from_def: self.home(n.start_byte()),
        });
    }

    /// `CROW_ROUTE(app, "/x")(h)`, `CROW_ROUTE(app, "/x").methods("POST"_method)(h)`
    fn crow_route(&mut self, n: Node, f: Node, args: &[Node]) {
        let src = self.src;
        let mut methods = Vec::new();
        let mut cur = f;
        loop {
            let Some(callee) = cur.by_field("function") else { return };
            match callee.kind_str() {
                "identifier" => {
                    if !matches!(text(callee, src).as_str(), "CROW_ROUTE" | "CROW_BP_ROUTE") {
                        return;
                    }
                    break;
                }
                "field_expression" => {
                    if callee.by_field("field").map(|x| text(x, src)).as_deref() != Some("methods")
                    {
                        return;
                    }
                    let margs = cur.by_field("arguments").map(kids).unwrap_or_default();
                    for m in margs {
                        let s = if m.kind_str() == "user_defined_literal" {
                            kids(m)
                                .into_iter()
                                .find(|c| is_string(*c))
                                .map(|c| string_value(c, src))
                        } else {
                            // `crow::HTTPMethod::Post`
                            text(m, src).rsplit("::").next().map(str::to_string)
                        };
                        if let Some(s) = s {
                            methods.push(s.to_uppercase());
                        }
                    }
                    let Some(inner) =
                        callee.by_field("argument").filter(|a| a.kind_str() == "call_expression")
                    else {
                        return;
                    };
                    cur = inner;
                }
                _ => return,
            }
        }
        let rargs: Vec<Node> = cur.by_field("arguments").map(kids).unwrap_or_default();
        let Some(path) = rargs.get(1).and_then(|p| route_path(*p, src)) else { return };
        let Some(handler) = args.first().and_then(|h| self.handler(*h)) else { return };
        if methods.is_empty() {
            methods.push("GET".to_string());
        }
        for m in methods {
            self.route(n, "crow", &m, path.clone(), handler.clone());
        }
    }

    /// `app().registerHandler("/x", h, {Get, Post})`
    fn drogon_handler(&mut self, n: Node, args: &[Node]) {
        let src = self.src;
        let Some(path) = args.first().and_then(|p| route_path(*p, src)) else { return };
        let Some(handler) = args.get(1).and_then(|h| self.handler(*h)) else { return };
        let mut methods: Vec<String> = args
            .get(2)
            .filter(|l| l.kind_str() == "initializer_list")
            .map(|l| {
                kids(*l)
                    .into_iter()
                    .map(|m| text(m, src).rsplit("::").next().unwrap_or("").to_uppercase())
                    .filter(|m| {
                        matches!(
                            m.as_str(),
                            "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        if methods.is_empty() {
            methods.push("ANY".to_string());
        }
        for m in methods {
            self.route(n, "drogon", &m, path.clone(), handler.clone());
        }
    }

    /// `cpr::Get(cpr::Url{"http://…"}, …)`
    fn cpr_call(&mut self, n: Node, f: Node, args: &[Node]) {
        let src = self.src;
        let path = text(f, src);
        let Some(verb) = path.strip_prefix("cpr::").filter(|v| CPR_VERBS.contains(v)) else {
            return;
        };
        let url = args.iter().find_map(|a| {
            if a.kind_str() != "compound_literal_expression" {
                return None;
            }
            let ty = a.by_field("type").map(|t| text(t, src)).unwrap_or_default();
            if ty != "cpr::Url" && ty != "Url" {
                return None;
            }
            let init = a.by_field("value")?;
            kids(init).into_iter().next().and_then(|u| path_expr(u, src))
        });
        let Some(url) = url else { return };
        if !url.0.iter().any(|p| matches!(p, Part::Lit(_))) {
            return;
        }
        self.out.calls.push(CallFact {
            line: line(n),
            method: Some(verb.to_uppercase()),
            url,
            client: None,
            from_def: self.home(n.start_byte()),
        });
    }

    fn walk(&mut self, n: Node) {
        match n.kind_str() {
            "declaration" if self.httplib => self.declaration(n),
            "call_expression" => self.call(n),
            _ => {}
        }
        for c in kids(n) {
            self.walk(c);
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
        httplib: includes("httplib"),
        crow: includes("crow"),
        drogon: includes("drogon"),
        cpr: includes("cpr"),
        servers: HashSet::new(),
        clients: HashSet::new(),
    };
    if r.httplib || r.crow || r.drogon || r.cpr {
        r.walk(root);
    }
    r.out
}
