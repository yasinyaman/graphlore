//! The graph's nodes while it is built. A node as a `serde_json` object keeps
//! each of its ten to fifteen keys and values apart (about 2.5 KB a node on
//! vscode), so the assembler's nodes (files, headings, definitions) stay typed
//! (`Node`) through coupling, communities and the write; the resolver's
//! (external names, resources, routes) stay JSON objects. Coupling and
//! communities read and write either through `NodeView`. graph.json is written
//! with the same keys in the same order either way: those of the assembler's
//! `json!` objects they replace, then `coupling`, `community` and
//! `community_name`, in the order they are set.

use std::sync::Arc;

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::{json, Value};

use crate::facts::DefKind;
use crate::lang::Lang;

/// A node of the assembler's: a file's hub, a document's heading or a
/// definition.
pub struct Node {
    pub id: Arc<str>,
    label: Box<str>,
    /// Shared by the nodes of one file.
    source_file: Arc<str>,
    /// The first and last line, as `source_location` writes them.
    line: u32,
    end: u32,
    shape: Shape,
    coupling: Option<Box<Value>>,
    community: Option<(i64, Arc<str>)>,
}

enum Shape {
    File { document: bool, lang: Option<Lang>, extras: Option<Box<FileExtras>> },
    Heading { level: u32 },
    Def(Box<DefNode>),
}

struct DefNode {
    kind: DefKind,
    qualname: Box<str>,
    lang: Lang,
    region_start: u32,
    test: bool,
    declaration: bool,
    /// One of the file's definition spans (`definition_spans`): a property
    /// or a constant found by the reference walk is a node and no span.
    span: bool,
    /// A state's synchronization and the lock it is guarded by
    /// (`concurrency::sync_of`).
    sync: Option<Box<str>>,
    guarded_by: Option<Box<str>>,
}

/// What a source file's hub says of the file beyond its name: the spans that
/// are no node and the fingerprints of its functions' bodies.
pub struct FileExtras {
    pub unlisted: Vec<Unlisted>,
    pub bodies: Vec<(u32, [u8; 20], u32)>,
}

/// A definition span of a file that is no node (a namespace, a Rust `mod`, a
/// Swift extension): its place among the file's spans in source order, then
/// `(region_start, end_line, def_line, qualname)`. With the nodes that are
/// spans, it gives the file's `definition_spans` without a parse.
pub struct Unlisted {
    pub index: u32,
    pub region_start: u32,
    pub end_line: u32,
    pub def_line: u32,
    pub qualname: Box<str>,
}

impl Serialize for Unlisted {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (self.index, self.region_start, self.end_line, self.def_line, &*self.qualname).serialize(s)
    }
}

impl Node {
    /// A file's hub: `label` its path's last part, `lines` its length.
    pub fn file(
        id: Arc<str>,
        label: &str,
        source_file: Arc<str>,
        lines: u32,
        document: bool,
        lang: Option<Lang>,
    ) -> Node {
        Node {
            id,
            label: label.into(),
            source_file,
            line: 1,
            end: lines.max(1),
            shape: Shape::File { document, lang, extras: None },
            coupling: None,
            community: None,
        }
    }

