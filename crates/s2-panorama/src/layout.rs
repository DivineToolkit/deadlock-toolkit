//! The layout tree of a compiled layout: the `LaCo` block, KV3 `{ m_AST: { m_pRoot: node } }`.
//!
//! The engine builds a layout from this tree, not from XML text (the DATA body is empty in every game layout; only
//! when there is no `LaCo` does it parse the body as XML). A node is `{ eType, name?, child?, vecChildren?,
//! sourceLineColumn? }`; its children are `child` first, then the items of `vecChildren`. Reads go through a typed
//! view; edits go through `s2-kv3`, so every other byte of the block stays as it was.

use s2_kv3::{Document, EditError, Node as KvNode, NodeRef, Path, Val, WireType};

use crate::File;

/// Why a layout tree is refused or an edit fails.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LayoutError {
    #[error("the file has no LaCo block")]
    NoBlock,
    #[error(transparent)]
    Kv3(#[from] s2_kv3::Error),
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error("no m_AST.m_pRoot node")]
    NoRoot,
    #[error("{0}: not a {1}")]
    WrongNode(Path, &'static str),
}

/// The engine's `ELayoutNodeType` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum NodeType {
    Root,
    Styles,
    ScriptBody,
    Scripts,
    Snippets,
    Include,
    Snippet,
    Panel,
    PanelAttribute,
    PanelAttributeValue,
    ReferenceContent,
    ReferenceCompiled,
    ReferencePassthrough,
    ReferencePanel,
    CompilerConditional,
}

impl NodeType {
    pub const ALL: [NodeType; 15] = [
        NodeType::Root,
        NodeType::Styles,
        NodeType::ScriptBody,
        NodeType::Scripts,
        NodeType::Snippets,
        NodeType::Include,
        NodeType::Snippet,
        NodeType::Panel,
        NodeType::PanelAttribute,
        NodeType::PanelAttributeValue,
        NodeType::ReferenceContent,
        NodeType::ReferenceCompiled,
        NodeType::ReferencePassthrough,
        NodeType::ReferencePanel,
        NodeType::CompilerConditional,
    ];

    /// The `eType` string.
    pub fn name(self) -> &'static str {
        match self {
            NodeType::Root => "ROOT",
            NodeType::Styles => "STYLES",
            NodeType::ScriptBody => "SCRIPT_BODY",
            NodeType::Scripts => "SCRIPTS",
            NodeType::Snippets => "SNIPPETS",
            NodeType::Include => "INCLUDE",
            NodeType::Snippet => "SNIPPET",
            NodeType::Panel => "PANEL",
            NodeType::PanelAttribute => "PANEL_ATTRIBUTE",
            NodeType::PanelAttributeValue => "PANEL_ATTRIBUTE_VALUE",
            NodeType::ReferenceContent => "REFERENCE_CONTENT",
            NodeType::ReferenceCompiled => "REFERENCE_COMPILED",
            NodeType::ReferencePassthrough => "REFERENCE_PASSTHROUGH",
            NodeType::ReferencePanel => "REFERENCE_PANEL",
            NodeType::CompilerConditional => "COMPILER_CONDITIONAL",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }
}

/// One node of the tree and the KV3 path to it.
#[derive(Debug, Clone)]
pub struct Node<'a> {
    path: Path,
    value: NodeRef<'a>,
}

fn member<'a>(v: &NodeRef<'a>, key: &str) -> Option<NodeRef<'a>> {
    v.members().find(|(k, _)| *k == key).map(|(_, n)| n)
}

