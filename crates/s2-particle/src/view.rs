//! The definition read as it is stored: function lists of class-plus-fields nodes, children and references.

use std::fmt;

use s2_kv3::{Flag, Node, NodeRef, Path, Seg, Val, WireType};

use crate::{Error, Format, Result};

/// The class every particle DATA block is an instance of.
pub const DEFINITION_CLASS: &str = "CParticleSystemDefinition";

/// The `m_nBehaviorVersion` the current compiler writes, and what a new file gets.
pub const BEHAVIOR_VERSION: i64 = 12;

/// The class of an `m_Children` entry, which stores none.
#[cfg(feature = "schema")]
pub(crate) const CHILD_CLASS: &str = "ParticleChildrenInfo_t";

/// Below behavior version 6: the initializers before this position are skipped when they set nothing new.
#[cfg(feature = "schema")]
pub(crate) const FIRST_OVERRIDE: &str = "m_nFirstMultipleOverride_BackwardCompat";

/// What the place an object is stored in says of it.
#[cfg(feature = "schema")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Origin {
    /// The behavior version of the system; `None` for what is not from one.
    pub behavior: Option<i64>,
    /// Whether an initializer is before [`FIRST_OVERRIDE`]; `None` where the engine does not read it.
    pub skips: Option<bool>,
}

/// The seven function lists of a definition, in the schema's member order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum List {
    PreEmission,
    Emitters,
    Initializers,
    Operators,
    Forces,
    Constraints,
    Renderers,
}

impl List {
    pub const ALL: [List; 7] = [List::PreEmission, List::Emitters, List::Initializers, List::Operators, List::Forces, List::Constraints, List::Renderers];

    /// The member that holds the list.
    pub fn key(self) -> &'static str {
        match self {
            List::PreEmission => "m_PreEmissionOperators",
            List::Emitters => "m_Emitters",
            List::Initializers => "m_Initializers",
            List::Operators => "m_Operators",
            List::Forces => "m_ForceGenerators",
            List::Constraints => "m_Constraints",
            List::Renderers => "m_Renderers",
        }
    }

    /// The base class every class of the list derives from.
    pub fn base(self) -> &'static str {
        match self {
            List::PreEmission => "CParticleFunctionPreEmission",
            List::Emitters => "CParticleFunctionEmitter",
            List::Initializers => "CParticleFunctionInitializer",
            List::Operators => "CParticleFunctionOperator",
            List::Forces => "CParticleFunctionForce",
            List::Constraints => "CParticleFunctionConstraint",
            List::Renderers => "CParticleFunctionRenderer",
        }
    }

    pub fn from_key(key: &str) -> Option<List> {
        List::ALL.into_iter().find(|l| l.key() == key)
    }

    /// The list and position a path starts with.
    pub fn at(path: &Path) -> Option<(List, usize)> {
        match path.segs() {
            [Seg::Key(k), Seg::Index(i), ..] => List::from_key(k).map(|l| (l, *i)),
            _ => None,
        }
    }

    pub fn from_base(base: &str) -> Option<List> {
        List::ALL.into_iter().find(|l| l.base() == base)
    }
}

impl fmt::Display for List {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

/// The definition's members as stored.
#[derive(Debug, Clone, Copy)]
pub struct System<'a> {
    members: &'a [(String, Node)],
    format: Format,
}

impl<'a> System<'a> {
    pub(crate) fn new(root: &'a Node, format: Format) -> Self {
        let members = match &root.value {
            Val::Object(m) => m.as_slice(),
            _ => &[],
        };
        System { members, format }
    }

    /// The format the tree is in; the engine converts it to the current one before reading.
    pub fn format(&self) -> Format {
        self.format
    }