    pub fn heading(
        id: Arc<str>,
        label: &str,
        source_file: Arc<str>,
        line: u32,
        end: u32,
        level: u32,
    ) -> Node {
        Node {
            id,
            label: label.into(),
            source_file,
            line,
            end,
            shape: Shape::Heading { level },
            coupling: None,
            community: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn def(
        id: Arc<str>,
        label: String,
        source_file: Arc<str>,
        (line, end): (u32, u32),
        kind: DefKind,
        qualname: &str,
        lang: Lang,
        region_start: u32,
        (test, declaration, span): (bool, bool, bool),
    ) -> Node {
        Node {
            id,
            label: label.into_boxed_str(),
            source_file,
            line,
            end,
            shape: Shape::Def(Box::new(DefNode {
                kind,
                qualname: qualname.into(),
                lang,
                region_start,
                test,
                declaration,
                span,
                sync: None,
                guarded_by: None,
            })),
            coupling: None,
            community: None,
        }
    }

    /// A file hub's spans that are no node and its bodies' fingerprints;
    /// nothing on another node.
    pub fn set_extras(&mut self, unlisted: Vec<Unlisted>, bodies: Vec<(u32, [u8; 20], u32)>) {
        if let Shape::File { extras, .. } = &mut self.shape {
            *extras = (!unlisted.is_empty() || !bodies.is_empty())
                .then(|| Box::new(FileExtras { unlisted, bodies }));
        }
    }

    /// A state's synchronization (`mutex`, `atomic`, …) and `@GuardedBy`
    /// lock, written as `sync` and `guarded_by`; nothing on another node.
    pub fn set_sync(&mut self, sync: Option<&str>, guarded_by: Option<&str>) {
        if let Shape::Def(d) = &mut self.shape {
            d.sync = sync.map(Into::into);
            d.guarded_by = guarded_by.map(Into::into);
        }
    }

    /// A state with a synchronization or a guard written on it.
    pub fn has_sync(&self) -> bool {
        matches!(&self.shape, Shape::Def(d) if d.sync.is_some() || d.guarded_by.is_some())
    }

    fn kind(&self) -> &'static str {
        match &self.shape {
            Shape::File { .. } => "file",
            Shape::Heading { .. } => "heading",
            Shape::Def(d) => d.kind.as_str(),
        }
    }
}

/// `L<line>`, or `L<line>-L<end>` when the node spans more than its line.
pub fn location(line: u32, end: u32) -> String {
    if end > line {
        format!("L{line}-L{end}")
    } else {
        format!("L{line}")
    }
}

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("id", &*self.id)?;
        m.serialize_entry("label", &*self.label)?;
        m.serialize_entry("norm_label", &self.label.to_lowercase())?;
        let file_type = match &self.shape {
            Shape::File { document: true, .. } | Shape::Heading { .. } => "document",
            _ => "code",
        };
        m.serialize_entry("file_type", file_type)?;
        m.serialize_entry("source_file", &*self.source_file)?;
        m.serialize_entry("source_location", &location(self.line, self.end))?;
        m.serialize_entry("kind", self.kind())?;
        match &self.shape {
            Shape::File { document, lang, extras } => {
                if let Some(lang) = lang {
                    m.serialize_entry("language", lang.name())?;
                }
                if *document {
                    m.serialize_entry("node_kind", "page")?;
                }
                if let Some(x) = extras {
                    if !x.unlisted.is_empty() {
                        m.serialize_entry("unlisted_spans", &x.unlisted)?;
                    }
                    if !x.bodies.is_empty() {
                        let bodies: Vec<(u32, String, u32)> = x
                            .bodies
                            .iter()
                            .map(|(line, d, n)| (*line, crate::bodies::hex(d), *n))
                            .collect();
                        m.serialize_entry("bodies", &bodies)?;
                    }
                }
            }
            Shape::Heading { level } => {
                m.serialize_entry("node_kind", "heading")?;
                m.serialize_entry("level", level)?;
                m.serialize_entry("end_line", &self.end)?;
            }
            Shape::Def(d) => {
                m.serialize_entry("qualname", &*d.qualname)?;
                m.serialize_entry("language", d.lang.name())?;
                m.serialize_entry("region_start", &d.region_start)?;
                m.serialize_entry("end_line", &self.end)?;
                if d.kind.is_callable() || d.kind.is_class_like() {
                    m.serialize_entry("_callable", &true)?;
                }
                if d.kind.is_class_like() {
                    m.serialize_entry("_callable_class", &true)?;
                }
                if d.test {
                    m.serialize_entry("test", &true)?;
                }
                if d.declaration {
                    m.serialize_entry("declaration", &true)?;
                }
                if !d.span {
                    m.serialize_entry("span", &false)?;
                }
                if let Some(s) = &d.sync {
                    m.serialize_entry("sync", &**s)?;
                }
                if let Some(g) = &d.guarded_by {
                    m.serialize_entry("guarded_by", &**g)?;
                }
            }
        }
        if let Some(c) = &self.coupling {
            m.serialize_entry("coupling", c)?;
        }
        if let Some((id, name)) = &self.community {
            m.serialize_entry("community", id)?;
            m.serialize_entry("community_name", &**name)?;
        }
        m.end()
    }
}

/// A node of a build: the assembler's, typed, or the resolver's, an object.
pub enum AnyNode {
    Typed(Node),
    Json(Value),
}

impl Serialize for AnyNode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            AnyNode::Typed(n) => n.serialize(s),
            AnyNode::Json(v) => v.serialize(s),
        }
    }
}

