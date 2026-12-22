//! Read-only typed views over the `DATA` and `MDAT` documents.

use s2_kv3::{Document, NodeRef, Path};

use crate::ctrl::MeshEntry;
use crate::error::{Error, Result};
use crate::kv::{self, float, floats, int, member, uint};
use crate::model::Model;

/// `m_modelInfo`.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    pub flags: u64,
    pub hull_min: [f32; 3],
    pub hull_max: [f32; 3],
    pub view_min: [f32; 3],
    pub view_max: [f32; 3],
    pub mass: f32,
    pub eye_position: [f32; 3],
    pub surface_property: String,
    /// A KV3 text document (format `vmdlkeys4`), empty when the model has none.
    pub key_value_text: String,
}

/// `m_nFlags` bit set in every game model: the meshes, physics and animation are embedded.
pub const FLAG_MODEL_DOC: u64 = 0x80_0000;

/// One bone of `DATA.m_modelSkeleton`.
#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    /// Index of the parent bone, -1 for a root.
    pub parent: i32,
    pub position: [f32; 3],
    /// Quaternion x, y, z, w.
    pub rotation: [f32; 4],
    pub scale: f32,
    pub sphere: f32,
    pub flags: u64,
}

/// Bone flag bits (`ModelSkeletonData_t::BoneFlags_t`).
pub mod bone_flags {
    pub const CLOTH: u64 = 0x8;
    pub const PHYSICS: u64 = 0x10;
    pub const ATTACHMENT: u64 = 0x20;
    pub const ANIMATION: u64 = 0x40;
    pub const MESH: u64 = 0x80;
    pub const HITBOX: u64 = 0x100;
    pub const PROCEDURAL: u64 = 0x40_0000;
}

/// A skin: `m_materialGroups[]`. Group 0 lists the materials the draw calls use; a skin swaps by position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialGroup {
    pub name: String,
    pub materials: Vec<String>,
}

/// Body groups: one mask bit per entry of `names`, one mask per mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyGroups {
    pub names: Vec<String>,
    pub mesh_masks: Vec<u64>,
    pub default_mask: Option<u64>,
}

/// LOD masks per mesh and the switch distances.
#[derive(Debug, Clone, PartialEq)]
pub struct Lods {
    pub mesh_masks: Vec<u64>,
    pub switch_distances: Vec<f32>,
}

/// `m_animGraph2Refs[]`: "" names the main graph, `ui` or `UI` the menu graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimGraphRef {
    pub identifier: String,
    pub graph: String,
}

/// One draw call of a scene object.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawCall {
    pub material: String,
    pub primitive: String,
    pub base_vertex: i64,
    pub vertex_count: i64,
    pub start_index: i64,
    pub index_count: i64,
    /// `m_hBuffer` of each vertex buffer binding: an index into the mesh's vertex buffer list.
    pub vertex_buffers: Vec<u64>,
    /// `m_hBuffer` of the index buffer binding.
    pub index_buffer: u64,
}

/// `m_sceneObjects[]`: bounds and draw calls.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneObject {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub draw_calls: Vec<DrawCall>,
}

/// One bone of an `MDAT` skeleton.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshBone {
    pub name: String,
    pub parent: String,
    /// Row-major 3x4.
    pub inv_bind_pose: [f32; 12],
    pub center: [f32; 3],
    pub size: [f32; 3],
    pub sphere: f32,
}

/// `MDAT.m_skeleton`.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshSkeleton {
    pub bones: Vec<MeshBone>,
    pub bone_weight_count: i64,
}

/// One influence of an attachment: offset and rotation relative to a bone.
#[derive(Debug, Clone, PartialEq)]
pub struct Influence {
    pub bone: String,
    pub offset: [f32; 3],
    /// Quaternion x, y, z, w.
    pub rotation: [f32; 4],
    pub weight: f32,
    pub root_transform: bool,
}