    #[cfg(feature = "schema")]
    pub(crate) fn raw_members(&self) -> &'a [(String, Node)] {
        self.members
    }

    /// Every member in stored order, `_class` included.
    pub fn members(&self) -> impl Iterator<Item = (&'a str, NodeRef<'a>)> + 'a {
        self.members.iter().map(|(k, n)| (k.as_str(), node_ref(n)))
    }

    /// The first member with this name, as the engine looks members up.
    pub fn get(&self, key: &str) -> Option<NodeRef<'a>> {
        member(self.members, key).map(node_ref)
    }

    /// `m_nBehaviorVersion`; absent is 0, the constructor's value.
    pub fn behavior_version(&self) -> i64 {
        self.get("m_nBehaviorVersion").and_then(|n| n.as_i64()).unwrap_or(0)
    }

    /// The position in the list before which initializers are skipped when they set nothing new, if the engine reads one.
    /// A negative one, the default, means all of them.
    #[cfg(feature = "schema")]
    pub(crate) fn first_override(&self, list: List) -> Option<usize> {
        let read = list == List::Initializers && self.behavior_version() < 6;
        self.get(FIRST_OVERRIDE).filter(|_| read).and_then(|n| n.as_i64()).and_then(|l| usize::try_from(l).ok())
    }

    /// The entries of one list; an absent list is empty.
    pub fn functions(&self, list: List) -> Vec<Entry<'a>> {
        let Some(node) = member(self.members, list.key()) else { return Vec::new() };
        #[cfg(feature = "schema")]
        let (behavior, limit) = (self.behavior_version(), self.first_override(list));
        #[cfg(feature = "schema")]
        let read = list == List::Initializers && behavior < 6;
        items(node)
            .enumerate()
            .map(|(index, (ty, v))| match (ty, v) {
                (WireType::Object, Val::Object(m)) => Entry::Function(Function {
                    list,
                    index,
                    members: m,
                    format: self.format,
                    #[cfg(feature = "schema")]
                    origin: Origin { behavior: Some(behavior), skips: read.then(|| !limit.is_some_and(|l| index >= l)) },
                }),
                _ => Entry::Null,
            })
            .collect()
    }

    /// Every function of every list, null entries left out, lists in schema order.
    pub fn all_functions(&self) -> Vec<Function<'a>> {
        List::ALL.into_iter().flat_map(|l| self.functions(l)).filter_map(Entry::function).collect()
    }

    /// `m_Children` in stored order.
    pub fn children(&self) -> Vec<Child<'a>> {
        let Some(node) = member(self.members, "m_Children") else { return Vec::new() };
        items(node)
            .filter_map(|(_, v)| match v {
                Val::Object(m) => Some(m.as_slice()),
                _ => None,
            })
            .enumerate()
            .map(|(index, members)| Child { index, members, format: self.format })
            .collect()
    }

    /// Every string with the resource flag, in document order: what RERL lists.
    pub fn references(&self) -> Vec<Reference<'a>> {
        let mut out = Vec::new();
        for (k, n) in self.members {
            collect_refs(n.ty, n.flag, &n.value, Path::root().key(k.as_str()), &mut out);
        }
        out
    }
}

/// One element of a function list: a function, or a null the engine drops.
#[derive(Debug, Clone, Copy)]
pub enum Entry<'a> {
    Null,
    Function(Function<'a>),
}

impl<'a> Entry<'a> {
    pub fn function(self) -> Option<Function<'a>> {
        match self {
            Entry::Function(f) => Some(f),
            Entry::Null => None,
        }
    }
}

/// A function as stored: its `_class` and the members the compiler wrote.
#[derive(Debug, Clone, Copy)]
pub struct Function<'a> {
    pub list: List,
    /// Position in the list, nulls counted.
    pub index: usize,
    members: &'a [(String, Node)],
    format: Format,
    #[cfg(feature = "schema")]
    pub(crate) origin: Origin,
}

impl<'a> Function<'a> {
    /// The format of the file the function is in.
    pub fn format(&self) -> Format {
        self.format
    }

    pub fn class(&self) -> &'a str {
        member(self.members, "_class")
            .and_then(|n| match &n.value {
                Val::String(s) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or_default()
    }

    #[cfg(feature = "schema")]
    pub(crate) fn members(&self) -> &'a [(String, Node)] {
        self.members
    }

    /// The members other than `_class`, in stored order.
    pub fn fields(&self) -> impl Iterator<Item = (&'a str, NodeRef<'a>)> + 'a {
        self.members.iter().filter(|(k, _)| k != "_class").map(|(k, n)| (k.as_str(), node_ref(n)))
    }

    /// The first member with this name.
    pub fn get(&self, key: &str) -> Option<NodeRef<'a>> {
        member(self.members, key).map(node_ref)
    }

    /// Where the function sits in the document.
    pub fn path(&self) -> Path {
        Path::root().key(self.list.key()).index(self.index)
    }
}

/// One `m_Children` entry.
#[derive(Debug, Clone, Copy)]
pub struct Child<'a> {
    pub index: usize,
    members: &'a [(String, Node)],
    format: Format,
}

impl<'a> Child<'a> {
    /// The format of the file the entry is in.
    pub fn format(&self) -> Format {
        self.format
    }

    /// `m_ChildRef`: the child system's name; empty is a null handle.
    pub fn name(&self) -> Option<&'a str> {
        member(self.members, "m_ChildRef").and_then(|n| match &n.value {
            Val::String(s) => Some(s.as_str()),
            _ => None,
        })
    }

    /// `m_bEndCap`; absent is false.
    pub fn end_cap(&self) -> bool {
        self.get("m_bEndCap").and_then(|n| n.as_bool()).unwrap_or(false)
    }

    /// `m_flDelay`; absent is 0.
    pub fn delay(&self) -> f64 {
        self.get("m_flDelay").and_then(|n| n.as_f64()).unwrap_or(0.0)
    }

    #[cfg(feature = "schema")]
    pub(crate) fn members(&self) -> &'a [(String, Node)] {
        self.members
    }

    pub fn get(&self, key: &str) -> Option<NodeRef<'a>> {
        member(self.members, key).map(node_ref)
    }

    pub fn fields(&self) -> impl Iterator<Item = (&'a str, NodeRef<'a>)> + 'a {
        self.members.iter().map(|(k, n)| (k.as_str(), node_ref(n)))
    }
}

