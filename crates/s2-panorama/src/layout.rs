//! The layout tree of a compiled layout: the `LaCo` block, KV3 `{ m_AST: { m_pRoot: node } }`.
//!
//! The engine builds a layout from this tree, not from XML text (the DATA body is empty in every game layout; only
//! when there is no `LaCo` does it parse the body as XML). A node is `{ eType, name?, child?, vecChildren?,
//! sourceLineColumn? }`; its children are `child` first, then the items of `vecChildren`. Reads go through a typed
//! view; edits go through `s2-kv3`, so every other byte of the block stays as it was.

use s2_kv3::{Document, EditError, Node as KvNode, NodeRef, Path, Val, WireType};

use crate::link::NamedPaths;
use crate::table::ImageInfo;
use crate::{File, Synced};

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
    #[error("reference target {target:?}: {reason}")]
    BadTarget { target: String, reason: &'static str },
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
    ///
    /// The compiler puts only `REFERENCE_COMPILED` images in the table and `RERL`, so a text value that holds a
    /// URL (`file://{images}/x.png`) is resolved by the panel when it runs and is never sized by the table: setting
    /// one leaves nothing stale.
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
    ///
    /// A compiled slot takes only a compiled resource path the engine opens as is ([`check_compiled`]): no scheme,
    /// no `{name}`, no source extension, `/` separators, and an extension the slot loads. This changes the tree
    /// alone: the file's image table and `RERL` still name the old image. [`File::set_layout_reference`] (or
    /// [`File::edit_layout`]) makes the whole change; a caller of this one brings them in step with
    /// [`File::sync_images`].
    pub fn set_reference(&mut self, reference: &Path, target: &str) -> Result<(), LayoutError> {
        let Some(r) = self.references().into_iter().find(|r| r.path == *reference) else {
            return Err(LayoutError::WrongNode(reference.clone(), "reference"));
        };
        if r.passthrough {
            if target.is_empty() || target.contains('\0') {
                return Err(LayoutError::BadTarget { target: target.to_owned(), reason: "a passthrough path is not empty and has no NUL" });
            }
        } else {
            check_compiled(r.section, target)?;
        }
        Ok(self.doc.set_str(&reference.clone().key("name"), target)?)
    }

    /// The node at a KV3 path.
    pub fn node(&self, path: &Path) -> Option<Node<'_>> {
        let value = self.doc.get(path)?;
        matches!(value.value, Val::Object(_)).then(|| Node { path: path.clone(), value })
    }
}

/// Refuses a `REFERENCE_COMPILED` target the engine would not open as is in this section: it must already be the
/// compiled resource path ([`crate::link::resolve`] gives it back unchanged, so no scheme, no `{name}`, no source
/// extension, no `\`) and carry an extension the slot loads: `.vcss` under `Styles`, `.vts` or `.vjs` under
/// `Scripts`, `.vtex`, `.vsvg` or `.vxml` in an attribute. An image path must also fit the table (259 bytes).
///
/// When the layout is built the name becomes `s2r://name` (`sub_180159690`), so the engine would map a source
/// extension too; the compiler never writes one, and the table and `RERL` only match compiled names.
pub fn check_compiled(section: Option<NodeType>, target: &str) -> Result<(), LayoutError> {
    let bad = |reason| Err(LayoutError::BadTarget { target: target.to_owned(), reason });
    if target.is_empty() || target.contains('\0') {
        return bad("empty or holds a NUL");
    }
    if crate::link::resolve(target, &NamedPaths::game()).as_deref() != Ok(target) {
        return bad("not a compiled resource path (a scheme, a {name}, a source extension or a backslash)");
    }
    let ext = target.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
    let fits = match section {
        Some(NodeType::Styles) => ext == "vcss",
        Some(NodeType::Scripts) => ext == "vts" || ext == "vjs",
        _ => matches!(ext.as_str(), "vtex" | "vsvg" | "vxml"),
    };
    if !fits {
        return bad("an extension this reference does not load");
    }
    if crate::table::is_image(target) && target.len() > crate::MAX_PATH {
        return bad("longer than a table path (259 bytes)");
    }
    Ok(())
}