/// What coupling, communities and the report read of a node, and what they
/// write on it.
pub trait NodeView {
    fn id(&self) -> &str;
    fn label(&self) -> &str;
    fn source_file(&self) -> &str;
    /// The node's own `test` mark (not its file's path).
    fn test(&self) -> bool;
    fn kind(&self) -> Option<&str>;
    /// `type`: `external`, `resource`, `route`; none on the assembler's.
    fn node_type(&self) -> Option<&str>;
    /// The leading number of `source_location`, 0 when there is none.
    fn line(&self) -> u32;
    fn community(&self) -> Option<i64>;
    fn set_coupling(&mut self, coupling: Value);
    fn set_community(&mut self, id: i64, name: &Arc<str>);
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

impl NodeView for Value {
    fn id(&self) -> &str {
        text(self, "id")
    }
    fn label(&self) -> &str {
        text(self, "label")
    }
    fn source_file(&self) -> &str {
        text(self, "source_file")
    }
    fn test(&self) -> bool {
        self.get("test").and_then(Value::as_bool).unwrap_or(false)
    }
    fn kind(&self) -> Option<&str> {
        self.get("kind").and_then(Value::as_str)
    }
    fn node_type(&self) -> Option<&str> {
        self.get("type").and_then(Value::as_str)
    }
    fn line(&self) -> u32 {
        text(self, "source_location")
            .trim_start_matches('L')
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|d| d.parse().ok())
            .unwrap_or(0)
    }
    fn community(&self) -> Option<i64> {
        self.get("community").and_then(Value::as_i64)
    }
    fn set_coupling(&mut self, coupling: Value) {
        if let Some(obj) = self.as_object_mut() {
            obj.insert("coupling".into(), coupling);
        }
    }
    fn set_community(&mut self, id: i64, name: &Arc<str>) {
        if let Some(obj) = self.as_object_mut() {
            obj.insert("community".into(), json!(id));
            obj.insert("community_name".into(), json!(&**name));
        }
    }
}

impl NodeView for AnyNode {
    fn id(&self) -> &str {
        match self {
            AnyNode::Typed(n) => &n.id,
            AnyNode::Json(v) => v.id(),
        }
    }
    fn label(&self) -> &str {
        match self {
            AnyNode::Typed(n) => &n.label,
            AnyNode::Json(v) => v.label(),
        }
    }
    fn source_file(&self) -> &str {
        match self {
            AnyNode::Typed(n) => &n.source_file,
            AnyNode::Json(v) => v.source_file(),
        }
    }
    fn test(&self) -> bool {
        match self {
            AnyNode::Typed(n) => matches!(&n.shape, Shape::Def(d) if d.test),
            AnyNode::Json(v) => v.test(),
        }
    }
    fn kind(&self) -> Option<&str> {
        match self {
            AnyNode::Typed(n) => Some(n.kind()),
            AnyNode::Json(v) => v.kind(),
        }
    }
    fn node_type(&self) -> Option<&str> {
        match self {
            AnyNode::Typed(_) => None,
            AnyNode::Json(v) => v.node_type(),
        }
    }
    fn line(&self) -> u32 {
        match self {
            AnyNode::Typed(n) => n.line,
            AnyNode::Json(v) => v.line(),
        }
    }
    fn community(&self) -> Option<i64> {
        match self {
            AnyNode::Typed(n) => n.community.as_ref().map(|(id, _)| *id),
            AnyNode::Json(v) => v.community(),
        }
    }
    fn set_coupling(&mut self, coupling: Value) {
        match self {
            AnyNode::Typed(n) => n.coupling = Some(Box::new(coupling)),
            AnyNode::Json(v) => v.set_coupling(coupling),
        }
    }
    fn set_community(&mut self, id: i64, name: &Arc<str>) {
        match self {
            AnyNode::Typed(n) => n.community = Some((id, name.clone())),
            AnyNode::Json(v) => v.set_community(id, name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A typed node writes what the assembler's `json!` object wrote.
    #[test]
    fn a_typed_node_writes_the_object_it_replaces() {
        let file: Arc<str> = "src/a.py".into();
        let mut def = AnyNode::Typed(Node::def(
            "a_f".into(),
            "F()".into(),
            file.clone(),
            (3, 9),
            DefKind::Class,
            "a.F",
            Lang::Python,
            2,
            (true, false, true),
        ));
        def.set_coupling(json!({"pairs": 1}));
        def.set_community(4, &Arc::from("a"));
        let want = json!({
            "id": "a_f", "label": "F()", "norm_label": "f()", "file_type": "code",
            "source_file": "src/a.py", "source_location": "L3-L9", "kind": "class",
            "qualname": "a.F", "language": "python", "region_start": 2, "end_line": 9,
            "_callable": true, "_callable_class": true, "test": true,
            "coupling": {"pairs": 1}, "community": 4, "community_name": "a",
        });
        assert_eq!(serde_json::to_string(&def).unwrap(), want.to_string());
        assert_eq!(def.line(), 3);
        assert_eq!(def.community(), Some(4));
        let hub = Node::file("a".into(), "a.py", file, 0, false, Some(Lang::Python));
        let want = json!({
            "id": "a", "label": "a.py", "norm_label": "a.py", "file_type": "code",
            "source_file": "src/a.py", "source_location": "L1", "kind": "file",
            "language": "python",
        });
        assert_eq!(serde_json::to_string(&hub).unwrap(), want.to_string());
    }
}