impl<'a> Node<'a> {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `eType` as stored.
    pub fn type_name(&self) -> Option<&'a str> {
        member(&self.value, "eType").and_then(|n| match n.value {
            Val::String(s) => Some(s.as_str()),
            _ => None,
        })
    }

    pub fn node_type(&self) -> Option<NodeType> {
        self.type_name().and_then(NodeType::from_name)
    }

    pub fn is(&self, ty: NodeType) -> bool {
        self.node_type() == Some(ty)
    }

    /// `name`: a panel's type, an attribute's name, a value's text, a reference's path.
    pub fn name(&self) -> Option<&'a str> {
        member(&self.value, "name").and_then(|n| match n.value {
            Val::String(s) => Some(s.as_str()),
            _ => None,
        })
    }

    /// `sourceLineColumn`: where the node was in the source `.xml`.
    pub fn source_line_column(&self) -> Option<(i64, i64)> {
        let lc = member(&self.value, "sourceLineColumn")?;
        let mut items = lc.items();
        Some((items.next()?.as_i64()?, items.next()?.as_i64()?))
    }

    /// `child`, then the items of `vecChildren`, as the engine reads them.
    pub fn children(&self) -> Vec<Node<'a>> {
        let mut out = Vec::new();
        if let Some(c) = member(&self.value, "child") {
            out.push(Node { path: self.path.clone().key("child"), value: c });
        }
        if let Some(v) = member(&self.value, "vecChildren") {
            out.extend(v.items().enumerate().map(|(i, value)| Node { path: self.path.clone().key("vecChildren").index(i), value }));
        }
        out
    }

    /// The node as a panel, when it is one.
    pub fn as_panel(&self) -> Option<Panel<'a>> {
        self.is(NodeType::Panel).then(|| Panel(self.clone()))
    }
}

/// What an attribute holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Value<'a> {
    /// A text value; empty when the value node has no `name`.
    Text(&'a str),
    /// A compiled resource path: `panorama/images/x_png.vtex`, `x.vsvg`, `x.vxml`.
    Compiled(&'a str),
    /// A path passed on as written: `{resources}/videos/x.webm`.
    Passthrough(&'a str),
    /// Anything else, or nothing.
    Other,
}

/// One `PANEL_ATTRIBUTE` of a panel.
#[derive(Debug, Clone)]
pub struct Attribute<'a> {
    pub node: Node<'a>,
    pub name: &'a str,
    pub value: Value<'a>,
}

/// A `PANEL` node.
#[derive(Debug, Clone)]
pub struct Panel<'a>(Node<'a>);

impl<'a> Panel<'a> {
    pub fn node(&self) -> &Node<'a> {
        &self.0
    }

    /// The panel type: `Panel`, `Label`, `Image` ...
    pub fn panel_type(&self) -> Option<&'a str> {
        self.0.name()
    }

    pub fn attributes(&self) -> Vec<Attribute<'a>> {
        self.0.children().into_iter().filter(|c| c.is(NodeType::PanelAttribute)).map(attribute).collect()
    }

    /// The first attribute with this name.
    pub fn attribute(&self, name: &str) -> Option<Attribute<'a>> {
        self.attributes().into_iter().find(|a| a.name == name)
    }

    pub fn text(&self, name: &str) -> Option<&'a str> {
        match self.attribute(name)?.value {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn id(&self) -> Option<&'a str> {
        self.text("id")
    }

    /// The words of `class`.
    pub fn classes(&self) -> Vec<&'a str> {
        self.text("class").map(|c| c.split_ascii_whitespace().collect()).unwrap_or_default()
    }

    /// The panels directly inside this one.
    pub fn panels(&self) -> Vec<Panel<'a>> {
        self.0.children().iter().filter_map(Node::as_panel).collect()
    }
}

fn attribute(node: Node<'_>) -> Attribute<'_> {
    let name = node.name().unwrap_or_default();
    let value = node.children().into_iter().next().map_or(Value::Other, |v| match v.node_type() {
        Some(NodeType::PanelAttributeValue) => Value::Text(v.name().unwrap_or_default()),
        Some(NodeType::ReferenceCompiled) => v.name().map_or(Value::Other, Value::Compiled),
        Some(NodeType::ReferencePassthrough) => v.name().map_or(Value::Other, Value::Passthrough),
        _ => Value::Other,
    });
    Attribute { node, name, value }
}

/// A file the layout names: an include of `STYLES` or `SCRIPTS`, or an attribute's reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference<'a> {
    /// The reference node.
    pub path: Path,
    /// `Styles` or `Scripts` for an include, `PanelAttribute` for an attribute.
    pub section: Option<NodeType>,
    /// The attribute's name, for an attribute reference.
    pub attribute: Option<&'a str>,
    pub target: &'a str,
    /// `REFERENCE_PASSTHROUGH` (a path as written) rather than `REFERENCE_COMPILED`.
    pub passthrough: bool,
}

