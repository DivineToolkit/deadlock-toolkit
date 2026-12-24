//! The hitbox sets of a mesh: `MDAT.m_hitboxsets`.

use s2_kv3::{Document, NodeRef};

use crate::error::{Error, Result};
use crate::kv::{self, float, floats, int, member, str_of, uint};
use crate::model::Model;
use crate::view::Mesh;

/// `m_nShapeType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum HitboxShape {
    /// 0: the box from `min` to `max`.
    Box,
    /// 1.
    Sphere,
    /// 2: `min` and `max` are the two ends.
    Capsule,
    Other(i64),
}

impl From<i64> for HitboxShape {
    fn from(n: i64) -> Self {
        match n {
            0 => Self::Box,
            1 => Self::Sphere,
            2 => Self::Capsule,
            n => Self::Other(n),
        }
    }
}

/// One hitbox. Bounds are in the space of its bone. The bone, the bounds, the radius and the shape must be stored;
/// any other field that is absent reads as zero, false or empty. A stored value of the wrong type or range is an error.
#[derive(Debug, Clone, PartialEq)]
pub struct Hitbox {
    pub name: String,
    pub surface_property: String,
    /// `m_sBoneName`. A name the skeleton does not have makes the engine use the object's own transform.
    pub bone: String,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Radius of a sphere or capsule.
    pub radius: f32,
    pub shape: HitboxShape,
    pub bone_name_hash: u32,
    pub group_id: i32,
    pub translation_only: bool,
    pub crc: u32,
    pub render_color: [u8; 4],
    /// `m_nHitBoxIndex`.
    pub index: u32,
}

/// One entry of `m_hitboxsets`.
#[derive(Debug, Clone, PartialEq)]
pub struct HitboxSet {
    /// The key the set is stored under.
    pub key: String,
    pub name: String,
    pub name_hash: u32,
    pub source_filename: String,
    pub hitboxes: Vec<Hitbox>,
}

impl Mesh<'_> {
    /// `m_hitboxsets` in file order; an absent field is no sets.
    pub fn hitbox_sets(&self) -> Result<Vec<HitboxSet>> {
        read(self.document(), self.block())
    }
}

impl Model<'_> {
    /// The hitbox sets of the first mesh.
    pub fn hitbox_sets(&self) -> Result<Vec<HitboxSet>> {
        self.meshes().next().map_or(Ok(Vec::new()), |m| m.hitbox_sets())
    }
}

fn read(doc: &Document, index: usize) -> Result<Vec<HitboxSet>> {
    let bad = |path: String, want| Error::Field { index, path, want };
    let Some(sets) = member(kv::root(doc), "m_hitboxsets") else { return Ok(Vec::new()) };
    if !kv::is_array(sets) {
        return Err(bad("m_hitboxsets".to_owned(), "an array"));
    }
    let mut out = Vec::new();
    for (i, entry) in sets.items().enumerate() {
        let at = |what: &str| format!("m_hitboxsets[{i}]{what}");
        let value = member(entry, "value").filter(|v| kv::is_object(*v)).ok_or_else(|| bad(at(".value"), "a hitbox set"))?;
        let boxes = member(value, "m_HitBoxes").filter(|v| kv::is_array(*v)).ok_or_else(|| bad(at(".value.m_HitBoxes"), "an array"))?;
        let hitboxes = boxes.items().enumerate().map(|(j, b)| hitbox(b).map_err(|(field, want)| bad(at(&format!(".value.m_HitBoxes[{j}]{field}")), want)));
        out.push(HitboxSet {
            key: text(entry, "key").ok_or_else(|| bad(at(".key"), "a string"))?,
            name: text(value, "m_name").ok_or_else(|| bad(at(".value.m_name"), "a string"))?,
            name_hash: stored(value, "m_nNameHash", as_word).map_err(|_| bad(at(".value.m_nNameHash"), "a hash"))?,
            source_filename: stored(value, "m_SourceFilename", as_text).map_err(|_| bad(at(".value.m_SourceFilename"), "a string"))?,
            hitboxes: hitboxes.collect::<Result<_>>()?,
        });
    }
    Ok(out)
}

fn text(n: NodeRef<'_>, key: &str) -> Option<String> {
    member(n, key).and_then(as_text)
}

fn as_text(n: NodeRef<'_>) -> Option<String> {
    str_of(n).map(str::to_owned)
}

