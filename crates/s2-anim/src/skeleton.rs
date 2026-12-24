//! Compiled skeletons (`vnmskel_c`, `CNmSkeleton`).

use s2_kv3::{Document, Node};

use crate::doc::{root, At, Budget, Data, Limits, NodeLen};
use crate::transform::Transform;
use crate::{Error, Result};

/// Most bones a skeleton may have: the engine's pose sampler counts bones in a signed 16-bit index.
pub const MAX_BONES: usize = i16::MAX as usize;

/// One bone: its name, parent and reference pose.
#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    /// `m_boneIDs`.
    pub name: String,
    /// `m_parentIndices`: `None` for the root; always a bone before this one.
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

/// A compiled skeleton: bones in track order, reference poses and masks. Writing rebuilds `DATA` from these values.
#[derive(Debug, Clone)]
pub struct Skeleton {
    pub(crate) data: Data,
    id: String,
    bones: Vec<Bone>,
    low_lod_bones: i64,
    prop: bool,
    masks: Vec<BoneMask>,
    // m_secondarySkeletons and m_floatChannelSets as stored.
    pub(crate) unread: [Node; 2],
    gameplay_bones: Vec<i64>,
    hash: i64,
}

pub(crate) const UNREAD: [&str; 2] = ["m_secondarySkeletons", "m_floatChannelSets"];

impl Skeleton {
    /// Reads a `vnmskel_c` with the default limits.
    pub fn parse(bytes: &[u8]) -> Result<Skeleton> {
        Self::parse_with(bytes, Limits::default())
    }

    /// Reads a `vnmskel_c`. Every parent comes before its bone, as in all 107 game skeletons, so chaining poses
    /// in bone order never meets a bone whose parent is not done; the low-detail count and gameplay bones lie
    /// within the bones.
    pub fn parse_with(bytes: &[u8], limits: Limits) -> Result<Skeleton> {
        let (data, doc, mut budget) = Data::parse(bytes, limits)?;
        let root = At::root(root(&doc));
        let id = budget.text(&root.get("m_ID")?)?;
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
        let mut bones = budget.room(n)?;
        for (i, (((name, parent), l), m)) in names.items()?.zip(parents.items()?).zip(local.items()?).zip(model.items()?).enumerate() {
            let p = parent.int()?;
            let parent = match p {
                -1 => None,
                p if (0..i as i64).contains(&p) => Some(p as usize),
                p => return Err(Error::Parent { bone: i, parent: p }),
            };
            bones.push(Bone { name: budget.text(&name)?, parent, parent_space: l.transform()?, model_space: m.transform()? });
        }
        let masks_at = root.get("m_maskDefinitions")?;
        let masks = budget.list(&masks_at, |budget, m| {
            let primary = weight_list(budget, &m.get("m_primaryWeightList")?)?;
            let secondary = budget.list(&m.get("m_secondaryWeightLists")?, weight_list)?;
            Ok(BoneMask { id: budget.text(&m.get("m_ID")?)?, primary, secondary })
        })?;
        let gameplay = root.get("m_gameplayRelevantBoneIndices")?;
        let gameplay_bones = budget.list(&gameplay, |_, b| b.int())?;
        if gameplay_bones.iter().any(|&b| !(0..n as i64).contains(&b)) {
            return gameplay.bad("bone indices within the skeleton");
        }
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
            unread: [budget.array(&root.get(UNREAD[0])?)?, budget.array(&root.get(UNREAD[1])?)?],
            gameplay_bones,
            hash: root.get("m_nSpecialDependencyHash")?.int()?,
            data,
        })
    }

    /// The resource version in the file header (0 in the game's files).
    pub fn version(&self) -> u16 {
        self.data.version()
    }

    /// Blocks that a lenient read found with empty typed arrays and mended; [`Skeleton::to_bytes`] writes them mended.
    pub fn mended(&self) -> &[usize] {
        &self.data.mended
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
        self.unread[0].value_len()
    }

    /// How many entries `m_floatChannelSets` has (empty in every game file; their layout is not read).
    pub fn float_channel_set_count(&self) -> usize {
        self.unread[1].value_len()
    }

    /// `m_gameplayRelevantBoneIndices`.
    pub fn gameplay_bones(&self) -> &[i64] {
        &self.gameplay_bones
    }

    /// `m_nSpecialDependencyHash`; a clip compiled against this skeleton records the same number in its `RED2`.
    pub fn dependency_hash(&self) -> i64 {
        self.hash
    }

    /// The `DATA` document as the crate writes it from the typed values.
    pub fn document(&self) -> Result<Document> {
        crate::write::skeleton_document(self)
    }

    /// The file: `DATA` rebuilt from the typed values, the other blocks as read.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.data.write(&self.document()?)
    }

    /// Bone indices in track order of the bones named in `names`, compared without case as the engine names bones;
    /// `None` for a name this skeleton lacks.
    pub fn track_order<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Vec<Option<usize>> {
        names.into_iter().map(|n| self.bones.iter().position(|b| b.name.eq_ignore_ascii_case(n))).collect()
    }
}