/// A layout's `LaCo` tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    doc: Document,
}

const ROOT: [&str; 2] = ["m_AST", "m_pRoot"];

fn root_path() -> Path {
    Path::root().key(ROOT[0]).key(ROOT[1])
}

impl Layout {
    /// Decodes a `LaCo` block; refuses one without `m_AST.m_pRoot`.
    pub fn decode(block: &[u8]) -> Result<Self, LayoutError> {
        Self::from_document(s2_kv3::decode(block)?)
    }

    pub fn from_document(doc: Document) -> Result<Self, LayoutError> {
        if doc.get(&root_path()).is_none() {
            return Err(LayoutError::NoRoot);
        }
        Ok(Self { doc })
    }

    /// The block again: byte for byte as read when nothing was edited.
    pub fn encode(&self) -> Result<Vec<u8>, LayoutError> {
        Ok(self.doc.encode()?)
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// For edits the typed setters do not cover; the root must stay.
    pub fn document_mut(&mut self) -> &mut Document {
        &mut self.doc
    }

    pub fn root(&self) -> Node<'_> {
        let path = root_path();
        // `from_document` checked the root.
        let value = self.doc.get(&path).unwrap_or(NodeRef { ty: WireType::Null, flag: None, value: &Val::None });
        Node { path, value }
    }

    /// Every node, depth first, parents before children.
    pub fn nodes(&self) -> Vec<Node<'_>> {
        let mut out = Vec::new();
        let mut stack = vec![self.root()];
        while let Some(n) = stack.pop() {
            stack.extend(n.children().into_iter().rev());
            out.push(n);
        }
        out
    }

    /// Every panel, depth first.
    pub fn panels(&self) -> Vec<Panel<'_>> {
        self.nodes().iter().filter_map(Node::as_panel).collect()
    }

    /// The first panel with this `id`.
    pub fn panel_by_id(&self, id: &str) -> Option<Panel<'_>> {
        self.panels().into_iter().find(|p| p.id() == Some(id))
    }

    /// Every file the tree names: style and script includes, then attribute references, in tree order.
    pub fn references(&self) -> Vec<Reference<'_>> {
        let mut out = Vec::new();
        let mut stack = vec![(self.root(), None::<NodeType>, None::<&str>)];
        while let Some((n, section, attr)) = stack.pop() {
            let ty = n.node_type();
            if let Some(t @ (NodeType::ReferenceCompiled | NodeType::ReferencePassthrough)) = ty {
                if let Some(target) = n.name() {
                    out.push(Reference { path: n.path.clone(), section, attribute: attr, target, passthrough: t == NodeType::ReferencePassthrough });
                }
            }
            let (section, attr) = match ty {
                Some(s @ (NodeType::Styles | NodeType::Scripts)) => (Some(s), None),
                Some(NodeType::PanelAttribute) => (Some(NodeType::PanelAttribute), n.name()),
                Some(NodeType::Panel) => (None, None),
                _ => (section, attr),
            };
            stack.extend(n.children().into_iter().rev().map(|c| (c, section, attr)));
        }
        out
    }

    /// The compiled images the attributes name: what the image table records.
    pub fn image_refs(&self) -> Vec<&str> {
        self.references().into_iter().filter(|r| !r.passthrough && crate::table::is_image(r.target)).map(|r| r.target).collect()
    }

    /// Every text value in tree order with its attribute name.
    pub fn text_values(&self) -> Vec<(&str, &str)> {
        self.panels().iter().flat_map(|p| p.attributes()).filter_map(|a| if let Value::Text(t) = a.value { Some((a.name, t)) } else { None }).collect()
    }

    /// The localization tokens text values use (`#name`), with their attribute name.
    pub fn tokens(&self) -> Vec<(&str, &str)> {
        self.text_values().into_iter().filter(|(_, t)| t.starts_with('#')).collect()
    }

    /// Sets the text of a `PANEL_ATTRIBUTE` whose value is text; an empty value gets a `name`.
    pub fn set_text(&mut self, attribute: &Path, text: &str) -> Result<(), LayoutError> {
        let value = attribute.clone().key("child");
        let is_text =
            self.node(attribute).is_some_and(|n| n.is(NodeType::PanelAttribute)) && self.node(&value).is_some_and(|n| n.is(NodeType::PanelAttributeValue));
        if !is_text {
            return Err(LayoutError::WrongNode(attribute.clone(), "text attribute"));
        }
        let name = value.clone().key("name");
        if self.doc.get(&name).is_some() {
            self.doc.set_str(&name, text)?;
        } else {
            self.doc.insert_member(&value, "name", KvNode::new(WireType::String, Val::String(text.to_owned())))?;
        }
        Ok(())
    }

    /// Points a `REFERENCE_COMPILED` or `REFERENCE_PASSTHROUGH` node at another path.
    pub fn set_reference(&mut self, reference: &Path, target: &str) -> Result<(), LayoutError> {
        let ok = self.node(reference).is_some_and(|n| n.is(NodeType::ReferenceCompiled) || n.is(NodeType::ReferencePassthrough));
        if !ok {
            return Err(LayoutError::WrongNode(reference.clone(), "reference"));
        }
        Ok(self.doc.set_str(&reference.clone().key("name"), target)?)
    }

    /// The node at a KV3 path.
    pub fn node(&self, path: &Path) -> Option<Node<'_>> {
        let value = self.doc.get(path)?;
        matches!(value.value, Val::Object(_)).then(|| Node { path: path.clone(), value })
    }
}