// A 32-bit hash or number, stored signed or unsigned.
fn as_word(n: NodeRef<'_>) -> Option<u32> {
    uint(n).and_then(|u| u32::try_from(u).ok()).or_else(|| int(n).and_then(|i| i32::try_from(i).ok()).map(i32::cast_unsigned))
}

fn color(n: NodeRef<'_>) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut items = n.items();
    for to in &mut out {
        *to = u8::try_from(uint(items.next()?)?).ok()?;
    }
    items.next().is_none().then_some(out)
}

// The default when the member is absent; the key back when what is stored does not read.
fn stored<T: Default>(n: NodeRef<'_>, key: &'static str, f: impl Fn(NodeRef<'_>) -> Option<T>) -> std::result::Result<T, &'static str> {
    member(n, key).map_or_else(|| Ok(T::default()), |v| f(v).ok_or(key))
}

type Wrong = (String, &'static str);

fn hitbox(b: NodeRef<'_>) -> std::result::Result<Hitbox, Wrong> {
    let wrong = |key: &str, want| (format!(".{key}"), want);
    let need = |key: &str, want| member(b, key).ok_or_else(|| wrong(key, want));
    let vector = |key| need(key, "a vector").and_then(|v| floats::<3>(v).ok_or_else(|| wrong(key, "a vector")));
    let or = |want: &'static str| move |key: &'static str| wrong(key, want);
    Ok(Hitbox {
        name: stored(b, "m_name", as_text).map_err(or("a string"))?,
        surface_property: stored(b, "m_sSurfaceProperty", as_text).map_err(or("a string"))?,
        bone: text(b, "m_sBoneName").ok_or_else(|| wrong("m_sBoneName", "a string"))?,
        min: vector("m_vMinBounds")?,
        max: vector("m_vMaxBounds")?,
        radius: need("m_flShapeRadius", "a number").and_then(|v| float(v).ok_or_else(|| wrong("m_flShapeRadius", "a number")))?,
        shape: need("m_nShapeType", "an integer").and_then(|v| int(v).ok_or_else(|| wrong("m_nShapeType", "an integer")))?.into(),
        bone_name_hash: stored(b, "m_nBoneNameHash", as_word).map_err(or("a hash"))?,
        group_id: stored(b, "m_nGroupId", |v| int(v).and_then(|i| i32::try_from(i).ok())).map_err(or("an integer"))?,
        translation_only: stored(b, "m_bTranslationOnly", |v| v.as_bool()).map_err(or("a bool"))?,
        crc: stored(b, "m_CRC", as_word).map_err(or("a checksum"))?,
        render_color: stored(b, "m_cRenderColor", color).map_err(or("four bytes"))?,
        index: stored(b, "m_nHitBoxIndex", as_word).map_err(or("an integer"))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::doc;
    use s2_kv3::{Value, Version};

    fn obj(m: Vec<(&str, Value)>) -> Value {
        Value::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    fn s(t: &str) -> Value {
        Value::String(t.to_owned())
    }

    fn v3(v: [f64; 3]) -> Value {
        Value::Array(v.map(Value::Double).to_vec())
    }

    fn block(hitbox: Vec<(&str, Value)>) -> Document {
        let set = obj(vec![("m_name", s("default")), ("m_nNameHash", Value::UInt(7)), ("m_HitBoxes", Value::Array(vec![obj(hitbox)]))]);
        let v = obj(vec![("m_hitboxsets", Value::Array(vec![obj(vec![("key", s("default")), ("value", set)])]))]);
        doc(Version::V4, &v)
    }

    #[test]
    fn reads_a_set_and_its_box() {
        let d = block(vec![
            ("m_sBoneName", s("head")),
            ("m_vMinBounds", v3([1.0, 2.0, 3.0])),
            ("m_vMaxBounds", v3([4.0, 5.0, 6.0])),
            ("m_flShapeRadius", Value::Double(1.5)),
            ("m_nShapeType", Value::UInt(2)),
            ("m_nBoneNameHash", Value::Int(-1)),
            ("m_nGroupId", Value::Int(3)),
        ]);
        let sets = read(&d, 4).unwrap();
        assert_eq!((sets[0].key.as_str(), sets[0].name.as_str(), sets[0].name_hash), ("default", "default", 7));
        let b = &sets[0].hitboxes[0];
        assert_eq!((b.bone.as_str(), b.min, b.max, b.radius), ("head", [1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 1.5));
        assert_eq!((b.shape, b.group_id, b.bone_name_hash, b.index, b.name.as_str()), (HitboxShape::Capsule, 3, u32::MAX, 0, ""));
    }

    #[test]
    fn a_box_without_a_bone_is_an_error() {
        let e = read(&block(vec![("m_flShapeRadius", Value::Double(1.0))]), 4).unwrap_err();
        assert!(matches!(&e, Error::Field { index: 4, path, .. } if path == "m_hitboxsets[0].value.m_HitBoxes[0].m_sBoneName"), "{e}");
    }

    fn whole() -> Vec<(&'static str, Value)> {
        vec![
            ("m_sBoneName", s("head")),
            ("m_vMinBounds", v3([1.0, 2.0, 3.0])),
            ("m_vMaxBounds", v3([4.0, 5.0, 6.0])),
            ("m_flShapeRadius", Value::Double(1.5)),
            ("m_nShapeType", Value::UInt(1)),
        ]
    }

    #[test]
    fn an_error_names_the_field() {
        for (name, wrong) in [
            ("m_name", Value::Int(1)),
            ("m_sSurfaceProperty", Value::Int(1)),
            ("m_sBoneName", Value::Int(1)),
            ("m_vMinBounds", s("x")),
            ("m_vMaxBounds", s("x")),
            ("m_flShapeRadius", s("x")),
            ("m_nShapeType", s("x")),
            ("m_nBoneNameHash", s("x")),
            ("m_nGroupId", Value::Int(1 << 40)),
            ("m_bTranslationOnly", Value::Int(1)),
            ("m_CRC", Value::Int(1 << 40)),
            ("m_cRenderColor", Value::Array(vec![Value::UInt(256)])),
            ("m_nHitBoxIndex", s("x")),
        ] {
            let mut fields = whole();
            fields.retain(|f| f.0 != name);
            fields.push((name, wrong));
            let e = read(&block(fields), 4).unwrap_err();
            let want = format!("m_hitboxsets[0].value.m_HitBoxes[0].{name}");
            assert!(matches!(&e, Error::Field { index: 4, path, .. } if *path == want), "{name}: {e}");
        }
    }

    #[test]
    fn every_field_of_a_hitbox_and_its_set_is_read() {
        let fields = vec![
            ("m_name", s("jaw")),
            ("m_sSurfaceProperty", s("flesh")),
            ("m_sBoneName", s("head")),
            ("m_vMinBounds", v3([1.0, 2.0, 3.0])),
            ("m_vMaxBounds", v3([4.0, 5.0, 6.0])),
            ("m_flShapeRadius", Value::Double(1.5)),
            ("m_nShapeType", Value::UInt(1)),
            ("m_nBoneNameHash", Value::UInt(11)),
            ("m_nGroupId", Value::Int(-3)),
            ("m_bTranslationOnly", Value::Bool(true)),
            ("m_CRC", Value::UInt(12)),
            ("m_cRenderColor", Value::Array([9, 8, 7, 6].map(Value::UInt).to_vec())),
            ("m_nHitBoxIndex", Value::UInt(13)),
        ];
        let set = obj(vec![
            ("m_name", s("gun_fx")),
            ("m_nNameHash", Value::UInt(14)),
            ("m_SourceFilename", s("a.vmdl")),
            ("m_HitBoxes", Value::Array(vec![obj(fields)])),
        ]);
        let v = obj(vec![("m_hitboxsets", Value::Array(vec![obj(vec![("key", s("k")), ("value", set)])]))]);
        let want = Hitbox {
            name: "jaw".into(),
            surface_property: "flesh".into(),
            bone: "head".into(),
            min: [1.0, 2.0, 3.0],
            max: [4.0, 5.0, 6.0],
            radius: 1.5,
            shape: HitboxShape::Sphere,
            bone_name_hash: 11,
            group_id: -3,
            translation_only: true,
            crc: 12,
            render_color: [9, 8, 7, 6],
            index: 13,
        };
        let set = HitboxSet { key: "k".into(), name: "gun_fx".into(), name_hash: 14, source_filename: "a.vmdl".into(), hitboxes: vec![want] };
        assert_eq!(read(&doc(Version::V4, &v), 0).unwrap(), [set]);
    }

    #[test]
    fn each_shape_number_has_its_shape() {
        let shapes = [0, 1, 2, 3].map(HitboxShape::from);
        assert_eq!(shapes, [HitboxShape::Box, HitboxShape::Sphere, HitboxShape::Capsule, HitboxShape::Other(3)]);
    }

    #[test]
    fn no_field_is_no_sets() {
        assert_eq!(read(&doc(Version::V4, &obj(vec![])), 0).unwrap(), []);
    }
}