/// `m_attachments[]`: looked up by `key`, without regard to case.
#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub key: String,
    pub name: String,
    /// The first `m_nInfluences` slots.
    pub influences: Vec<Influence>,
    /// Stored slots (3 in every game file).
    pub slots: usize,
    pub ignore_rotation: bool,
}

/// Whether `client.dll` reads this attachment by a name it holds itself: the third-person pivots
/// (`standing_pivot`, `crouching_pivot`), the pose sets `near_NN`, `far_NN`, `gunaim_NN` and `portrait_camera`.
/// Names a model's own data adds are in [`Model::camera_attachments`].
pub fn is_camera_attachment(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let set = |prefix: &str| n.strip_prefix(prefix).is_some_and(|d| d.len() == 2 && d.bytes().all(|b| b.is_ascii_digit()));
    matches!(n.as_str(), "standing_pivot" | "crouching_pivot" | "portrait_camera") || ["near_", "far_", "gunaim_"].iter().any(|p| set(p))
}

/// What [`Model::camera_attachments`] finds.
#[derive(Debug)]
#[non_exhaustive]
pub struct CameraAttachments {
    pub attachments: Vec<CameraAttachment>,
    /// Why the key-value text was skipped; its scene and tool camera names are then missing.
    pub text_problem: Option<Error>,
}

/// Who reads a camera attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CameraUse {
    /// `client.dll` third-person pivot (`standing_pivot`, `crouching_pivot`).
    Pivot,
    /// `client.dll` pose set `near`, `far` or `gunaim`, read from `_00` up to the first missing one.
    PoseSet { set: &'static str, index: u32 },
    /// `portrait_camera`, read by `client.dll` for item and hero portraits.
    Portrait,
    /// `CitadelModelSceneData_t.m_scenes.<scene>.m_settings.<entity>.m_strAttachmentName` (schema
    /// `CitadelSceneSettings_t` in `client.dll`, "Camera Attachment").
    Scene { scene: String },
    /// `AttachmentCameraData[].attachment_name`: read by the tools only (asset preview, resource compiler).
    Tool,
}

/// An attachment some camera definition names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraAttachment {
    /// As the first definition names it.
    pub name: String,
    pub uses: Vec<CameraUse>,
    /// Whether the model has it (looked up without regard to case, as the engine does).
    pub present: bool,
}

/// A field reader that names the block and path in its errors.
pub(crate) struct At<'d> {
    pub(crate) index: usize,
    pub(crate) doc: &'d Document,
}

impl<'d> At<'d> {
    pub(crate) fn get(&self, path: &str) -> Option<NodeRef<'d>> {
        let p: Path = path.parse().ok()?;
        self.doc.get(&p)
    }

    fn bad(&self, path: &str, want: &'static str) -> Error {
        Error::Field { index: self.index, path: path.to_owned(), want }
    }

    fn need(&self, path: &str, want: &'static str) -> Result<NodeRef<'d>> {
        self.get(path).ok_or_else(|| self.bad(path, want))
    }

    fn text(&self, path: &str) -> Result<String> {
        kv::str_of(self.need(path, "a string")?).map(str::to_owned).ok_or_else(|| self.bad(path, "a string"))
    }

    fn vec<const N: usize>(&self, path: &str) -> Result<[f32; N]> {
        floats(self.need(path, "a vector")?).ok_or_else(|| self.bad(path, "a vector"))
    }

    /// The items of an array at `path`, each read by `f`; an absent field is empty.
    fn list<T>(&self, path: &str, want: &'static str, f: impl Fn(NodeRef<'d>) -> Option<T>) -> Result<Vec<T>> {
        let Some(n) = self.get(path) else { return Ok(Vec::new()) };
        if !kv::is_array(n) {
            return Err(self.bad(path, want));
        }
        n.items().enumerate().map(|(i, x)| f(x).ok_or_else(|| self.bad(&format!("{path}[{i}]"), want))).collect()
    }
}