impl File<'_> {
    /// The `LaCo` tree of a layout.
    pub fn layout(&self) -> Result<Layout, LayoutError> {
        Layout::decode(self.block(s2_resource::FourCC::LACO).ok_or(LayoutError::NoBlock)?)
    }

    /// Writes this tree as the file's `LaCo` block.
    pub fn set_layout(&mut self, layout: &Layout) -> crate::Result<()> {
        let bytes = layout.encode()?;
        self.set_block(s2_resource::FourCC::LACO, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use s2_kv3::{Compression, Guid, Header, Version};

    fn s(text: &str) -> KvNode {
        KvNode::new(WireType::String, Val::String(text.to_owned()))
    }

    fn obj(members: Vec<(&str, KvNode)>) -> KvNode {
        KvNode::new(WireType::Object, Val::Object(members.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()))
    }

    fn arr(items: Vec<KvNode>) -> KvNode {
        KvNode::new(WireType::Array, Val::Array(items))
    }

    fn node(ty: &str, name: Option<&str>, children: Vec<KvNode>) -> KvNode {
        let mut m = vec![("eType", s(ty))];
        if let Some(n) = name {
            m.push(("name", s(n)));
        }
        match children.len() {
            0 => {}
            1 => m.push(("child", children.into_iter().next().unwrap())),
            _ => m.push(("vecChildren", arr(children))),
        }
        obj(m)
    }

    fn attr(name: &str, value: KvNode) -> KvNode {
        node("PANEL_ATTRIBUTE", Some(name), vec![value])
    }

    fn text(t: Option<&str>) -> KvNode {
        node("PANEL_ATTRIBUTE_VALUE", t, vec![])
    }

    fn sample() -> Layout {
        let styles = node("STYLES", None, vec![node("INCLUDE", None, vec![node("REFERENCE_COMPILED", Some("panorama/styles/a.vcss"), vec![])])]);
        let label = node("PANEL", Some("Label"), vec![attr("text", text(Some("#menu_play"))), attr("class", text(Some("name  playLabel")))]);
        let image = node(
            "PANEL",
            Some("Image"),
            vec![attr("src", node("REFERENCE_COMPILED", Some("panorama/images/x_png.vtex"), vec![])), attr("tooltip", text(None))],
        );
        let video = node("PANEL", Some("Movie"), vec![attr("src", node("REFERENCE_PASSTHROUGH", Some("{resources}/videos/a.webm"), vec![]))]);
        let play = node("PANEL", Some("Panel"), vec![attr("id", text(Some("Play"))), label, image, video]);
        let root = node("ROOT", None, vec![styles, play]);
        let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        let doc = Document::new(header, obj(vec![("m_AST", obj(vec![("m_pRoot", root)]))]));
        Layout::decode(&doc.encode().unwrap()).unwrap()
    }

    #[test]
    fn the_tree_reads_as_typed_nodes() {
        let l = sample();
        assert_eq!(l.root().node_type(), Some(NodeType::Root));
        assert_eq!(l.panels().len(), 4);
        let play = l.panel_by_id("Play").unwrap();
        assert_eq!(play.panel_type(), Some("Panel"));
        let kids: Vec<_> = play.panels().iter().map(|p| p.panel_type().unwrap()).collect();
        assert_eq!(kids, ["Label", "Image", "Movie"]);
        assert_eq!(play.panels()[0].classes(), ["name", "playLabel"]);
        assert_eq!(play.panels()[1].attribute("tooltip").unwrap().value, Value::Text(""));
        assert_eq!(l.tokens(), [("text", "#menu_play")]);
        let refs: Vec<_> = l.references().into_iter().map(|r| (r.section, r.attribute, r.target, r.passthrough)).collect();
        assert_eq!(
            refs,
            [
                (Some(NodeType::Styles), None, "panorama/styles/a.vcss", false),
                (Some(NodeType::PanelAttribute), Some("src"), "panorama/images/x_png.vtex", false),
                (Some(NodeType::PanelAttribute), Some("src"), "{resources}/videos/a.webm", true),
            ]
        );
        assert_eq!(l.image_refs(), ["panorama/images/x_png.vtex"]);
    }

    #[test]
    fn edits_change_only_their_leaves() {
        let l = sample();
        let block = l.encode().unwrap();
        assert_eq!(Layout::decode(&block).unwrap().encode().unwrap(), block);
        let mut e = l.clone();
        let label = l.panels()[1].attribute("text").unwrap().node.path().clone();
        e.set_text(&label, "Play now").unwrap();
        let empty = l.panels()[2].attribute("tooltip").unwrap().node.path().clone();
        e.set_text(&empty, "tip").unwrap();
        let img = l.references()[1].path.clone();
        e.set_reference(&img, "panorama/images/y_png.vtex").unwrap();
        let back = Layout::decode(&e.encode().unwrap()).unwrap();
        assert_eq!(back.panels()[1].text("text"), Some("Play now"));
        assert_eq!(back.panels()[2].text("tooltip"), Some("tip"));
        let before: Vec<_> = l.document().leaves().map(|(p, v)| (p.to_string(), v.to_value())).collect();
        let after: Vec<_> = back.document().leaves().map(|(p, v)| (p.to_string(), v.to_value())).collect();
        let changed: Vec<_> = after.iter().filter(|a| !before.contains(a)).map(|a| a.0.as_str()).collect();
        assert_eq!(changed.len(), 3, "{changed:?}");
        assert_eq!(before.len() + 1, after.len());
        assert!(matches!(e.set_text(&img, "x"), Err(LayoutError::WrongNode(..))));
        assert!(matches!(e.set_reference(&label, "x"), Err(LayoutError::WrongNode(..))));
    }

    #[test]
    fn a_block_without_the_root_is_refused() {
        let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        let doc = Document::new(header, obj(vec![("m_AST", obj(vec![]))]));
        assert!(matches!(Layout::decode(&doc.encode().unwrap()), Err(LayoutError::NoRoot)));
        assert!(matches!(Layout::decode(b"junk"), Err(LayoutError::Kv3(_))));
    }
}
