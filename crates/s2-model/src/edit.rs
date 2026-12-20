//! Edits that change only the intended KV3 leaves; every other node keeps its wire shape.

use s2_kv3::{Document, EditError, Node, Number, Path, Typed, Val, Version, WireType};
use s2_resource::rerl;

use crate::error::{Error, Result};
use crate::kv::{self, member};
use crate::model::{Kv3Block, Model};
use crate::view::attachment;

/// A change to one influence of an attachment; `None` keeps the stored value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AttachmentEdit {
    /// Which influence slot (0 for every single-bone attachment).
    pub influence: usize,
    /// The bone the influence follows.
    pub bone: Option<String>,
    pub offset: Option<[f32; 3]>,
    /// Quaternion x, y, z, w.
    pub rotation: Option<[f32; 4]>,
}

const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn attachments_path() -> Path {
    Path::root().key("m_attachments")
}

fn edit(index: usize) -> impl Fn(EditError) -> Error {
    move |source| Error::Edit { index, source }
}

// Resource names compare as the engine normalises them.
fn same_name(a: &str, b: &str) -> bool {
    a == b || rerl::resource_id(a) == rerl::resource_id(b)
}

// Index of the attachment whose key matches without regard to case, as the engine's dictionary finds it.
fn find_attachment(doc: &Document, name: &str) -> Option<usize> {
    let list = doc.get(&attachments_path())?;
    list.items().position(|x| member(x, "key").and_then(kv::str_of).is_some_and(|k| k.eq_ignore_ascii_case(name)))
}

fn set_vec(doc: &mut Document, at: &Path, v: &[f32]) -> Result<(), EditError> {
    for (axis, x) in v.iter().enumerate() {
        doc.set_number(&at.clone().index(axis), Number::Double(f64::from(*x)))?;
    }
    Ok(())
}

// One influence slot written whole.
fn set_slot(doc: &mut Document, base: &Path, k: usize, bone: &str, offset: [f32; 3], rotation: [f32; 4], weight: f32) -> Result<(), EditError> {
    doc.set_str(&base.clone().key("m_influenceNames").index(k), bone)?;
    set_vec(doc, &base.clone().key("m_vInfluenceOffsets").index(k), &offset)?;
    set_vec(doc, &base.clone().key("m_vInfluenceRotations").index(k), &rotation)?;
    doc.set_number(&base.clone().key("m_influenceWeights").index(k), Number::Double(f64::from(weight)))?;
    doc.set_bool(&base.clone().key("m_bInfluenceRootTransform").index(k), false)
}

fn floats(v: &[f32]) -> Val {
    Val::Typed(Typed { elem: WireType::Float, flag: None, items: v.iter().map(|x| Val::Float(*x)).collect() })
}

/// An attachment as Valve's saver writes one, in the wire types of the document's version.
pub(crate) fn template(version: Version) -> Node {
    let (aux, one) = match version {
        Version::V5 => (WireType::ArrayTypedAux, WireType::UInt32One),
        Version::V4 => (WireType::ArrayTypedByteLength, WireType::Int64One),
    };
    let s = |t: &str| Node::new(WireType::String, Val::String(t.to_owned()));
    let typed = |ty, elem, items| Node::new(ty, Val::Typed(Typed { elem, flag: None, items }));
    let names = typed(WireType::ArrayTypedByteLength, WireType::String, vec![Val::String(String::new()); 3]);
    let rot = typed(WireType::ArrayTypedByteLength, aux, vec![floats(&IDENTITY); 3]);
    let off = typed(WireType::ArrayTypedByteLength, aux, vec![floats(&[0.0; 3]); 3]);
    let weights = typed(aux, WireType::Float, vec![Val::Float(1.0), Val::Float(0.0), Val::Float(0.0)]);
    let roots = typed(WireType::ArrayTypedByteLength, WireType::False, vec![Val::None; 3]);
    let value = Node::new(
        WireType::Object,
        Val::Object(vec![
            ("m_name".into(), s("")),
            ("m_influenceNames".into(), names),
            ("m_vInfluenceRotations".into(), rot),
            ("m_vInfluenceOffsets".into(), off),
            ("m_influenceWeights".into(), weights),
            ("m_bInfluenceRootTransform".into(), roots),
            ("m_nInfluences".into(), Node::new(one, Val::None)),
            ("m_bIgnoreRotation".into(), Node::new(WireType::False, Val::None)),
        ]),
    );
    Node::new(WireType::Object, Val::Object(vec![("key".into(), s("")), ("value".into(), value)]))
}