fn text(n: NodeRef<'_>) -> Option<String> {
    kv::str_of(n).map(str::to_owned)
}

impl Model<'_> {
    pub(crate) fn data_at(&self) -> At<'_> {
        At { index: self.data.index, doc: &self.data.doc }
    }

    /// `m_name`, the model's own path.
    pub fn name(&self) -> Option<&str> {
        self.data_at().get("m_name").and_then(kv::str_of)
    }

    pub fn info(&self) -> Result<ModelInfo> {
        let a = self.data_at();
        let flags = a.need("m_modelInfo.m_nFlags", "an integer")?;
        Ok(ModelInfo {
            flags: uint(flags).ok_or_else(|| a.bad("m_modelInfo.m_nFlags", "an integer"))?,
            hull_min: a.vec("m_modelInfo.m_vHullMin")?,
            hull_max: a.vec("m_modelInfo.m_vHullMax")?,
            view_min: a.vec("m_modelInfo.m_vViewMin")?,
            view_max: a.vec("m_modelInfo.m_vViewMax")?,
            mass: a.get("m_modelInfo.m_flMass").and_then(float).unwrap_or(0.0),
            eye_position: a.vec("m_modelInfo.m_vEyePosition")?,
            surface_property: a.text("m_modelInfo.m_sSurfaceProperty")?,
            key_value_text: a.text("m_modelInfo.m_keyValueText")?,
        })
    }

    /// `m_modelSkeleton`, its parallel arrays joined; they must have the same length.
    pub fn skeleton(&self) -> Result<Vec<Bone>> {
        let a = self.data_at();
        let s = "m_modelSkeleton";
        let names = a.list(&format!("{s}.m_boneName"), "a string", text)?;
        let parents = a.list(&format!("{s}.m_nParent"), "an integer", |n| int(n).and_then(|i| i32::try_from(i).ok()))?;
        let pos = a.list(&format!("{s}.m_bonePosParent"), "a vector", floats::<3>)?;
        let rot = a.list(&format!("{s}.m_boneRotParent"), "a quaternion", floats::<4>)?;
        let scale = a.list(&format!("{s}.m_boneScaleParent"), "a number", float)?;
        let sphere = a.list(&format!("{s}.m_boneSphere"), "a number", float)?;
        let flags = a.list(&format!("{s}.m_nFlag"), "an integer", uint)?;
        let n = names.len();
        if [parents.len(), pos.len(), rot.len(), scale.len(), sphere.len(), flags.len()].iter().any(|&l| l != n) {
            return Err(a.bad(s, "arrays of one length"));
        }
        let joined = names.into_iter().zip(parents).zip(pos).zip(rot).zip(scale).zip(sphere).zip(flags);
        Ok(joined
            .map(|((((((name, parent), position), rotation), scale), sphere), flags)| Bone { name, parent, position, rotation, scale, sphere, flags })
            .collect())
    }

    pub fn material_groups(&self) -> Result<Vec<MaterialGroup>> {
        self.data_at().list("m_materialGroups", "a material group", |g| {
            let materials = member(g, "m_materials")?;
            Some(MaterialGroup { name: text(member(g, "m_name")?)?, materials: materials.items().map(text).collect::<Option<_>>()? })
        })
    }

    pub fn body_groups(&self) -> Result<BodyGroups> {
        let a = self.data_at();
        Ok(BodyGroups {
            names: a.list("m_meshGroups", "a string", text)?,
            mesh_masks: a.list("m_refMeshGroupMasks", "an integer", uint)?,
            default_mask: a.get("m_nDefaultMeshGroupMask").and_then(uint),
        })
    }

    // Each list on its own, so that one badly typed leaves the reports on the others.
    pub(crate) fn mask_lists(&self) -> (Option<usize>, Option<Vec<u64>>, Option<Vec<u64>>) {
        let a = self.data_at();
        let masks = |path| a.list(path, "an integer", uint).ok();
        (a.list("m_meshGroups", "a string", text).ok().map(|n| n.len()), masks("m_refMeshGroupMasks"), masks("m_refLODGroupMasks"))
    }

    pub fn lods(&self) -> Result<Lods> {
        let a = self.data_at();
        Ok(Lods { mesh_masks: a.list("m_refLODGroupMasks", "an integer", uint)?, switch_distances: a.list("m_lodGroupSwitchDistances", "a number", float)? })
    }

    /// The meshes the main view never draws whatever the distance and body groups, unless a LOD is forced: a body group
    /// mask of 0, or a LOD mask without a level the switch distances lead to. The engine takes the last level past 0
    /// whose distance is above 0 and passed, else 0 (`scenesystem.dll` `sub_18007EFA0`, `sub_1804DAFD0`). Not a fault
    /// as such: three game models hide a mesh this way. A mesh whose mask is missing is not listed; see [`Oddity`](crate::Oddity).
    pub fn undrawn_meshes(&self) -> Result<Vec<usize>> {
        let (bodies, lods) = (self.body_groups()?.mesh_masks, self.lods()?);
        let (mut reached, mut nearest) = (1u64, f32::INFINITY);
        for (i, &d) in lods.switch_distances.iter().enumerate().take(64).skip(1).rev() {
            if d > 0.0 && d < nearest {
                (reached, nearest) = (reached | 1 << i, d);
            }
        }
        let hidden = |mesh: &usize| bodies.get(*mesh) == Some(&0) || lods.mesh_masks.get(*mesh).is_some_and(|m| m & reached == 0);
        Ok((0..self.mesh_count()).filter(hidden).collect())
    }

    /// `m_refMeshes`: one per old-form mesh, usually empty names.
    pub fn ref_meshes(&self) -> Result<Vec<String>> {
        self.data_at().list("m_refMeshes", "a string", text)
    }

    pub fn anim_graphs(&self) -> Result<Vec<AnimGraphRef>> {
        self.data_at().list("m_animGraph2Refs", "a graph reference", |g| {
            Some(AnimGraphRef { identifier: text(member(g, "m_sIdentifier")?)?, graph: text(member(g, "m_hGraph")?)? })
        })
    }

    pub fn nm_skeletons(&self) -> Result<Vec<String>> {
        self.data_at().list("m_vecNmSkeletonRefs", "a string", text)
    }

    /// `m_remappingTable` and `m_remappingTableStarts`: model bone indices per mesh.
    pub fn remapping(&self) -> Result<(Vec<i64>, Vec<u64>)> {
        let a = self.data_at();
        Ok((a.list("m_remappingTable", "an integer", int)?, a.list("m_remappingTableStarts", "an integer", uint)?))
    }

    /// Every mesh in `CTRL` order.
    pub fn meshes(&self) -> impl Iterator<Item = Mesh<'_>> + '_ {
        (0..self.meshes.len()).filter_map(|i| self.mesh(i))
    }

    pub fn mesh(&self, i: usize) -> Option<Mesh<'_>> {
        let slot = self.meshes.get(i)?;
        let b = self.mdats.get(slot.mdat)?;
        Some(Mesh { entry: &slot.entry, at: At { index: b.index, doc: &b.doc } })
    }

    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// The attachments of the first mesh: the engine's set, since every game model has the same set in every `MDAT`.
    pub fn attachments(&self) -> Result<Vec<Attachment>> {
        self.meshes().next().map_or(Ok(Vec::new()), |m| m.attachments())
    }

    /// Every attachment a camera reads: the names `client.dll` holds (those the model has, pose sets up to the
    /// first gap) and the names the model's key-value text gives its scene and tool cameras.
    /// A key-value text that does not read leaves out only the names it would give, and says why.
    pub fn camera_attachments(&self) -> Result<CameraAttachments> {
        let have: Vec<String> = self.attachments()?.into_iter().map(|a| a.key).collect();
        let has = |n: &str| have.iter().any(|h| h.eq_ignore_ascii_case(n));
        let mut out: Vec<CameraAttachment> = Vec::new();
        let mut add = |name: &str, u: CameraUse| match out.iter_mut().find(|c| c.name.eq_ignore_ascii_case(name)) {
            Some(c) => c.uses.push(u),
            None => out.push(CameraAttachment { name: name.to_owned(), uses: vec![u], present: has(name) }),
        };
        for n in ["standing_pivot", "crouching_pivot"] {
            if has(n) {
                add(n, CameraUse::Pivot);
            }
        }
        for set in ["near", "far", "gunaim"] {
            for index in 0..100u32 {
                let n = format!("{set}_{index:02}");
                if !has(&n) {
                    break;
                }
                add(&n, CameraUse::PoseSet { set, index });
            }
        }
        if has("portrait_camera") {
            add("portrait_camera", CameraUse::Portrait);
        }
        let doc = match self.info().and_then(|i| crate::kvtext::parse(&i.key_value_text).map_err(Error::KeyValueText)) {
            Ok(d) => d,
            Err(e) => return Ok(CameraAttachments { attachments: out, text_problem: Some(e) }),
        };
        if let Some(scenes) = doc.get("CitadelModelSceneData_t").and_then(|d| d.get("m_scenes")) {
            for (scene, v) in scenes.members() {
                for (_, entity) in v.get("m_settings").map_or(&[][..], |s| s.members()) {
                    if let Some(n) = entity.get("m_strAttachmentName").and_then(crate::kvtext::Text::as_str).filter(|n| !n.is_empty()) {
                        add(n, CameraUse::Scene { scene: scene.clone() });
                    }
                }
            }
        }
        for cam in doc.get("AttachmentCameraData").map_or(&[][..], |a| a.items()) {
            if let Some(n) = cam.get("attachment_name").and_then(crate::kvtext::Text::as_str).filter(|n| !n.is_empty()) {
                add(n, CameraUse::Tool);
            }
        }
        Ok(CameraAttachments { attachments: out, text_problem: None })
    }

    /// Whether every mesh carries the same attachments.
    pub fn attachments_agree(&self) -> Result<bool> {
        let mut sets = self.meshes().map(|m| m.attachments());
        let Some(first) = sets.next().transpose()? else { return Ok(true) };
        for s in sets {
            if s? != first {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// One mesh: its `CTRL` entry and its `MDAT` document.
pub struct Mesh<'m> {
    entry: &'m MeshEntry,
    at: At<'m>,
}

impl<'m> Mesh<'m> {
    pub fn entry(&self) -> &'m MeshEntry {
        self.entry
    }

    /// Block index of the `MDAT`.
    pub fn block(&self) -> usize {
        self.at.index
    }

    pub fn document(&self) -> &'m Document {
        self.at.doc
    }

    pub fn scene_objects(&self) -> Result<Vec<SceneObject>> {
        let a = &self.at;
        let n = a.get("m_sceneObjects").filter(|n| kv::is_array(*n)).ok_or_else(|| a.bad("m_sceneObjects", "an array"))?;
        let mut out = Vec::new();
        for (i, o) in n.items().enumerate() {
            let p = format!("m_sceneObjects[{i}]");
            let v3 = |k: &str| member(o, k).and_then(floats::<3>).ok_or_else(|| a.bad(&format!("{p}.{k}"), "a vector"));
            let (min, max) = (v3("m_vMinBounds")?, v3("m_vMaxBounds")?);
            let draws = a.list(&format!("{p}.m_drawCalls"), "a draw call", draw_call)?;
            out.push(SceneObject { min, max, draw_calls: draws });
        }
        Ok(out)
    }

    pub fn skeleton(&self) -> Result<MeshSkeleton> {
        let a = &self.at;
        let bones = a.list("m_skeleton.m_bones", "a bone", |b| {
            let bbox = member(b, "m_bbox")?;
            Some(MeshBone {
                name: text(member(b, "m_boneName")?)?,
                parent: text(member(b, "m_parentName")?)?,
                inv_bind_pose: floats::<12>(member(b, "m_invBindPose")?)?,
                center: floats::<3>(member(bbox, "m_vecCenter")?)?,
                size: floats::<3>(member(bbox, "m_vecSize")?)?,
                sphere: float(member(b, "m_flSphereRadius")?)?,
            })
        })?;
        Ok(MeshSkeleton { bones, bone_weight_count: a.get("m_skeleton.m_nBoneWeightCount").and_then(int).unwrap_or(0) })
    }

    pub fn attachments(&self) -> Result<Vec<Attachment>> {
        self.at.list("m_attachments", "an attachment", attachment)
    }

    /// `m_morphSet`.
    pub fn morph_set(&self) -> Option<&'m str> {
        self.at.get("m_morphSet").and_then(kv::str_of)
    }
}