impl File<'_> {
    /// The `LaCo` tree of a layout.
    pub fn layout(&self) -> Result<Layout, LayoutError> {
        Layout::decode(self.block(s2_resource::FourCC::LACO).ok_or(LayoutError::NoBlock)?)
    }

    /// Writes this tree as the file's `LaCo` block. The table and `RERL` are left as they are; [`File::edit_layout`]
    /// keeps them in step.
    pub fn set_layout(&mut self, layout: &Layout) -> crate::Result<()> {
        let bytes = layout.encode()?;
        self.set_block(s2_resource::FourCC::LACO, bytes)
    }

    /// Edits the tree and writes it back, then brings the image table and `RERL` in step with the images it names
    /// ([`File::sync_images`]; `lookup` gives a new image's size and source CRC). On an error nothing changes.
    pub fn edit_layout<T>(
        &mut self,
        edit: impl FnOnce(&mut Layout) -> Result<T, LayoutError>,
        lookup: impl FnMut(&str) -> Option<ImageInfo>,
    ) -> crate::Result<(T, Synced)> {
        let before = self.named_images()?;
        let mut layout = self.layout()?;
        let out = edit(&mut layout)?;
        let saved = self.replaced.clone();
        self.set_layout(&layout)?;
        match self.sync_images(&before, lookup) {
            Ok(s) => Ok((out, s)),
            Err(e) => {
                self.replaced = saved;
                Err(e)
            }
        }
    }

    /// Points a reference at another file and keeps the table and `RERL` in step. A compiled slot takes a source
    /// form too (`file://{images}/x.png`, `s2r://a/x.svg`, `a/x.png`), resolved through `named` as the engine
    /// resolves it; the result must be a path the slot loads ([`check_compiled`]). A passthrough slot takes the
    /// text as written.
    pub fn set_layout_reference(
        &mut self,
        reference: &Path,
        target: &str,
        named: &NamedPaths,
        lookup: impl FnMut(&str) -> Option<ImageInfo>,
    ) -> crate::Result<Synced> {
        let passthrough = self.layout()?.references().into_iter().find(|r| r.path == *reference).map(|r| r.passthrough);
        let target = match passthrough {
            Some(false) => {
                crate::link::resolve(target, named).map_err(|_| LayoutError::BadTarget { target: target.to_owned(), reason: "names no game file" })?
            }
            _ => target.to_owned(),
        };
        Ok(self.edit_layout(|l| l.set_reference(reference, &target), lookup)?.1)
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
    fn child_comes_before_vec_children() {
        // No game node has both; the engine reads `child` first.
        let kids = arr(vec![node("PANEL", Some("Second"), vec![]), node("PANEL", Some("Third"), vec![])]);
        let root = obj(vec![("eType", s("ROOT")), ("vecChildren", kids), ("child", node("PANEL", Some("First"), vec![]))]);
        let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        let l = Layout::from_document(Document::new(header, obj(vec![("m_AST", obj(vec![("m_pRoot", root)]))]))).unwrap();
        let names: Vec<_> = l.root().children().iter().map(|c| c.name().unwrap()).collect();
        assert_eq!(names, ["First", "Second", "Third"]);
        assert_eq!(l.root().children()[0].path().to_string(), root_path().key("child").to_string());
    }

    #[test]
    fn compiled_slots_take_only_compiled_paths() {
        let mut l = sample();
        let img = l.references()[1].path.clone();
        let style = l.references()[0].path.clone();
        for bad in ["x.png", "file://{images}/x.png", "s2r://panorama/images/x_png.vtex", "{images}/x_png.vtex", "a\\x_png.vtex", "x.vcss", "", "x.txt"] {
            assert!(matches!(l.set_reference(&img, bad), Err(LayoutError::BadTarget { .. })), "{bad}");
        }
        assert!(matches!(l.set_reference(&style, "panorama/images/a_png.vtex"), Err(LayoutError::BadTarget { .. })));
        assert_eq!(l, sample());
        l.set_reference(&img, "panorama/images/b.vsvg").unwrap();
        l.set_reference(&style, "panorama/styles/b.vcss").unwrap();
        let video = l.references()[2].path.clone();
        l.set_reference(&video, "{resources}/videos/b.webm").unwrap();
        assert!(l.set_reference(&video, "").is_err());
    }

    fn layout_file(l: &Layout, images: &[(&str, u16, u16)]) -> Vec<u8> {
        use crate::file::tests::container;
        use s2_resource::rerl::{self, ExtRef};
        use s2_resource::FourCC;
        let mut d = crate::Data::new(crate::Kind::Layout, 3);
        d.set_images(images.iter().map(|(p, w, h)| crate::ImageRef::new(*p, *w, *h, Some(1)).unwrap()).collect()).unwrap();
        let refs: Vec<ExtRef> = images.iter().filter(|i| i.0.ends_with(".vtex")).map(|i| ExtRef::named(i.0)).collect();
        let mut blocks = Vec::new();
        if !refs.is_empty() {
            blocks.push((FourCC::RERL, rerl::write(&refs)));
        }
        blocks.extend([(FourCC::RED2, vec![0; 16]), (FourCC::DATA, d.to_bytes()), (FourCC::LACO, l.encode().unwrap())]);
        container(3, &blocks)
    }

    #[test]
    fn a_file_reference_edit_is_whole() {
        let l = sample();
        let bytes = layout_file(&l, &[("panorama/images/x_png.vtex", 10, 10)]);
        let mut f = File::parse(&bytes, crate::Kind::Layout).unwrap();
        let img = l.references()[1].path.clone();
        let g = NamedPaths::game();
        let info = |w| Some(ImageInfo { width: w, height: w, source_crc: 5 });
        // Refused: nothing changes.
        assert!(f.set_layout_reference(&img, "panel://x", &g, |_| info(1)).is_err());
        assert!(f.set_layout_reference(&img, "file://{images}/x.css", &g, |_| info(1)).is_err());
        assert_eq!(f.to_bytes().unwrap(), bytes);
        let s = f.set_layout_reference(&img, "file://{images}/y.png", &g, |_| info(64)).unwrap();
        assert_eq!((s.added, s.removed), (vec!["panorama/images/y_png.vtex".to_owned()], vec!["panorama/images/x_png.vtex".to_owned()]));
        let out1 = f.to_bytes().unwrap();
        let back = File::parse(&out1, crate::Kind::Layout).unwrap();
        assert_eq!(back.layout().unwrap().image_refs(), ["panorama/images/y_png.vtex"]);
        assert_eq!(back.data().images().iter().map(|i| (i.path.as_str(), i.width)).collect::<Vec<_>>(), [("panorama/images/y_png.vtex", 64)]);
        assert_eq!(back.rerl().unwrap().into_iter().map(|r| r.name).collect::<Vec<_>>(), ["panorama/images/y_png.vtex"]);
        // To a vector image: no texture is left, so RERL goes.
        let mut f = back.clone();
        f.set_layout_reference(&img, "s2r://panorama/images/z.svg", &g, |_| info(0)).unwrap();
        let out2 = f.to_bytes().unwrap();
        let back = File::parse(&out2, crate::Kind::Layout).unwrap();
        assert_eq!(back.data().images()[0].path, "panorama/images/z.vsvg");
        assert!(back.rerl().unwrap().is_empty() && back.resource().find(s2_resource::FourCC::RERL).is_none());
    }

    #[test]
    fn a_failed_layout_sync_changes_nothing() {
        let l = sample();
        let bytes = layout_file(&l, &[("panorama/images/x_png.vtex", 10, 10)]);
        let mut f = File::parse(&bytes, crate::Kind::Layout).unwrap();
        let name = l.references()[1].path.clone().key("name");
        // The tree takes the long name through the document; the table then refuses it.
        let long = format!("panorama/images/{}_png.vtex", "x".repeat(300));
        let info = |_: &str| Some(ImageInfo { width: 1, height: 1, source_crc: 1 });
        let r = f.edit_layout(|l| Ok(l.document_mut().set_str(&name, &long)?), info);
        assert!(matches!(r, Err(crate::Error::PathTooLong { .. })), "{r:?}");
        assert_eq!(f.to_bytes().unwrap(), bytes);
        assert_eq!(f.layout().unwrap(), l);
    }

    #[test]
    fn a_block_without_the_root_is_refused() {
        let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        let doc = Document::new(header, obj(vec![("m_AST", obj(vec![]))]));
        assert!(matches!(Layout::decode(&doc.encode().unwrap()), Err(LayoutError::NoRoot)));
        assert!(matches!(Layout::decode(b"junk"), Err(LayoutError::Kv3(_))));
    }
}