// A new single-bone attachment shaped like `like`.
pub(crate) fn new_attachment(like: Node, version: Version, name: &str, bone: &str, offset: [f32; 3], rotation: [f32; 4]) -> Result<Node, EditError> {
    let header = s2_kv3::Header { version, format: s2_kv3::Guid::GENERIC, compression: s2_kv3::Compression::None, dict_id: 0 };
    let mut d = Document::new(header, like);
    let v = Path::root().key("value");
    d.set_str(&Path::root().key("key"), name)?;
    d.set_str(&v.clone().key("m_name"), name)?;
    let slots = d.get(&v.clone().key("m_influenceNames")).map_or(0, |n| n.len());
    for k in 0..slots {
        let (b, o, r, w) = if k == 0 { (bone, offset, rotation, 1.0) } else { ("", [0.0; 3], IDENTITY, 0.0) };
        set_slot(&mut d, &v, k, b, o, r, w)?;
    }
    d.set_number(&v.clone().key("m_nInfluences"), Number::UInt(1))?;
    d.set_bool(&v.key("m_bIgnoreRotation"), false)?;
    Ok(d.root)
}

impl Model<'_> {
    fn bone_names(&self) -> Result<Vec<String>> {
        Ok(self.skeleton()?.into_iter().map(|b| b.name).collect())
    }

    /// Sets one influence of the attachment `name` in every mesh, adding the attachment where a mesh lacks it.
    /// A new attachment needs `bone` and influence 0; its offset and rotation default to zero and identity.
    pub fn set_attachment(&mut self, name: &str, e: &AttachmentEdit) -> Result<()> {
        if self.mdats.is_empty() {
            return Err(Error::NoMeshes);
        }
        let bones = self.bone_names()?;
        if let Some(b) = &e.bone {
            // An empty name is a slot without a bone, as unused slots and some game attachments have.
            if !b.is_empty() && !bones.is_empty() && !bones.iter().any(|n| n == b) {
                return Err(Error::NoBone(b.clone()));
            }
        }
        // A model-wide template keeps new entries shaped like the model's own.
        let like = self.mdats.iter().find_map(|b| {
            Some((b.doc.header.version, b.doc.get(&attachments_path())?.items().next().map(|x| Node { ty: x.ty, flag: x.flag, value: x.value.clone() })?))
        });
        let mut mdats = self.mdats.clone();
        for b in &mut mdats {
            upsert(b, name, e, like.as_ref())?;
        }
        self.mdats = mdats;
        Ok(())
    }

    /// Replaces material `old` with `new` in every draw call and material group; returns how many references changed.
    /// The reference list follows; the engine itself loads each material by the name in the document.
    pub fn replace_material(&mut self, old: &str, new: &str) -> Result<usize> {
        let mut mdats = self.mdats.clone();
        let mut data = self.data.clone();
        let mut n = 0;
        for b in &mut mdats {
            for p in material_paths(&b.doc, old) {
                b.doc_mut().set_str(&p, new).map_err(edit(b.index))?;
                n += 1;
            }
        }
        for p in group_paths(&data.doc, old) {
            data.doc_mut().set_str(&p, new).map_err(edit(data.index))?;
            n += 1;
        }
        if n == 0 {
            return Err(Error::NoMaterial(old.to_owned()));
        }
        let mut refs = self.refs()?;
        rerl::repoint(&mut refs, old, new, false);
        (self.mdats, self.data, self.refs) = (mdats, data, Some(refs));
        Ok(n)
    }

    /// Sets the material of one draw call; the reference list keeps `old` while anything still names it.
    pub fn set_draw_material(&mut self, mesh: usize, object: usize, draw: usize, new: &str) -> Result<()> {
        let missing = Error::NoDrawCall { mesh, object, draw };
        let at = self.meshes.get(mesh).ok_or(Error::NoDrawCall { mesh, object, draw })?.mdat;
        let path = Path::root().key("m_sceneObjects").index(object).key("m_drawCalls").index(draw).key("m_material");
        let b = self.mdats.get_mut(at).ok_or(missing)?;
        let old = b.doc.get(&path).and_then(|n| kv::str_of(n).map(str::to_owned)).ok_or(Error::NoDrawCall { mesh, object, draw })?;
        b.doc_mut().set_str(&path, new).map_err(edit(b.index))?;
        let still = self.mdats.iter().any(|b| !material_paths(&b.doc, &old).is_empty()) || !group_paths(&self.data.doc, &old).is_empty();
        let mut refs = self.refs()?;
        rerl::repoint(&mut refs, &old, new, still);
        self.refs = Some(refs);
        Ok(())
    }

    /// Sets `m_modelInfo.m_nFlags`.
    pub fn set_model_flags(&mut self, flags: u64) -> Result<()> {
        let index = self.data.index;
        self.data.doc_mut().set_number(&Path::root().key("m_modelInfo").key("m_nFlags"), Number::UInt(flags)).map_err(edit(index))
    }

    /// Sets one bone's flags in `m_modelSkeleton.m_nFlag`.
    pub fn set_bone_flags(&mut self, bone: &str, flags: u64) -> Result<()> {
        let i = self.bone_names()?.iter().position(|n| n == bone).ok_or_else(|| Error::NoBone(bone.to_owned()))?;
        let index = self.data.index;
        let path = Path::root().key("m_modelSkeleton").key("m_nFlag").index(i);
        self.data.doc_mut().set_number(&path, Number::UInt(flags)).map_err(edit(index))
    }
}

