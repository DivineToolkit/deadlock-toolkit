//! Compiled skeletons (`vnmskel_c`, `CNmSkeleton`).

use s2_kv3::Document;

use crate::doc::{At, Data, Limits};
use crate::transform::Transform;
use crate::{Error, Result};

/// Most bones a skeleton may have: the engine's pose sampler counts bones in a signed 16-bit index.
pub const MAX_BONES: usize = i16::MAX as usize;

/// One bone: its name, parent and reference pose.
#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    /// `m_boneIDs`.
    pub name: String,
    /// `None` for a root.
    pub parent: Option<usize>,
    /// `m_parentSpaceReferencePose`.
    pub parent_space: Transform,
    /// `m_modelSpaceReferencePose`.
    pub model_space: Transform,
}

/// Bone names with weights, for one skeleton.
#[derive(Debug, Clone, PartialEq)]
pub struct WeightList {
    /// `m_skeletonName`.
    pub skeleton: String,
    /// `m_boneIDs` with their `m_weights`.
    pub bones: Vec<(String, f32)>,
}

/// A named bone mask (`m_maskDefinitions`).
#[derive(Debug, Clone, PartialEq)]
pub struct BoneMask {
    /// `m_ID`.
    pub id: String,
    /// `m_primaryWeightList`.
    pub primary: WeightList,
    /// `m_secondaryWeightLists`.
    pub secondary: Vec<WeightList>,
}

/// A compiled skeleton: bones in track order, reference poses and masks, written back byte for byte.
#[derive(Debug, Clone)]
pub struct Skeleton {
    data: Data,
    id: String,
    bones: Vec<Bone>,
    low_lod_bones: i64,
    prop: bool,
    masks: Vec<BoneMask>,
    secondary_skeletons: usize,
    float_channel_sets: usize,
    gameplay_bones: Vec<i64>,
    hash: i64,
}

impl Skeleton {
    /// Reads a `vnmskel_c` with the default limits.
    pub fn parse(bytes: &[u8]) -> Result<Skeleton> {
        Self::parse_with(bytes, Limits::default())
    }

    /// Reads a `vnmskel_c`; every parent comes before its bone.
    pub fn parse_with(bytes: &[u8], limits: Limits) -> Result<Skeleton> {
        let data = Data::parse(bytes, limits)?;
        let root = At::root(data.root());
        let id = root.get("m_ID")?.str()?.to_string();
        let names = root.get("m_boneIDs")?;
        let parents = root.get("m_parentIndices")?;
        let local = root.get("m_parentSpaceReferencePose")?;
        let model = root.get("m_modelSpaceReferencePose")?;
        let n = names.items()?.count();
        if n > MAX_BONES {
            return Err(Error::TooLarge { what: "bones", len: n as u64, max: MAX_BONES as u64 });
        }
        for (what, at) in [("m_parentIndices", &parents), ("m_parentSpaceReferencePose", &local), ("m_modelSpaceReferencePose", &model)] {
            if at.items()?.count() != n {
                return Err(Error::Count { what, len: at.len(), other: "m_boneIDs", expected: n });
            }
        }
        let mut bones = Vec::with_capacity(n);
        for (i, (((name, parent), l), m)) in names.items()?.zip(parents.items()?).zip(local.items()?).zip(model.items()?).enumerate() {
            let p = parent.int()?;
            let parent = match p {
                -1 => None,
                // A parent before its bone, as in all 107 game skeletons: chaining in bone order cannot loop.
                p if (0..i as i64).contains(&p) => Some(p as usize),
                p => return Err(Error::Parent { bone: i, parent: p }),
            };
            bones.push(Bone { name: name.str()?.to_string(), parent, parent_space: l.transform()?, model_space: m.transform()? });
        }
        let masks_at = root.get("m_maskDefinitions")?;
        let mut masks = Vec::with_capacity(masks_at.len());
        for m in masks_at.items()? {
            let primary = weight_list(&m.get("m_primaryWeightList")?)?;
            let sec = m.get("m_secondaryWeightLists")?;
            let secondary = sec.items()?.map(|w| weight_list(&w)).collect::<Result<Vec<_>>>()?;
            masks.push(BoneMask { id: m.get("m_ID")?.str()?.to_string(), primary, secondary });
        }
        let secondary_skeletons = root.get("m_secondarySkeletons")?.items()?.count();
        let float_channel_sets = root.get("m_floatChannelSets")?.items()?.count();
        let gameplay = root.get("m_gameplayRelevantBoneIndices")?;
        let gameplay_bones = gameplay.items()?.map(|b| b.int()).collect::<Result<Vec<_>>>()?;
        if gameplay_bones.iter().any(|&b| !(0..n as i64).contains(&b)) {
            return gameplay.bad("bone indices within the skeleton");
        }
        // The sampler loops this many bones at low detail.
        let low = root.get("m_numBonesToSampleAtLowLOD")?;
        let low_lod_bones = low.int()?;
        if !(0..=n as i64).contains(&low_lod_bones) {
            return low.bad("a bone count from 0 to the number of bones");
        }
        Ok(Skeleton {
            id,
            bones,
            low_lod_bones,
            prop: root.get("m_bIsPropSkeleton")?.bool()?,
            masks,
            secondary_skeletons,
            float_channel_sets,
            gameplay_bones,
            hash: root.get("m_nSpecialDependencyHash")?.int()?,
            data,
        })
    }

