//! Scala routes, after `routes.py`'s `_routes_scala`: cask's annotations on a
//! method (`@cask.get("/hello/:name") def hello(name: String) = …`,
//! `@cask.route("/x", methods = Seq("get", "post"))`), and http4s's patterns
//! (`case GET -> Root / "users" / IntVar(id) => …`, a name or an extractor a
//! path parameter), gated on the file importing http4s. The handler of an
//! http4s case is the one function of the project its body calls
//! (`=> create(req)`), else the case itself.
//!
//! The requests: requests-scala's `requests.get(url)` / `post` / `put` /
//! `delete` / `patch` / `head`.

use crate::parse::Fields;
use crate::parse::Kinds;

use tree_sitter::Node;

use super::{
    join_path, path_expr, single_call, CallFact, Handler, HttpFacts, Part, PathExpr, RouteFact,
};
use crate::facts::FileFacts;
use crate::generic::{kids, line, text};
use crate::refs::{innermost, string_value};

const VERBS: &[&str] = &["get", "post", "put", "delete", "patch", "head", "options"];
const UPPER: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];

struct Reader<'a> {
    src: &'a [u8],
    facts: &'a FileFacts,
    out: HttpFacts,
}

impl Reader<'_> {
    fn home(&self, byte: usize) -> Option<usize> {
        innermost(&self.facts.defs, &[byte])[0]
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

    /// cask: `@cask.get("/x")` on a method.
    fn cask(&mut self, def: Node) {
        let src = self.src;
        for a in kids(def).into_iter().filter(|c| c.kind_str() == "annotation") {
            let name = a.by_field("name").map(|n| text(n, src)).unwrap_or_default();
            let Some(verb) = name.strip_prefix("cask.") else { continue };
            let args: Vec<Node> = a.by_field("arguments").map(kids).unwrap_or_default();
            let Some(path) = args.first().filter(|p| p.kind_str() == "string") else { continue };
            let path = join_path(&[&string_value(*path, src)]);
            let methods: Vec<String> = if VERBS.contains(&verb) {
                vec![verb.to_string()]
            } else if verb == "route" {
                // methods = Seq("get", "post")
                args.iter()
                    .skip(1)
                    .flat_map(|x| {
                        let mut found = Vec::new();
                        let mut stack = vec![*x];
                        while let Some(n) = stack.pop() {
                            if n.kind_str() == "string" {
                                found.push(string_value(n, src));
                            }
                            stack.extend(kids(n));
                        }
                        found
                    })
                    .filter(|m| VERBS.contains(&m.to_lowercase().as_str()))
                    .collect()
            } else {
                continue;
            };
            let handler = self.home(def.start_byte()).map_or(Handler::Inline, Handler::Def);
            let at = def.by_field("name").unwrap_or(def);
            for m in methods {
                self.route(at, "cask", &m, path.clone(), handler.clone());
            }
        }
    }

    /// The parts of an http4s path pattern, left to right: the method, then
    /// the segments after `Root`.
    fn http4s_pattern(&self, p: Node, segs: &mut Vec<String>) -> Option<String> {
        let src = self.src;
        if p.kind_str() != "infix_pattern" {
            return None;
        }
        let op = p.by_field("operator").map(|o| text(o, src)).unwrap_or_default();
        let (left, right) = (p.by_field("left")?, p.by_field("right")?);
        if op == "->" {
            // GET -> Root, req @ GET -> Root
            let method = match left.kind_str() {
                "capture_pattern" => left.by_field("pattern").map(|m| text(m, src))?,
                _ => text(left, src),
            };
            return (UPPER.contains(&method.as_str()) && text(right, src) == "Root")
                .then_some(method);
        }
        if op != "/" {
            return None;
        }
        let method = self.http4s_pattern(left, segs)?;
        segs.push(match right.kind_str() {
            "string" => string_value(right, src),
            "case_class_pattern" => {
                let inner = kids(right).into_iter().find(|c| c.kind_str() == "identifier");
                format!("{{{}}}", inner.map(|i| text(i, src)).unwrap_or_default())
            }
            "identifier" => format!("{{{}}}", text(right, src)),
            _ => "{}".to_string(),
        });
        Some(method)
    }

    fn walk(&mut self, n: Node, http4s: bool) {
        let src = self.src;
        match n.kind_str() {
            "function_definition" => self.cask(n),
            "case_clause" if http4s => {
                if let Some(pattern) = n.by_field("pattern") {
                    let mut segs = Vec::new();
                    if let Some(method) = self.http4s_pattern(pattern, &mut segs) {
                        let refs: Vec<&str> = segs.iter().map(String::as_str).collect();
                        let handler = n
                            .by_field("body")
                            .and_then(|b| single_call(b, src))
                            .filter(|p| {
                                p.last().is_some_and(|f| {
                                    f.chars().next().is_some_and(char::is_lowercase)
                                })
                            })
                            .map_or(Handler::Inline, Handler::Path);
                        self.route(n, "http4s", &method, join_path(&refs), handler);
                    }
                }
            }
            _ => {}
        }
        for c in kids(n) {
            self.walk(c, http4s);
        }
    }

    /// requests-scala: `requests.get(url)`.
    fn requests(&mut self, root: Node) {
        let src = self.src;
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            stack.extend(kids(n));
            if n.kind_str() != "call_expression" {
                continue;
            }
            let Some(f) = n.by_field("function").filter(|f| f.kind_str() == "field_expression")
            else {
                continue;
            };
            let (Some(value), Some(field)) = (f.by_field("value"), f.by_field("field")) else {
                continue;
            };
            let verb = text(field, src);
            if text(value, src) != "requests" || !VERBS.contains(&verb.as_str()) {
                continue;
            }
            let args = n.by_field("arguments").map(kids).unwrap_or_default();
            let Some(url) = args.first().and_then(|a| path_expr(*a, src)) else { continue };
            if !url.0.iter().any(|p| matches!(p, Part::Lit(_))) {
                continue;
            }
            self.out.calls.push(CallFact {
                line: line(n),
                method: Some(verb.to_uppercase()),
                url,
                client: None,
                from_def: self.home(n.start_byte()),
            });
        }
    }
}

pub fn read(root: Node, src: &[u8], facts: &FileFacts) -> HttpFacts {
    let http4s = facts.imports.iter().any(|i| i.module.starts_with("org.http4s"));
    let mut r = Reader { src, facts, out: HttpFacts::default() };
    r.walk(root, http4s);
    r.requests(root);
    r.out
}
