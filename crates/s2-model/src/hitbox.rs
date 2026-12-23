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

/// One hitbox. Bounds are in the space of its bone.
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
        let hitboxes = boxes.items().enumerate().map(|(j, b)| hitbox(b).ok_or_else(|| bad(at(&format!(".value.m_HitBoxes[{j}]")), "a hitbox")));
        out.push(HitboxSet {
            key: text(entry, "key").ok_or_else(|| bad(at(".key"), "a string"))?,
            name: text(value, "m_name").ok_or_else(|| bad(at(".value.m_name"), "a string"))?,
            name_hash: word(value, "m_nNameHash").unwrap_or(0),
            source_filename: text(value, "m_SourceFilename").unwrap_or_default(),
            hitboxes: hitboxes.collect::<Result<_>>()?,
        });
    }
    Ok(out)
}

fn text(n: NodeRef<'_>, key: &str) -> Option<String> {
    member(n, key).and_then(str_of).map(str::to_owned)
}

// A 32-bit hash, stored signed or unsigned.
fn word(n: NodeRef<'_>, key: &str) -> Option<u32> {
    let v = member(n, key)?;
    uint(v).and_then(|u| u32::try_from(u).ok()).or_else(|| int(v).and_then(|i| i32::try_from(i).ok()).map(i32::cast_unsigned))
}

// Fields that do not change where the box is may be absent; they then read as zero or empty.
fn hitbox(b: NodeRef<'_>) -> Option<Hitbox> {
    let mut render_color = [0u8; 4];
    if let Some(c) = member(b, "m_cRenderColor") {
        for (to, from) in render_color.iter_mut().zip(c.items()) {
            *to = u8::try_from(uint(from)?).ok()?;
        }
    }
    Some(Hitbox {
        name: text(b, "m_name").unwrap_or_default(),
        surface_property: text(b, "m_sSurfaceProperty").unwrap_or_default(),
        bone: text(b, "m_sBoneName")?,
        min: member(b, "m_vMinBounds").and_then(floats::<3>)?,
        max: member(b, "m_vMaxBounds").and_then(floats::<3>)?,
        radius: member(b, "m_flShapeRadius").and_then(float)?,
        shape: member(b, "m_nShapeType").and_then(int)?.into(),
        bone_name_hash: word(b, "m_nBoneNameHash").unwrap_or(0),
        group_id: member(b, "m_nGroupId").and_then(int).and_then(|i| i32::try_from(i).ok()).unwrap_or(0),
        translation_only: member(b, "m_bTranslationOnly").and_then(|v| v.as_bool()).unwrap_or(false),
        crc: word(b, "m_CRC").unwrap_or(0),
        render_color,
        index: word(b, "m_nHitBoxIndex").unwrap_or(0),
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
        assert!(matches!(&e, Error::Field { index: 4, path, .. } if path == "m_hitboxsets[0].value.m_HitBoxes[0]"), "{e}");
    }

    #[test]
    fn no_field_is_no_sets() {
        assert_eq!(read(&doc(Version::V4, &obj(vec![])), 0).unwrap(), []);
    }
}