fn weight_list(budget: &mut Budget, at: &At<'_>) -> Result<WeightList> {
    let names = at.get("m_boneIDs")?;
    let weights = at.get("m_weights")?;
    let n = names.items()?.count();
    if weights.items()?.count() != n {
        return Err(Error::Count { what: "m_weights", len: weights.len(), other: "m_boneIDs", expected: n });
    }
    let mut bones = budget.room(n)?;
    for (b, w) in names.items()?.zip(weights.items()?) {
        bones.push((budget.text(&b)?, w.f32()?));
    }
    Ok(WeightList { skeleton: budget.text(&at.get("m_skeletonName")?)?, bones })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{arr, file, floats, s, skeleton_value, with, IDENTITY};
    use s2_kv3::Value;

    #[test]
    fn an_empty_typed_list_is_read_only_leniently_and_written_mended() {
        let clean = file(&skeleton_value());
        let f = crate::testutil::both_blocks_empty_typed(&clean, "m_secondarySkeletons");
        assert!(matches!(Skeleton::parse(&f), Err(crate::Error::Kv3(s2_kv3::Error::EmptyTypedArray))));
        let read = Skeleton::parse_with(&f, crate::Limits::default().with_lenient(true)).unwrap();
        assert_eq!(read.mended(), [0, 1]);
        crate::testutil::assert_same_values(&read.to_bytes().unwrap(), &clean);
    }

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
    fn the_typed_values_write_the_file_again() {
        let f = file(&skeleton_value());
        let sk = Skeleton::parse(&f).unwrap();
        assert_eq!(sk.document().unwrap().encode().unwrap(), s2_resource::Resource::parse(&f).unwrap().find(s2_resource::FourCC::DATA).unwrap().1);
        assert_eq!(sk.track_order(["SPINE", "nope"]), vec![Some(1), None]);
    }

    #[test]
    fn parents_come_first_and_counts_stay_inside() {
        // A cycle or a parent after its bone could make a caller chaining poses loop or index past the end.
        for parents in [vec![1, 0], vec![-1, 1], vec![1, -1]] {
            let v = with(&skeleton_value(), "m_parentIndices", arr(parents.into_iter().map(Value::Int).collect()));
            assert!(matches!(Skeleton::parse(&file(&v)), Err(Error::Parent { .. })));
        }
        let v = with(&skeleton_value(), "m_numBonesToSampleAtLowLOD", Value::Int(3));
        assert!(matches!(Skeleton::parse(&file(&v)), Err(Error::Field { .. })));
        let v = with(&skeleton_value(), "m_gameplayRelevantBoneIndices", arr(vec![Value::Int(2)]));
        assert!(matches!(Skeleton::parse(&file(&v)), Err(Error::Field { .. })));
        let v = with(&skeleton_value(), "m_gameplayRelevantBoneIndices", arr(vec![Value::Int(1)]));
        assert_eq!(Skeleton::parse(&file(&v)).unwrap().gameplay_bones(), &[1]);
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
    fn a_missing_field_is_named() {
        let v = match skeleton_value() {
            Value::Object(m) => Value::Object(m.into_iter().filter(|(k, _)| k != "m_bIsPropSkeleton").collect()),
            _ => unreachable!(),
        };
        assert_eq!(Skeleton::parse(&file(&v)).unwrap_err().to_string(), "m_bIsPropSkeleton is missing");
    }

    #[test]
    fn a_small_file_gets_a_small_heap() {
        // 600,000 constants compress to a few KB and decode to tens of MB.
        let f = file(&with(&skeleton_value(), "m_secondarySkeletons", arr(vec![Value::Bool(true); 600_000])));
        assert!(f.len() < 8192, "{}", f.len());
        for limits in [Limits::default(), Limits::new(u64::MAX)] {
            assert!(matches!(Skeleton::parse_with(&f, limits), Err(Error::Kv3(s2_kv3::Error::TooLarge { .. }))));
        }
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
