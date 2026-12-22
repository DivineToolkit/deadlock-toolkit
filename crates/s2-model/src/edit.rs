//! Edits that change only the intended KV3 leaves; every other node keeps its wire shape.

use s2_kv3::{Document, EditError, Node, Number, Path, Typed, Val, Version, WireType};
use s2_resource::rerl;

use crate::error::{Error, Result};
use crate::kv::{self, member};
use crate::model::{Kv3Block, Model};
use crate::view::{attachment, Attachment, Influence};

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
    pub weight: Option<f32>,
    pub root_transform: Option<bool>,
    /// `m_bIgnoreRotation`, for the whole attachment.
    pub ignore_rotation: Option<bool>,
}

const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
// Influence slots of `CAttachment`.
const SLOTS: usize = 3;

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
#[cfg(test)]
pub(crate) fn new_attachment(like: Node, version: Version, name: &str, bone: &str, offset: [f32; 3], rotation: [f32; 4]) -> Result<Node, EditError> {
    let a = Attachment {
        key: name.to_owned(),
        name: name.to_owned(),
        influences: vec![Influence { bone: bone.to_owned(), offset, rotation, weight: 1.0, root_transform: false }],
        slots: 0,
        ignore_rotation: false,
    };
    shaped(like, version, &a)
}

// An attachment with the values of `a`, in the wire shape of `like`; slots past its influences are empty.
fn shaped(like: Node, version: Version, a: &Attachment) -> Result<Node, EditError> {
    let header = s2_kv3::Header { version, format: s2_kv3::Guid::GENERIC, compression: s2_kv3::Compression::None, dict_id: 0 };
    let mut d = Document::new(header, like);
    fill(&mut d, &Path::root(), a)?;
    Ok(d.root)
}

// Writes every field of `a` into the attachment entry at `at`.
fn fill(d: &mut Document, at: &Path, a: &Attachment) -> Result<(), EditError> {
    let v = at.clone().key("value");
    d.set_str(&at.clone().key("key"), &a.key)?;
    d.set_str(&v.clone().key("m_name"), &a.name)?;
    let slots = d.get(&v.clone().key("m_influenceNames")).map_or(0, |n| n.len());
    for k in 0..slots {
        match a.influences.get(k) {
            Some(i) => {
                set_slot(d, &v, k, &i.bone, i.offset, i.rotation, i.weight)?;
                d.set_bool(&v.clone().key("m_bInfluenceRootTransform").index(k), i.root_transform)?;
            }
            None => set_slot(d, &v, k, "", [0.0; 3], IDENTITY, 0.0)?,
        }
    }
    d.set_number(&v.clone().key("m_nInfluences"), Number::UInt(a.influences.len().max(1) as u64))?;
    d.set_bool(&v.key("m_bIgnoreRotation"), a.ignore_rotation)
}

/// Checks a new material name as the engine will load it: a `.vmat` path, without the compiled `_c` suffix.
fn check_material(name: &str) -> Result<()> {
    let bad = |reason| Err(Error::MaterialName { name: name.to_owned(), reason });
    let lower = name.to_ascii_lowercase();
    if name.is_empty() {
        return bad("empty: the engine loads it as no material");
    }
    if lower.ends_with("_c") {
        return bad("ends in _c: the engine adds _c itself");
    }
    if !lower.ends_with(".vmat") {
        return bad("not a .vmat path");
    }
    Ok(())
}