    /// The resource version in the file header (0 in the game's files).
    pub fn version(&self) -> u16 {
        self.data.version()
    }

    /// `m_ID`: the skeleton's own resource name, without `_c`.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Bones in track order: track `i` of a clip on this skeleton drives bone `i`.
    pub fn bones(&self) -> &[Bone] {
        &self.bones
    }

    /// The first bone with exactly this name.
    pub fn bone_index(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }

    /// `m_numBonesToSampleAtLowLOD`: how many leading bones the low-detail pose samples.
    pub fn low_lod_bones(&self) -> i64 {
        self.low_lod_bones
    }

    /// `m_bIsPropSkeleton`.
    pub fn is_prop(&self) -> bool {
        self.prop
    }

    /// `m_maskDefinitions`.
    pub fn masks(&self) -> &[BoneMask] {
        &self.masks
    }

    /// How many entries `m_secondarySkeletons` has (empty in every game file; their layout is not read).
    pub fn secondary_skeleton_count(&self) -> usize {
        self.secondary_skeletons
    }

    /// How many entries `m_floatChannelSets` has (empty in every game file; their layout is not read).
    pub fn float_channel_set_count(&self) -> usize {
        self.float_channel_sets
    }

    /// `m_gameplayRelevantBoneIndices`.
    pub fn gameplay_bones(&self) -> &[i64] {
        &self.gameplay_bones
    }

    /// `m_nSpecialDependencyHash`; a clip compiled against this skeleton records the same number in its `RED2`.
    pub fn dependency_hash(&self) -> i64 {
        self.hash
    }

    /// The `DATA` document.
    pub fn document(&self) -> &Document {
        &self.data.doc
    }

    /// The file: the original bytes while the document is unchanged.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.data.to_bytes()
    }
}