fn upsert(b: &mut Kv3Block, name: &str, e: &AttachmentEdit, like: Option<&(Version, Node)>) -> Result<()> {
    let index = b.index;
    if let Some(i) = find_attachment(&b.doc, name) {
        let item = b.doc.get(&attachments_path().index(i)).and_then(attachment).ok_or_else(|| Error::Field {
            index,
            path: format!("m_attachments[{i}]"),
            want: "an attachment",
        })?;
        if e.influence >= item.influences.len() {
            return Err(Error::Influence { name: name.to_owned(), influence: e.influence, count: item.influences.len() });
        }
        let base = attachments_path().index(i).key("value");
        let k = e.influence;
        let doc = b.doc_mut();
        if let Some(bone) = &e.bone {
            doc.set_str(&base.clone().key("m_influenceNames").index(k), bone).map_err(edit(index))?;
        }
        if let Some(o) = e.offset {
            set_vec(doc, &base.clone().key("m_vInfluenceOffsets").index(k), &o).map_err(edit(index))?;
        }
        if let Some(r) = e.rotation {
            set_vec(doc, &base.key("m_vInfluenceRotations").index(k), &r).map_err(edit(index))?;
        }
        return Ok(());
    }
    let bone = e.bone.as_deref().ok_or_else(|| Error::NeedsBone(name.to_owned()))?;
    if e.influence != 0 {
        return Err(Error::Influence { name: name.to_owned(), influence: e.influence, count: 1 });
    }
    let version = b.doc.header.version;
    let shape = match like {
        Some((v, n)) if *v == version => n.clone(),
        _ => template(version),
    };
    let node = new_attachment(shape, version, name, bone, e.offset.unwrap_or([0.0; 3]), e.rotation.unwrap_or(IDENTITY)).map_err(edit(index))?;
    let doc = b.doc_mut();
    let list = attachments_path();
    match doc.get(&list) {
        // An empty plain array becomes the typed array the saver writes for objects.
        Some(n) if n.is_empty() && matches!(n.value, Val::Array(_)) => {
            let slot = kv::node_mut(&mut doc.root, &list).ok_or_else(|| Error::Field { index, path: "m_attachments".into(), want: "an array" })?;
            *slot = Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Object, flag: None, items: vec![node.value] }));
        }
        Some(_) => doc.push(&list, node).map_err(edit(index))?,
        None => doc
            .insert_member(
                &Path::root(),
                "m_attachments",
                Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Object, flag: None, items: vec![node.value] })),
            )
            .map_err(edit(index))?,
    }
    Ok(())
}

fn material_paths(doc: &Document, name: &str) -> Vec<Path> {
    let mut out = Vec::new();
    let Some(objects) = doc.get(&Path::root().key("m_sceneObjects")) else { return out };
    for (o, obj) in objects.items().enumerate() {
        let Some(draws) = member(obj, "m_drawCalls") else { continue };
        for (d, dc) in draws.items().enumerate() {
            if member(dc, "m_material").and_then(kv::str_of).is_some_and(|m| same_name(m, name)) {
                out.push(Path::root().key("m_sceneObjects").index(o).key("m_drawCalls").index(d).key("m_material"));
            }
        }
    }
    out
}

fn group_paths(doc: &Document, name: &str) -> Vec<Path> {
    let mut out = Vec::new();
    let Some(groups) = doc.get(&Path::root().key("m_materialGroups")) else { return out };
    for (g, group) in groups.items().enumerate() {
        let Some(list) = member(group, "m_materials") else { continue };
        for (k, m) in list.items().enumerate() {
            if kv::str_of(m).is_some_and(|m| same_name(m, name)) {
                out.push(Path::root().key("m_materialGroups").index(g).key("m_materials").index(k));
            }
        }
    }
    out
}
