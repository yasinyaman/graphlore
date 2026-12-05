//! Swift routes, after `routes.py`'s `_routes_swift`: Vapor's verb methods on
//! a router (`app.get("hello", ":name") { req in … }`, `todos.post(use:
//! create)`, `app.on(.GET, "x", use: h)`), the path written as the literal
//! components before the handler. A router bound to a name is a group
//! (`let todos = app.grouped("api", "todos")`), so is the parameter of a
//! `group("x") { r in … }` closure, and a function's router parameter
//! (`func boot(routes: RoutesBuilder)`) is mounted where the function's type is
//! registered (`app.register(collection: TodoController())`), which resolution
//! joins across files. Gated on the file importing Vapor.
//!
//! The requests: Alamofire's `AF.request("https://…/x")` and a session's
//! `request(url)` in a file that imports Alamofire, the method from
//! `method: .post` (GET when none is written).

use crate::parse::Fields;
use crate::parse::Kinds;
use std::collections::HashMap;

use tree_sitter::Node;

use super::{
    join_path, path_expr, CallFact, Handler, HttpFacts, MountFact, Mounted, Part, PathExpr,
    RouteFact, RouterFact, PARAM_ROUTER,
};
use crate::facts::FileFacts;
use crate::generic::{kids, line, text};
use crate::refs::{innermost, path_of, string_value};

const VERBS: &[&str] = &["get", "post", "put", "patch", "delete"];

/// What the walk knows inside a function.
#[derive(Clone, Default)]
struct Ctx {
    /// The function's parameters, by name: their position.
    params: HashMap<String, usize>,
    /// The parameter of a `group("x") { r in … }` closure: the router it is
    /// a group of, and the prefix the closure adds.
    group: Option<(String, Vec<String>, String)>,
}

struct Reader<'a> {
    src: &'a [u8],
    facts: &'a FileFacts,
    out: HttpFacts,
}

/// A call's parts: `(method name, receiver, [(label, value)], trailing closure)`.
type CallParts<'t> = (String, Option<Node<'t>>, Vec<(String, Node<'t>)>, Option<Node<'t>>);

fn call_parts<'t>(call: Node<'t>, src: &[u8]) -> Option<CallParts<'t>> {
    if call.kind_str() != "call_expression" {
        return None;
    }
    let callee = call.named_child(0)?;
    let suffix = kids(call).into_iter().find(|c| c.kind_str() == "call_suffix")?;
    let (name, recv) = match callee.kind_str() {
        "navigation_expression" => {
            let nav = callee.by_field("suffix")?;
            let name = nav.by_field("suffix").map(|n| text(n, src)).unwrap_or_default();
            (name, callee.by_field("target"))
        }
        "simple_identifier" => (text(callee, src), None),
        _ => return None,
    };
    let mut args = Vec::new();
    let mut closure = None;
    for c in kids(suffix) {
        match c.kind_str() {
            "value_arguments" => {
                for a in kids(c).into_iter().filter(|a| a.kind_str() == "value_argument") {
                    // (`use:` is a keyword: the label holds no identifier)
                    let label = a
                        .by_field("name")
                        .map(|l| text(l, src).trim_end_matches(':').trim().to_string())
                        .unwrap_or_default();
                    if let Some(v) = a.by_field("value") {
                        args.push((label, v));
                    }
                }
            }
            "lambda_literal" => closure = Some(c),
            _ => {}
        }
    }
    Some((name, recv, args, closure))
}

fn is_string(n: Node) -> bool {
    n.kind_str() == "line_string_literal"
}