fn draw_call(d: NodeRef<'_>) -> Option<DrawCall> {
    let i = |k: &str| member(d, k).and_then(int);
    let handle = |n: NodeRef<'_>| member(n, "m_hBuffer").and_then(uint);
    Some(DrawCall {
        material: text(member(d, "m_material")?)?,
        primitive: text(member(d, "m_nPrimitiveType")?)?,
        base_vertex: i("m_nBaseVertex")?,
        vertex_count: i("m_nVertexCount")?,
        start_index: i("m_nStartIndex")?,
        index_count: i("m_nIndexCount")?,
        vertex_buffers: member(d, "m_vertexBuffers")?.items().map(handle).collect::<Option<_>>()?,
        index_buffer: handle(member(d, "m_indexBuffer")?)?,
    })
}

pub(crate) fn attachment(x: NodeRef<'_>) -> Option<Attachment> {
    let v = member(x, "value")?;
    let count = usize::try_from(uint(member(v, "m_nInfluences")?)?).ok()?;
    let names: Vec<String> = member(v, "m_influenceNames")?.items().map(text).collect::<Option<_>>()?;
    let offsets: Vec<[f32; 3]> = member(v, "m_vInfluenceOffsets")?.items().map(floats::<3>).collect::<Option<_>>()?;
    let rotations: Vec<[f32; 4]> = member(v, "m_vInfluenceRotations")?.items().map(floats::<4>).collect::<Option<_>>()?;
    let weights: Vec<f32> = member(v, "m_influenceWeights")?.items().map(float).collect::<Option<_>>()?;
    let roots: Vec<bool> = member(v, "m_bInfluenceRootTransform")?.items().map(|b| b.as_bool()).collect::<Option<_>>()?;
    let slots = names.len();
    if [offsets.len(), rotations.len(), weights.len(), roots.len()].iter().any(|&l| l != slots) || count > slots {
        return None;
    }
    let joined = names.into_iter().zip(offsets).zip(rotations).zip(weights).zip(roots).take(count);
    let influences =
        joined.map(|((((bone, offset), rotation), weight), root_transform)| Influence { bone, offset, rotation, weight, root_transform }).collect();
    Some(Attachment {
        key: text(member(x, "key")?)?,
        name: text(member(v, "m_name")?)?,
        influences,
        slots,
        ignore_rotation: member(v, "m_bIgnoreRotation").and_then(|b| b.as_bool()).unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::is_camera_attachment;

    #[test]
    fn camera_attachments_are_the_ones_client_reads() {
        for n in ["standing_pivot", "crouching_pivot", "near_00", "far_02", "gunaim_11", "portrait_camera", "Near_01"] {
            assert!(is_camera_attachment(n), "{n}");
        }
        for n in ["near_", "near_0", "near_000", "far_ab", "portrait_camera_2", "aim", "gunaim"] {
            assert!(!is_camera_attachment(n), "{n}");
        }
    }
}