fn weight_list(at: &At<'_>) -> Result<WeightList> {
    let names = at.get("m_boneIDs")?;
    let weights = at.get("m_weights")?;
    let n = names.items()?.count();
    if weights.items()?.count() != n {
        return Err(Error::Count { what: "m_weights", len: weights.len(), other: "m_boneIDs", expected: n });
    }
    let bones = names.items()?.zip(weights.items()?).map(|(b, w)| Ok((b.str()?.to_string(), w.f32()?))).collect::<Result<Vec<_>>>()?;
    Ok(WeightList { skeleton: at.get("m_skeletonName")?.str()?.to_string(), bones })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{arr, file, floats, s, skeleton_value, with, IDENTITY};
    use s2_kv3::{Number, Path, Value};

    #[test]
    fn reads_bones_poses_and_masks_and_writes_the_same_bytes() {
        let f = file(&skeleton_value());
        let sk = Skeleton::parse(&f).unwrap();
        assert_eq!(sk.to_bytes().unwrap(), f);
        assert_eq!((sk.id(), sk.version(), sk.bones().len()), ("models/t/t.vnmskel", 0, 2));
        let b = &sk.bones()[1];
        assert_eq!((b.name.as_str(), b.parent), ("spine", Some(0)));
        assert_eq!(b.parent_space.translation, [0.0, 0.0, 10.0]);
        assert_eq!(b.parent_space.scale, 1.0);
        assert_eq!(b.parent_space.rotation[3], std::f64::consts::FRAC_1_SQRT_2 as f32);
        assert_eq!(sk.bones()[0].parent, None);
        assert_eq!(sk.bone_index("spine"), Some(1));
        assert_eq!(sk.bone_index("Spine"), None);
        assert_eq!((sk.low_lod_bones(), sk.is_prop(), sk.dependency_hash()), (2, false, 938543223));
        let m = &sk.masks()[0];
        assert_eq!((m.id.as_str(), m.primary.skeleton.as_str(), m.primary.bones.clone()), ("upper", "models/t/t.vnmskel", vec![("spine".to_string(), 0.5)]));
        assert_eq!((sk.secondary_skeleton_count(), sk.float_channel_set_count(), sk.gameplay_bones().len()), (0, 0, 0));
    }

    #[test]
    fn an_edited_document_is_written() {
        let f = file(&skeleton_value());
        let mut sk = Skeleton::parse(&f).unwrap();
        sk.data.doc.set_number(&Path::root().key("m_numBonesToSampleAtLowLOD"), Number::Int(1)).unwrap();
        let out = sk.to_bytes().unwrap();
        assert_ne!(out, f);
        assert_eq!(Skeleton::parse(&out).unwrap().low_lod_bones(), 1);
    }

    #[test]
    fn counts_and_parents_must_agree() {
        let v = with(&skeleton_value(), "m_parentIndices", arr(vec![Value::Int(-1)]));
        assert!(matches!(Skeleton::parse(&file(&v)), Err(Error::Count { what: "m_parentIndices", len: 1, expected: 2, .. })));
        let v = with(&skeleton_value(), "m_parentIndices", arr(vec![Value::Int(-1), Value::Int(2)]));
        assert!(matches!(Skeleton::parse(&file(&v)), Err(Error::Parent { bone: 1, parent: 2 })));
        let v = with(&skeleton_value(), "m_parentSpaceReferencePose", arr(vec![floats(&IDENTITY), floats(&[0.0; 7])]));
        let e = Skeleton::parse(&file(&v)).unwrap_err().to_string();
        assert_eq!(e, "m_parentSpaceReferencePose[1] is missing or not an array of 8 numbers");
        let v = with(&skeleton_value(), "m_boneIDs", arr(vec![s("a"), Value::Int(3)]));
        assert_eq!(Skeleton::parse(&file(&v)).unwrap_err().to_string(), "m_boneIDs[1] is missing or not a string");
    }

    #[test]
    fn a_parent_must_come_before_its_bone() {
        for parents in [vec![1, 0], vec![-1, 1], vec![1, -1]] {
            let v = with(&skeleton_value(), "m_parentIndices", arr(parents.into_iter().map(Value::Int).collect()));
            assert!(matches!(Skeleton::parse(&file(&v)), Err(Error::Parent { .. })));
        }
    }

    #[test]
    fn counts_of_bones_stay_inside_the_skeleton() {
        let v = with(&skeleton_value(), "m_numBonesToSampleAtLowLOD", Value::Int(3));
        assert!(matches!(Skeleton::parse(&file(&v)), Err(Error::Field { .. })));
        let v = with(&skeleton_value(), "m_gameplayRelevantBoneIndices", arr(vec![Value::Int(2)]));
        assert!(matches!(Skeleton::parse(&file(&v)), Err(Error::Field { .. })));
        let v = with(&skeleton_value(), "m_gameplayRelevantBoneIndices", arr(vec![Value::Int(1)]));
        assert_eq!(Skeleton::parse(&file(&v)).unwrap().gameplay_bones(), &[1]);
    }

    #[test]
    fn a_missing_field_is_named() {
        let v = match skeleton_value() {
            Value::Object(m) => Value::Object(m.into_iter().filter(|(k, _)| k != "m_bIsPropSkeleton").collect()),
            _ => unreachable!(),
        };
        assert_eq!(Skeleton::parse(&file(&v)).unwrap_err().to_string(), "m_bIsPropSkeleton is missing");
    }

    #[test]
    fn hostile_bytes_do_not_panic() {
        let f = file(&skeleton_value());
        for cut in 0..f.len() {
            let _ = Skeleton::parse(&f[..cut]);
        }
        let mut g = f.clone();
        for i in 0..g.len() {
            g[i] ^= 0x5a;
            let _ = Skeleton::parse(&g);
            g[i] ^= 0x5a;
        }
        assert!(Skeleton::parse_with(&f, Limits::new(64)).is_err());
    }
}