impl Reader<'_> {
    fn home(&self, byte: usize) -> Option<usize> {
        innermost(&self.facts.defs, &[byte])[0]
    }

    /// What a receiver names as a router, past `.grouped("a")` links of the
    /// chain: `(router path, the prefix the chain adds)`.
    fn router(&self, recv: Node, ctx: &Ctx) -> Option<(Vec<String>, String)> {
        let mut recv = recv;
        let mut chained = String::new();
        while let Some((m, Some(inner), args, None)) = call_parts(recv, self.src) {
            if m != "grouped" {
                break;
            }
            chained = join_path(&[&self.components(&args), &chained]);
            recv = inner;
        }
        let path = path_of(recv, self.src).filter(|p| !p.iter().any(|s| s == "()"))?;
        if let ([one], Some((param, outer, prefix))) = (path.as_slice(), &ctx.group) {
            if one == param {
                return Some((outer.clone(), join_path(&[prefix, &chained])));
            }
        }
        if let [one] = path.as_slice() {
            if let Some(i) = ctx.params.get(one) {
                return Some((vec![PARAM_ROUTER.to_string(), i.to_string()], chained));
            }
        }
        Some((path, chained))
    }

    /// The path the unlabelled string arguments write, joined.
    fn components(&self, args: &[(String, Node)]) -> String {
        let parts: Vec<String> = args
            .iter()
            .filter(|(label, v)| label.is_empty() && is_string(*v))
            .map(|(_, v)| string_value(*v, self.src))
            .collect();
        let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
        join_path(&refs)
    }

    fn handler(&self, args: &[(String, Node)], closure: Option<Node>) -> Handler {
        if let Some((_, v)) = args.iter().find(|(label, _)| label == "use") {
            return path_of(*v, self.src).map_or(Handler::Inline, Handler::Path);
        }
        let _ = closure;
        Handler::Inline
    }

    fn walk(&mut self, n: Node, ctx: &Ctx) {
        let src = self.src;
        match n.kind_str() {
            "function_declaration" => {
                let mut inner = Ctx::default();
                let params = kids(n).into_iter().filter(|c| c.kind_str() == "parameter");
                for (i, p) in params.enumerate() {
                    if let Some(name) = p.by_field("name") {
                        inner.params.insert(text(name, src), i);
                    }
                }
                for c in kids(n) {
                    self.walk(c, &inner);
                }
                return;
            }
            "property_declaration" => {
                // let todos = app.grouped("api", "todos")
                if let (Some(name), Some(value)) = (
                    n.by_field("name").and_then(|p| p.by_field("bound_identifier")),
                    n.by_field("value"),
                ) {
                    if let Some(("grouped", Some(recv), args, None)) =
                        call_parts(value, src).as_ref().map(|(m, r, a, c)| (m.as_str(), *r, a, *c))
                    {
                        if let Some((parent, chained)) = self.router(recv, ctx) {
                            let name = text(name, src);
                            let scope = self.home(n.start_byte());
                            self.out.routers.push(RouterFact {
                                name: name.clone(),
                                prefix: PathExpr::lit(join_path(&[
                                    &chained,
                                    &self.components(args),
                                ])),
                                scope,
                            });
                            self.out.mounts.push(MountFact {
                                line: line(n),
                                parent,
                                child: Mounted::Path(vec![name]),
                                prefix: PathExpr::default(),
                                from_def: scope,
                            });
                        }
                    }
                }
            }
            "call_expression" => {
                if let Some((m, Some(recv), args, closure)) = call_parts(n, src) {
                    if self.call(n, &m, recv, &args, closure, ctx) {
                        return;
                    }
                }
            }
            _ => {}
        }
        for c in kids(n) {
            self.walk(c, ctx);
        }
    }

    /// A route, a group closure or a collection registered; true when the
    /// call is one (its closure walked here).
    fn call(
        &mut self,
        n: Node,
        m: &str,
        recv: Node,
        args: &[(String, Node)],
        closure: Option<Node>,
        ctx: &Ctx,
    ) -> bool {
        let src = self.src;
        let verb = if VERBS.contains(&m) {
            Some(m.to_uppercase())
        } else if m == "on" {
            // app.on(.GET, "x", use: h)
            args.first()
                .filter(|(label, _)| label.is_empty())
                .map(|(_, v)| text(*v, src).trim_start_matches('.').to_uppercase())
                .filter(|v| v.chars().all(|c| c.is_ascii_uppercase()))
        } else {
            None
        };
        if let Some(method) = verb {
            let Some((router, chained)) = self.router(recv, ctx) else { return false };
            self.out.routes.push(RouteFact {
                line: line(n),
                framework: "vapor".to_string(),
                method,
                path: PathExpr::lit(join_path(&[&chained, &self.components(args)])),
                router: Some(router),
                handler: self.handler(args, closure),
                from_def: self.home(n.start_byte()),
                needs_server_import: false,
            });
            return true;
        }
        if m == "group" {
            // todos.group(":id") { todo in … }
            let (Some(body), Some((router, chained))) = (closure, self.router(recv, ctx)) else {
                return false;
            };
            let param = kids(body)
                .into_iter()
                .find(|c| c.kind_str() == "lambda_function_type")
                .and_then(|t| {
                    let mut stack = vec![t];
                    while let Some(x) = stack.pop() {
                        if x.kind_str() == "lambda_parameter" {
                            return x.by_field("name").map(|n| text(n, src));
                        }
                        stack.extend(kids(x));
                    }
                    None
                });
            let Some(param) = param else { return false };
            let mut inner = ctx.clone();
            inner.group = Some((param, router, join_path(&[&chained, &self.components(args)])));
            for c in kids(body) {
                self.walk(c, &inner);
            }
            return true;
        }
        if m == "register" {
            // app.register(collection: TodoController())
            let Some((_, value)) = args.iter().find(|(label, _)| label == "collection") else {
                return false;
            };
            let Some(mut ty) = path_of(*value, src) else { return false };
            if ty.last().map(String::as_str) == Some("()") {
                ty.pop();
            }
            let Some((parent, chained)) = self.router(recv, ctx) else { return false };
            ty.push("boot".to_string());
            self.out.mounts.push(MountFact {
                line: line(n),
                parent,
                child: Mounted::Param(ty, 0),
                prefix: PathExpr::lit(chained),
                from_def: self.home(n.start_byte()),
            });
            return true;
        }
        false
    }

    /// Alamofire's `AF.request(url)` and a session's `request(url)`.
    fn requests(&mut self, root: Node) {
        let src = self.src;
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            stack.extend(kids(n));
            let Some((m, Some(recv), args, _)) = call_parts(n, src) else { continue };
            if m != "request" {
                continue;
            }
            let r = text(recv, src);
            if r != "AF" && !r.to_lowercase().contains("session") {
                continue;
            }
            let Some((_, url)) = args.first().filter(|(label, _)| label.is_empty()) else {
                continue;
            };
            let Some(url) = path_expr(*url, src) else { continue };
            if !url.0.iter().any(|p| matches!(p, Part::Lit(_))) {
                continue;
            }
            let method = args
                .iter()
                .find(|(label, _)| label == "method")
                .map(|(_, v)| text(*v, src).trim_start_matches('.').to_uppercase())
                .unwrap_or_else(|| "GET".to_string());
            self.out.calls.push(CallFact {
                line: line(n),
                method: Some(method),
                url,
                client: None,
                from_def: self.home(n.start_byte()),
            });
        }
    }
}

pub fn read(root: Node, src: &[u8], facts: &FileFacts) -> HttpFacts {
    let imports = |m: &str| facts.imports.iter().any(|i| i.module == m);
    let mut r = Reader { src, facts, out: HttpFacts::default() };
    if imports("Vapor") {
        r.walk(root, &Ctx::default());
    }
    if imports("Alamofire") {
        r.requests(root);
    }
    r.out
}