impl Model<'_> {
    // Bones an attachment may follow: the model skeleton's, else (props without one) the meshes' own.
    fn bone_names(&self) -> Result<Vec<String>> {
        let mut names: Vec<String> = self.skeleton()?.into_iter().map(|b| b.name).collect();
        if names.is_empty() {
            for m in self.meshes() {
                names.extend(m.skeleton()?.bones.into_iter().map(|b| b.name));
            }
        }
        Ok(names)
    }

    /// Sets one influence of the attachment `name` in every mesh. A mesh without it gets the whole attachment
    /// as the other meshes have it, so all meshes stay identical; when no mesh has it, it is made from the edit,
    /// which then needs `bone` and influence 0 (offset, rotation and weight default to zero, identity and 1).
    pub fn set_attachment(&mut self, name: &str, e: &AttachmentEdit) -> Result<()> {
        if self.mdats.is_empty() {
            return Err(Error::NoMeshes);
        }
        if let Some(b) = &e.bone {
            // An empty name is a slot without a bone; a model without bones is not checked (three props name "root").
            let bones = self.bone_names()?;
            if !b.is_empty() && !bones.is_empty() && !bones.iter().any(|n| n == b) {
                return Err(Error::NoBone(b.clone()));
            }
        }
        let mut mdats = self.mdats.clone();
        // The attachment as the meshes that have it carry it: they must agree.
        let mut source: Option<(Version, Node, Attachment)> = None;
        for b in &mdats {
            let Some(i) = find_attachment(&b.doc, name) else { continue };
            let n = b.doc.get(&attachments_path().index(i)).ok_or_else(|| Error::NoAttachment(name.to_owned()))?;
            let a = attachment(n).ok_or_else(|| Error::Field { index: b.index, path: format!("m_attachments[{i}]"), want: "an attachment" })?;
            match &source {
                Some((_, _, s)) if *s != a => return Err(Error::AttachmentsDisagree(name.to_owned())),
                Some(_) => {}
                None => source = Some((b.doc.header.version, Node { ty: n.ty, flag: n.flag, value: n.value.clone() }, a)),
            }
        }
        let like = mdats.iter().find_map(|b| {
            Some((b.doc.header.version, b.doc.get(&attachments_path())?.items().next().map(|x| Node { ty: x.ty, flag: x.flag, value: x.value.clone() })?))
        });
        for b in &mut mdats {
            if find_attachment(&b.doc, name).is_some() {
                continue;
            }
            let version = b.doc.header.version;
            let node = match &source {
                Some((v, n, _)) if *v == version => n.clone(),
                Some((_, _, a)) => shaped(shape_for(like.as_ref(), version), version, a).map_err(edit(b.index))?,
                None => {
                    let bone = e.bone.as_deref().ok_or_else(|| Error::NeedsBone(name.to_owned()))?;
                    if e.influence != 0 {
                        return Err(Error::Influence { name: name.to_owned(), influence: e.influence, count: 1 });
                    }
                    let a = Attachment {
                        key: name.to_owned(),
                        name: name.to_owned(),
                        influences: vec![Influence {
                            bone: bone.to_owned(),
                            offset: e.offset.unwrap_or([0.0; 3]),
                            rotation: e.rotation.unwrap_or(IDENTITY),
                            weight: e.weight.unwrap_or(1.0),
                            root_transform: e.root_transform.unwrap_or(false),
                        }],
                        slots: 0,
                        ignore_rotation: e.ignore_rotation.unwrap_or(false),
                    };
                    shaped(shape_for(like.as_ref(), version), version, &a).map_err(edit(b.index))?
                }
            };
            append(b, node)?;
        }
        for b in &mut mdats {
            update(b, name, e)?;
        }
        // Every mesh ends with the same attachment.
        let mut seen: Option<Attachment> = None;
        for b in &mdats {
            let i = find_attachment(&b.doc, name).ok_or_else(|| Error::NoAttachment(name.to_owned()))?;
            let a = b.doc.get(&attachments_path().index(i)).and_then(attachment);
            match (&seen, a) {
                (_, None) => return Err(Error::AttachmentsDisagree(name.to_owned())),
                (Some(s), Some(a)) if *s != a => return Err(Error::AttachmentsDisagree(name.to_owned())),
                (None, Some(a)) => seen = Some(a),
                _ => {}
            }
        }
        self.mdats = mdats;
        Ok(())
    }

    /// Writes the whole attachment `a` into every mesh: in place where a mesh has its key (any case), keeping its
    /// position and wire shape; a mesh without it gets it where the other meshes have it (after the same
    /// predecessor), or at the end when no mesh has it, so the meshes keep one order as in every game model.
    /// Slots past its influences are written empty; it needs 1 to 3 influences (`CAttachment` holds 3), each with
    /// an empty bone name or one a skeleton of the model or its stored copy of this attachment names.
    pub fn put_attachment(&mut self, a: &Attachment) -> Result<()> {
        if self.mdats.is_empty() {
            return Err(Error::NoMeshes);
        }
        if a.influences.is_empty() || a.influences.len() > SLOTS {
            return Err(Error::Influence { name: a.key.clone(), influence: a.influences.len(), count: SLOTS });
        }
        // Bones of the skeletons, and those the meshes' own copies of this attachment already name (six game models
        // name bones no skeleton has).
        let mut bones = self.bone_names()?;
        for m in self.meshes() {
            bones.extend(m.skeleton()?.bones.into_iter().map(|b| b.name));
            let same = m.attachments()?.into_iter().filter(|x| x.key.eq_ignore_ascii_case(&a.key));
            bones.extend(same.flat_map(|x| x.influences.into_iter().map(|i| i.bone)));
        }
        // An empty name is a slot without a bone (845 game influences); any other name must be one of these.
        if let Some(i) = a.influences.iter().find(|i| !i.bone.is_empty() && !bones.contains(&i.bone)) {
            return Err(Error::NoBone(i.bone.clone()));
        }
        let mut mdats = self.mdats.clone();
        let like = mdats.iter().find_map(|b| {
            Some((b.doc.header.version, b.doc.get(&attachments_path())?.items().next().map(|x| Node { ty: x.ty, flag: x.flag, value: x.value.clone() })?))
        });
        // The keys of a mesh that has it, so a mesh without it gets it at the same place.
        let order = mdats.iter().map(|b| attachment_keys(&b.doc)).find(|k| k.iter().any(|x| x.eq_ignore_ascii_case(&a.key)));
        for b in &mut mdats {
            let index = b.index;
            match find_attachment(&b.doc, &a.key) {
                Some(i) => {
                    let at = attachments_path().index(i);
                    // Only a real change touches the document, so an unchanged block keeps its bytes.
                    let mut doc = b.doc.clone();
                    fill(&mut doc, &at, a).map_err(edit(index))?;
                    if doc != b.doc {
                        *b.doc_mut() = doc;
                    }
                }
                None => {
                    let version = b.doc.header.version;
                    let node = shaped(shape_for(like.as_ref(), version), version, a).map_err(edit(index))?;
                    let at = order.as_deref().map(|o| place(o, &attachment_keys(&b.doc), &a.key));
                    append_at(b, node, at)?;
                }
            }
        }
        for b in &mdats {
            let i = find_attachment(&b.doc, &a.key).ok_or_else(|| Error::NoAttachment(a.key.clone()))?;
            let got = b.doc.get(&attachments_path().index(i)).and_then(attachment);
            if got.as_ref().is_none_or(|g| g.key != a.key || g.name != a.name || g.influences != a.influences || g.ignore_rotation != a.ignore_rotation) {
                return Err(Error::Field { index: b.index, path: format!("m_attachments[{i}]"), want: "the attachment as given" });
            }
        }
        self.mdats = mdats;
        Ok(())
    }

    /// Removes the attachment `name` (any case) from every mesh; a list left empty becomes the plain empty array the saver writes.
    pub fn remove_attachment(&mut self, name: &str) -> Result<()> {
        let mut mdats = self.mdats.clone();
        let mut found = false;
        for b in &mut mdats {
            let Some(i) = find_attachment(&b.doc, name) else { continue };
            found = true;
            let index = b.index;
            let doc = b.doc_mut();
            doc.remove(&attachments_path(), i).map_err(edit(index))?;
            if doc.get(&attachments_path()).is_some_and(|n| n.is_empty()) {
                let slot =
                    kv::node_mut(&mut doc.root, &attachments_path()).ok_or_else(|| Error::Field { index, path: "m_attachments".into(), want: "an array" })?;
                *slot = Node::new(WireType::Array, Val::Array(Vec::new()));
            }
        }
        if !found {
            return Err(Error::NoAttachment(name.to_owned()));
        }
        self.mdats = mdats;
        Ok(())
    }

    /// Sets `m_modelInfo.m_keyValueText`, which must read as KV3 text.
    pub fn set_key_value_text(&mut self, text: &str) -> Result<()> {
        crate::kvtext::parse(text).map_err(Error::KeyValueText)?;
        let index = self.data.index;
        self.data.doc_mut().set_str(&Path::root().key("m_modelInfo").key("m_keyValueText"), text).map_err(edit(index))
    }

    /// Replaces material `old` with `new` in every draw call and material group; returns how many references changed.
    /// The reference list follows; the engine itself loads each material by the name in the document.
    pub fn replace_material(&mut self, old: &str, new: &str) -> Result<usize> {
        check_material(new)?;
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
        check_material(new)?;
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

fn shape_for(like: Option<&(Version, Node)>, version: Version) -> Node {
    match like {
        Some((v, n)) if *v == version => n.clone(),
        _ => template(version),
    }
}

// Appends an attachment entry; an empty plain array becomes the typed array the saver writes for objects.
fn append(b: &mut Kv3Block, node: Node) -> Result<()> {
    append_at(b, node, None)
}

fn attachment_keys(doc: &Document) -> Vec<String> {
    let Some(list) = doc.get(&attachments_path()) else { return Vec::new() };
    list.items().map(|x| member(x, "key").and_then(kv::str_of).unwrap_or_default().to_owned()).collect()
}

// Where `key` goes in `keys`: after the nearest attachment that comes before it in `order`.
fn place(order: &[String], keys: &[String], key: &str) -> usize {
    let at = order.iter().position(|k| k.eq_ignore_ascii_case(key)).unwrap_or(order.len());
    let before = order.get(..at).unwrap_or_default();
    before.iter().rev().find_map(|k| keys.iter().position(|x| x.eq_ignore_ascii_case(k))).map_or(0, |i| i + 1)
}

// Adds an attachment at `at` (the end when `None`).
fn append_at(b: &mut Kv3Block, node: Node, at: Option<usize>) -> Result<()> {
    let index = b.index;
    let doc = b.doc_mut();
    let list = attachments_path();
    let typed = |node: Node| Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Object, flag: None, items: vec![node.value] }));
    match doc.get(&list) {
        Some(n) if n.is_empty() && matches!(n.value, Val::Array(_)) => {
            let slot = kv::node_mut(&mut doc.root, &list).ok_or_else(|| Error::Field { index, path: "m_attachments".into(), want: "an array" })?;
            *slot = typed(node);
        }
        Some(n) => match at.filter(|&i| i < n.len()) {
            Some(i) => doc.insert(&list, i, node).map_err(edit(index))?,
            None => doc.push(&list, node).map_err(edit(index))?,
        },
        None => doc.insert_member(&Path::root(), "m_attachments", typed(node)).map_err(edit(index))?,
    }
    Ok(())
}

// The edit applied to a mesh that has the attachment.
fn update(b: &mut Kv3Block, name: &str, e: &AttachmentEdit) -> Result<()> {
    let index = b.index;
    let i = find_attachment(&b.doc, name).ok_or_else(|| Error::NoAttachment(name.to_owned()))?;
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
        set_vec(doc, &base.clone().key("m_vInfluenceRotations").index(k), &r).map_err(edit(index))?;
    }
    if let Some(w) = e.weight {
        doc.set_number(&base.clone().key("m_influenceWeights").index(k), Number::Double(f64::from(w))).map_err(edit(index))?;
    }
    if let Some(r) = e.root_transform {
        doc.set_bool(&base.clone().key("m_bInfluenceRootTransform").index(k), r).map_err(edit(index))?;
    }
    if let Some(r) = e.ignore_rotation {
        doc.set_bool(&base.key("m_bIgnoreRotation"), r).map_err(edit(index))?;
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