/// A flagged resource string and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference<'a> {
    pub path: Path,
    pub name: &'a str,
}

impl Reference<'_> {
    /// The resource kind by extension: `vtex`, `vpcf`, `vmat`, `vmdl`, `vsnap`.
    pub fn extension(&self) -> Option<&str> {
        let file = self.name.rsplit('/').next().unwrap_or(self.name);
        file.rsplit_once('.').map(|(_, ext)| ext)
    }
}

pub(crate) fn member<'a>(members: &'a [(String, Node)], key: &str) -> Option<&'a Node> {
    members.iter().find(|(k, _)| k == key).map(|(_, n)| n)
}

pub(crate) fn node_ref(n: &Node) -> NodeRef<'_> {
    NodeRef { ty: n.ty, flag: n.flag, value: &n.value }
}

/// The items of an array node, typed or not, as type and value; nothing for other nodes.
pub(crate) fn items(node: &Node) -> Box<dyn Iterator<Item = (WireType, &Val)> + '_> {
    match &node.value {
        Val::Array(a) => Box::new(a.iter().map(|n| (n.ty, &n.value))),
        Val::Typed(t) => Box::new(t.items.iter().map(move |v| (t.elem, v))),
        _ => Box::new(std::iter::empty()),
    }
}

fn collect_refs<'a>(ty: WireType, flag: Option<Flag>, v: &'a Val, path: Path, out: &mut Vec<Reference<'a>>) {
    match v {
        Val::String(s) if ty == WireType::String && flag == Some(Flag::Resource) => out.push(Reference { path, name: s }),
        Val::Object(m) => m.iter().for_each(|(k, n)| collect_refs(n.ty, n.flag, &n.value, path.clone().key(k.as_str()), out)),
        Val::Array(a) => a.iter().enumerate().for_each(|(i, n)| collect_refs(n.ty, n.flag, &n.value, path.clone().index(i), out)),
        Val::Typed(t) => t.items.iter().enumerate().for_each(|(i, item)| collect_refs(t.elem, t.flag, item, path.clone().index(i), out)),
        _ => {}
    }
}

/// Gives flagged strings other names and counts the changed ones.
pub(crate) fn rename_refs(ty: WireType, flag: Option<Flag>, v: &mut Val, rename: &mut dyn FnMut(&str) -> Option<String>) -> usize {
    match v {
        Val::String(s) if ty == WireType::String && flag == Some(Flag::Resource) => match rename(s) {
            Some(new) if !new.is_empty() && new != *s => {
                *s = new;
                1
            }
            _ => 0,
        },
        Val::Object(m) => m.iter_mut().map(|(_, n)| rename_refs(n.ty, n.flag, &mut n.value, rename)).sum(),
        Val::Array(a) => a.iter_mut().map(|n| rename_refs(n.ty, n.flag, &mut n.value, rename)).sum(),
        Val::Typed(t) => t.items.iter_mut().map(|i| rename_refs(t.elem, t.flag, i, rename)).sum(),
        _ => 0,
    }
}

/// What every view relies on and the engine refuses otherwise: the root class, lists of objects or nulls, each with `_class`.
pub(crate) fn check(root: &Node) -> Result<()> {
    let Val::Object(members) = &root.value else { return Err(Error::RootNotObject(root.ty)) };
    let class = member(members, "_class").and_then(|n| match &n.value {
        Val::String(s) => Some(s.as_str()),
        _ => None,
    });
    if class != Some(DEFINITION_CLASS) {
        return Err(Error::RootClass(class.map(str::to_owned)));
    }
    for list in List::ALL {
        let Some(node) = member(members, list.key()) else { continue };
        let path = Path::root().key(list.key());
        if !matches!(node.value, Val::Array(_) | Val::Typed(_)) {
            return Err(Error::NotAList { path, ty: node.ty });
        }
        for (i, (ty, v)) in items(node).enumerate() {
            match v {
                Val::None if ty == WireType::Null => {}
                Val::Object(m) => {
                    if !matches!(member(m, "_class").map(|n| &n.value), Some(Val::String(_))) {
                        return Err(Error::MissingClass { path: path.index(i) });
                    }
                }
                _ => return Err(Error::NotAnObject { path: path.index(i), ty }),
            }
        }
    }
    if let Some(node) = member(members, "m_Children") {
        let path = Path::root().key("m_Children");
        if !matches!(node.value, Val::Array(_) | Val::Typed(_)) {
            return Err(Error::NotAList { path, ty: node.ty });
        }
        if let Some((i, (ty, _))) = items(node).enumerate().find(|(_, (_, v))| !matches!(v, Val::Object(_))) {
            return Err(Error::NotAnObject { path: path.index(i), ty });
        }
    }
    Ok(())
}
