//! Read-only typed view of the cloth simulation model, `PHYS.m_pFeModel` (`PhysFeModelDesc_t`).

use s2_kv3::{DecodeOptions, NodeRef};

use crate::error::{Error, Result};
use crate::kv::{self, float, floats, member};
use crate::model::Model;
use crate::view::Bone;

/// One node's integrator settings (`FeNodeIntegrator_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeNodeIntegrator {
    /// `flPointDamping`.
    pub point_damping: f32,
    /// `flAnimationForceAttraction`.
    pub animation_force_attraction: f32,
    /// `flAnimationVertexAttraction`.
    pub animation_vertex_attraction: f32,
    /// `flGravity`.
    pub gravity: f32,
}

/// A node's rest transform (`CTransform`, stored as eight numbers: position, scale, rotation).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeTransform {
    /// Translation.
    pub position: [f32; 3],
    /// The fourth stored number; 1 within float error in every game file.
    pub scale: f32,
    /// Quaternion x, y, z, w.
    pub rotation: [f32; 4],
}

/// A distance constraint between two nodes (`FeRodConstraint_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeRod {
    /// `nNode`.
    pub node: [u16; 2],
    /// `flMaxDist`.
    pub max_dist: f32,
    /// `flMinDist`.
    pub min_dist: f32,
    /// `flWeight0`.
    pub weight0: f32,
    /// `flRelaxationFactor`.
    pub relaxation_factor: f32,
}

/// How far a node may stray from its animated place (`FeAnimStrayRadius_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeAnimStrayRadius {
    /// `nNode`.
    pub node: [u16; 2],
    /// `flMaxDist`.
    pub max_dist: f32,
    /// `flRelaxationFactor`.
    pub relaxation_factor: f32,
}

/// A bone control placed back from a solved node (`FeNodeReverseOffset_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeNodeReverseOffset {
    /// `vOffset`.
    pub offset: [f32; 3],
    /// `nBoneCtrl`.
    pub bone_ctrl: u16,
    /// `nTargetNode`.
    pub target_node: u16,
}

/// A node's turn rebuilt from four solved nodes (`FeNodeBase_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeNodeBase {
    /// `nNode`.
    pub node: u16,
    /// `nNodeX0`, `nNodeX1`.
    pub node_x: [u16; 2],
    /// `nNodeY0`, `nNodeY1`.
    pub node_y: [u16; 2],
    /// `qAdjust`, quaternion x, y, z, w.
    pub q_adjust: [f32; 4],
}

/// A child control held at an offset from its parent (`FeCtrlOffset_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeCtrlOffset {
    /// `vOffset`.
    pub offset: [f32; 3],
    /// `nCtrlParent`.
    pub ctrl_parent: u16,
    /// `nCtrlChild`.
    pub ctrl_child: u16,
}

/// A collision capsule with two radii, local to a node (`FeTaperedCapsuleRigid_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeTaperedCapsuleRigid {
    /// `vSphere`: centre x, y, z and radius of each end.
    pub sphere: [[f32; 4]; 2],
    /// `nNode`.
    pub node: u16,
    /// `nCollisionMask`.
    pub collision_mask: u16,
    /// `nVertexMapIndex`.
    pub vertex_map_index: u16,
    /// `nFlags`.
    pub flags: u16,
}

/// A collision sphere local to a node (`FeSphereRigid_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeSphereRigid {
    /// `vSphere`: centre x, y, z and radius.
    pub sphere: [f32; 4],
    /// `nNode`.
    pub node: u16,
    /// `nCollisionMask`.
    pub collision_mask: u16,
    /// `nVertexMapIndex`.
    pub vertex_map_index: u16,
    /// `nFlags`.
    pub flags: u16,
}

/// The four nodes a dynamic node takes its wind frame from (`FeNodeWindBase_t`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeNodeWindBase {
    /// `nNodeX0`, `nNodeX1`.
    pub node_x: [u16; 2],
    /// `nNodeY0`, `nNodeY1`.
    pub node_y: [u16; 2],
}

/// `PHYS.m_pFeModel` (`PhysFeModelDesc_t`): the nodes, constraints and colliders of cloth, hair and jiggle parts.
/// Field names follow the schema; arrays absent from the file are empty, as the engine leaves them.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct FeModel {
    /// `m_CtrlHash`: MurmurHash2 of the lowercased node name, seed `0x31415926`.
    pub ctrl_hash: Vec<u32>,
    /// `m_CtrlName`: one per node; a name that is not `$`-prefixed is a bone of the model's skeleton.
    pub ctrl_name: Vec<String>,
    /// `m_nNodeCount`.
    pub node_count: u16,
    /// `m_nStaticNodes`: the leading nodes the animation drives (inverse mass 0).
    pub static_nodes: u16,
    /// `m_nRotLockStaticNodes`.
    pub rot_lock_static_nodes: u16,
    /// `m_nFirstPositionDrivenNode`.
    pub first_position_driven_node: u16,
    /// `m_nStaticNodeFlags`.
    pub static_node_flags: u32,
    /// `m_nDynamicNodeFlags`.
    pub dynamic_node_flags: u32,
    /// `m_InitPose`: one per node.
    pub init_pose: Vec<FeTransform>,
    /// `m_SkelParents`: one per node, the parent node or -1.
    pub skel_parents: Vec<i16>,
    /// `m_NodeInvMasses`: one per node.
    pub node_inv_masses: Vec<f32>,
    /// `m_NodeIntegrator`: one per node.
    pub node_integrator: Vec<FeNodeIntegrator>,
    /// `m_NodeCollisionRadii`: one per dynamic node (see [`FeModel::dynamic_slot`]) or empty.
    pub node_collision_radii: Vec<f32>,
    /// `m_DynNodeFriction`: one per dynamic node or empty.
    pub dyn_node_friction: Vec<f32>,
    /// `m_Rods`.
    pub rods: Vec<FeRod>,
    /// `m_AnimStrayRadii`.
    pub anim_stray_radii: Vec<FeAnimStrayRadius>,
    /// `m_ReverseOffsets`.
    pub reverse_offsets: Vec<FeNodeReverseOffset>,
    /// `m_NodeBases`.
    pub node_bases: Vec<FeNodeBase>,
    /// `m_CtrlOffsets`.
    pub ctrl_offsets: Vec<FeCtrlOffset>,
    /// `m_TaperedCapsuleRigids`.
    pub tapered_capsule_rigids: Vec<FeTaperedCapsuleRigid>,
    /// `m_SphereRigids`.
    pub sphere_rigids: Vec<FeSphereRigid>,
    /// `m_DynNodeWindBases`: one per dynamic node.
    pub dyn_node_wind_bases: Vec<FeNodeWindBase>,
    /// `m_TreeParents`: the collision tree, leaves first (leaf k is dynamic node k), root last with 0xFFFF.
    pub tree_parents: Vec<u16>,
    /// `m_TreeCollisionMasks`: one per tree entry.
    pub tree_collision_masks: Vec<u16>,
    /// `m_TreeChildren`: the two children of each inner tree entry.
    pub tree_children: Vec<[u16; 2]>,
    /// `m_FreeNodes`.
    pub free_nodes: Vec<u16>,
    /// `m_nExtraIterations`.
    pub extra_iterations: u8,
    /// `m_nExtraGoalIterations`.
    pub extra_goal_iterations: u8,
    /// `m_flDefaultGravityScale`.
    pub default_gravity_scale: f32,
    /// `m_flAddWorldCollisionRadius`.
    pub add_world_collision_radius: f32,
}

impl FeModel {
    /// Number of nodes, `m_CtrlName.len()`.
    pub fn len(&self) -> usize {
        self.ctrl_name.len()
    }

    /// Whether the model has no nodes.
    pub fn is_empty(&self) -> bool {
        self.ctrl_name.is_empty()
    }

    /// Whether the node is static: animation drives it and the solver does not move it.
    pub fn is_static(&self, node: usize) -> bool {
        node < usize::from(self.static_nodes)
    }

    /// A dynamic node's place in the per-dynamic-node arrays (`node - m_nStaticNodes`); `None` for a static node.
    pub fn dynamic_slot(&self, node: usize) -> Option<usize> {
        node.checked_sub(usize::from(self.static_nodes)).filter(|_| node < self.len())
    }

    /// `m_NodeCollisionRadii` of a dynamic node.
    pub fn collision_radius(&self, node: usize) -> Option<f32> {
        self.node_collision_radii.get(self.dynamic_slot(node)?).copied()
    }

    /// `m_DynNodeFriction` of a dynamic node.
    pub fn friction(&self, node: usize) -> Option<f32> {
        self.dyn_node_friction.get(self.dynamic_slot(node)?).copied()
    }

    /// The collision tree leaf mask of a dynamic node.
    pub fn collision_mask(&self, node: usize) -> Option<u16> {
        self.tree_collision_masks.get(self.dynamic_slot(node)?).copied()
    }

    /// The skeleton bone of each node, matched by name without regard to case (the stored hash is of the
    /// lowercased name); `None` for a node no bone carries (cloth vertices, `$`-names the skeleton lacks).
    pub fn node_bones(&self, bones: &[Bone]) -> Vec<Option<usize>> {
        let mut by_name: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, b) in bones.iter().enumerate().rev() {
            by_name.insert(b.name.to_ascii_lowercase(), i);
        }
        self.ctrl_name.iter().map(|n| by_name.get(&n.to_ascii_lowercase()).copied()).collect()
    }

    /// Checks what must agree in every game file: per-node arrays one per node, per-dynamic-node arrays one per
    /// dynamic node or empty, the collision tree two per dynamic node less one, and every node index in range.
    pub fn check(&self) -> Result<()> {
        let bad = |field: &str, reason: &'static str| Err(Error::FeModel { field: field.to_owned(), reason });
        let n = self.len();
        if usize::from(self.node_count) != n {
            return bad("m_nNodeCount", "differs from the number of m_CtrlName");
        }
        let statics = usize::from(self.static_nodes);
        if statics > n || usize::from(self.rot_lock_static_nodes) > statics || usize::from(self.first_position_driven_node) > n {
            return bad("m_nStaticNodes", "a node count past the nodes");
        }
        let per_node = [
            ("m_CtrlHash", self.ctrl_hash.len()),
            ("m_InitPose", self.init_pose.len()),
            ("m_SkelParents", self.skel_parents.len()),
            ("m_NodeInvMasses", self.node_inv_masses.len()),
            ("m_NodeIntegrator", self.node_integrator.len()),
        ];
        if let Some((f, _)) = per_node.iter().find(|(_, l)| *l != n) {
            return bad(f, "not one per node");
        }
        let dynamic = n - statics;
        let per_dyn = [
            ("m_NodeCollisionRadii", self.node_collision_radii.len()),
            ("m_DynNodeFriction", self.dyn_node_friction.len()),
            ("m_DynNodeWindBases", self.dyn_node_wind_bases.len()),
        ];
        if let Some((f, _)) = per_dyn.iter().find(|(_, l)| *l != 0 && *l != dynamic) {
            return bad(f, "not one per dynamic node");
        }
        let tree = self.tree_parents.len();
        if tree != self.tree_collision_masks.len() || (dynamic > 0 && tree != 2 * dynamic - 1) || (tree > 0 && self.tree_children.len() + 1 != dynamic) {
            return bad("m_TreeParents", "not a tree over the dynamic nodes");
        }
        if self.tree_parents.iter().any(|&p| p != u16::MAX && usize::from(p) >= tree) || self.tree_children.iter().flatten().any(|&c| usize::from(c) >= tree) {
            return bad("m_TreeParents", "an entry past the tree");
        }
        if self.skel_parents.iter().any(|&p| p < -1 || p >= 0 && p as usize >= n) {
            return bad("m_SkelParents", "a parent past the nodes");
        }
        let node = |i: u16| usize::from(i) < n;
        let ok = self.rods.iter().all(|r| r.node.iter().all(|&i| node(i)))
            && self.anim_stray_radii.iter().all(|r| r.node.iter().all(|&i| node(i)))
            && self.reverse_offsets.iter().all(|r| node(r.bone_ctrl) && node(r.target_node))
            && self.node_bases.iter().all(|b| [b.node, b.node_x[0], b.node_x[1], b.node_y[0], b.node_y[1]].into_iter().all(node))
            && self.ctrl_offsets.iter().all(|c| node(c.ctrl_parent) && node(c.ctrl_child))
            && self.tapered_capsule_rigids.iter().all(|c| node(c.node))
            && self.sphere_rigids.iter().all(|s| node(s.node))
            && self.dyn_node_wind_bases.iter().all(|w| w.node_x.iter().chain(&w.node_y).all(|&i| node(i)))
            && self.free_nodes.iter().all(|&i| node(i));
        if !ok {
            return bad("m_pFeModel", "a node index past the nodes");
        }
        Ok(())
    }
}

/// Reads fields of one `PhysFeModelDesc_t` table, naming the block and path in errors.
struct Reader<'d> {
    index: usize,
    fe: NodeRef<'d>,
}

impl<'d> Reader<'d> {
    fn bad(&self, path: &str, want: &'static str) -> Error {
        Error::Field { index: self.index, path: format!("m_pFeModel.{path}"), want }
    }

    fn scalar<T>(&self, key: &str, want: &'static str, f: impl Fn(NodeRef<'d>) -> Option<T>) -> Result<T> {
        member(self.fe, key).and_then(f).ok_or_else(|| self.bad(key, want))
    }

    // An absent array is empty, as the engine leaves it.
    fn list<T>(&self, key: &str, want: &'static str, f: impl Fn(NodeRef<'d>) -> Option<T>) -> Result<Vec<T>> {
        let Some(n) = member(self.fe, key) else { return Ok(Vec::new()) };
        if !kv::is_array(n) {
            return Err(self.bad(key, want));
        }
        n.items().enumerate().map(|(i, x)| f(x).ok_or_else(|| self.bad(&format!("{key}[{i}]"), want))).collect()
    }
}

fn int<T: TryFrom<i64>>(n: NodeRef<'_>) -> Option<T> {
    kv::int(n).and_then(|i| T::try_from(i).ok())
}

fn ints<T: TryFrom<i64> + Copy + Default, const N: usize>(n: NodeRef<'_>) -> Option<[T; N]> {
    let mut out = [T::default(); N];
    let mut items = n.items();
    for slot in &mut out {
        *slot = int(items.next()?)?;
    }
    items.next().is_none().then_some(out)
}

fn field<'a, T>(n: NodeRef<'a>, key: &str, f: impl Fn(NodeRef<'a>) -> Option<T>) -> Option<T> {
    member(n, key).and_then(f)
}

fn transform(n: NodeRef<'_>) -> Option<FeTransform> {
    let v = floats::<8>(n)?;
    Some(FeTransform { position: [v[0], v[1], v[2]], scale: v[3], rotation: [v[4], v[5], v[6], v[7]] })
}

fn integrator(n: NodeRef<'_>) -> Option<FeNodeIntegrator> {
    Some(FeNodeIntegrator {
        point_damping: field(n, "flPointDamping", float)?,
        animation_force_attraction: field(n, "flAnimationForceAttraction", float)?,
        animation_vertex_attraction: field(n, "flAnimationVertexAttraction", float)?,
        gravity: field(n, "flGravity", float)?,
    })
}

fn rod(n: NodeRef<'_>) -> Option<FeRod> {
    Some(FeRod {
        node: field(n, "nNode", ints)?,
        max_dist: field(n, "flMaxDist", float)?,
        min_dist: field(n, "flMinDist", float)?,
        weight0: field(n, "flWeight0", float)?,
        relaxation_factor: field(n, "flRelaxationFactor", float)?,
    })
}

fn stray(n: NodeRef<'_>) -> Option<FeAnimStrayRadius> {
    Some(FeAnimStrayRadius {
        node: field(n, "nNode", ints)?,
        max_dist: field(n, "flMaxDist", float)?,
        relaxation_factor: field(n, "flRelaxationFactor", float)?,
    })
}

fn reverse(n: NodeRef<'_>) -> Option<FeNodeReverseOffset> {
    Some(FeNodeReverseOffset { offset: field(n, "vOffset", floats)?, bone_ctrl: field(n, "nBoneCtrl", int)?, target_node: field(n, "nTargetNode", int)? })
}

fn base(n: NodeRef<'_>) -> Option<FeNodeBase> {
    Some(FeNodeBase {
        node: field(n, "nNode", int)?,
        node_x: [field(n, "nNodeX0", int)?, field(n, "nNodeX1", int)?],
        node_y: [field(n, "nNodeY0", int)?, field(n, "nNodeY1", int)?],
        q_adjust: field(n, "qAdjust", floats)?,
    })
}

fn ctrl_offset(n: NodeRef<'_>) -> Option<FeCtrlOffset> {
    Some(FeCtrlOffset { offset: field(n, "vOffset", floats)?, ctrl_parent: field(n, "nCtrlParent", int)?, ctrl_child: field(n, "nCtrlChild", int)? })
}

fn capsule(n: NodeRef<'_>) -> Option<FeTaperedCapsuleRigid> {
    let s = member(n, "vSphere")?;
    let mut items = s.items();
    let sphere = [floats(items.next()?)?, floats(items.next()?)?];
    if items.next().is_some() {
        return None;
    }
    Some(FeTaperedCapsuleRigid {
        sphere,
        node: field(n, "nNode", int)?,
        collision_mask: field(n, "nCollisionMask", int)?,
        vertex_map_index: field(n, "nVertexMapIndex", int)?,
        flags: field(n, "nFlags", int)?,
    })
}

fn sphere(n: NodeRef<'_>) -> Option<FeSphereRigid> {
    Some(FeSphereRigid {
        sphere: field(n, "vSphere", floats)?,
        node: field(n, "nNode", int)?,
        collision_mask: field(n, "nCollisionMask", int)?,
        vertex_map_index: field(n, "nVertexMapIndex", int)?,
        flags: field(n, "nFlags", int)?,
    })
}

fn wind(n: NodeRef<'_>) -> Option<FeNodeWindBase> {
    Some(FeNodeWindBase { node_x: [field(n, "nNodeX0", int)?, field(n, "nNodeX1", int)?], node_y: [field(n, "nNodeY0", int)?, field(n, "nNodeY1", int)?] })
}

fn children(n: NodeRef<'_>) -> Option<[u16; 2]> {
    field(n, "nChild", ints)
}

fn read(index: usize, fe: NodeRef<'_>) -> Result<FeModel> {
    let r = Reader { index, fe };
    const INT: &str = "an integer in range";
    Ok(FeModel {
        ctrl_hash: r.list("m_CtrlHash", INT, int)?,
        ctrl_name: r.list("m_CtrlName", "a string", |n| kv::str_of(n).map(str::to_owned))?,
        node_count: r.scalar("m_nNodeCount", INT, int)?,
        static_nodes: r.scalar("m_nStaticNodes", INT, int)?,
        rot_lock_static_nodes: r.scalar("m_nRotLockStaticNodes", INT, int)?,
        first_position_driven_node: r.scalar("m_nFirstPositionDrivenNode", INT, int)?,
        static_node_flags: r.scalar("m_nStaticNodeFlags", INT, int)?,
        dynamic_node_flags: r.scalar("m_nDynamicNodeFlags", INT, int)?,
        init_pose: r.list("m_InitPose", "eight numbers", transform)?,
        skel_parents: r.list("m_SkelParents", INT, int)?,
        node_inv_masses: r.list("m_NodeInvMasses", "a number", float)?,
        node_integrator: r.list("m_NodeIntegrator", "a FeNodeIntegrator_t", integrator)?,
        node_collision_radii: r.list("m_NodeCollisionRadii", "a number", float)?,
        dyn_node_friction: r.list("m_DynNodeFriction", "a number", float)?,
        rods: r.list("m_Rods", "a FeRodConstraint_t", rod)?,
        anim_stray_radii: r.list("m_AnimStrayRadii", "a FeAnimStrayRadius_t", stray)?,
        reverse_offsets: r.list("m_ReverseOffsets", "a FeNodeReverseOffset_t", reverse)?,
        node_bases: r.list("m_NodeBases", "a FeNodeBase_t", base)?,
        ctrl_offsets: r.list("m_CtrlOffsets", "a FeCtrlOffset_t", ctrl_offset)?,
        tapered_capsule_rigids: r.list("m_TaperedCapsuleRigids", "a FeTaperedCapsuleRigid_t", capsule)?,
        sphere_rigids: r.list("m_SphereRigids", "a FeSphereRigid_t", sphere)?,
        dyn_node_wind_bases: r.list("m_DynNodeWindBases", "a FeNodeWindBase_t", wind)?,
        tree_parents: r.list("m_TreeParents", INT, int)?,
        tree_collision_masks: r.list("m_TreeCollisionMasks", INT, int)?,
        tree_children: r.list("m_TreeChildren", "a FeTreeChildren_t", children)?,
        free_nodes: r.list("m_FreeNodes", INT, int)?,
        extra_iterations: r.scalar("m_nExtraIterations", INT, int)?,
        extra_goal_iterations: r.scalar("m_nExtraGoalIterations", INT, int)?,
        default_gravity_scale: r.scalar("m_flDefaultGravityScale", "a number", float)?,
        add_world_collision_radius: r.scalar("m_flAddWorldCollisionRadius", "a number", float)?,
    })
}

impl Model<'_> {
    /// The cloth simulation model of the `PHYS` block `CTRL` names; `None` without physics or when
    /// `m_pFeModel` is null. The block is decoded within what is left of the model's heap budget. A model that
    /// fails [`FeModel::check`] is an error, so the per-node helpers answer for every node in range;
    /// [`Model::fe_model_unchecked`] still reads it.
    pub fn fe_model(&self) -> Result<Option<FeModel>> {
        let fe = self.fe_model_unchecked()?;
        if let Some(fe) = &fe {
            fe.check()?;
        }
        Ok(fe)
    }

    /// [`Model::fe_model`] without the check, to show what a broken file holds: arrays may be shorter than the node
    /// count and indices past the nodes, and the per-node helpers answer `None` where an array ends early.
    pub fn fe_model_unchecked(&self) -> Result<Option<FeModel>> {
        let Some(p) = self.ctrl().and_then(|c| c.physics_block).and_then(|p| usize::try_from(p).ok()) else { return Ok(None) };
        let Some(block) = self.block(p) else { return Ok(None) };
        let own = self.limits.max_heap_bytes.unwrap_or(s2_kv3::DEFAULT_MAX_HEAP);
        let options = DecodeOptions { max_heap_bytes: Some(own.min(self.heap_left)), keep_empty_typed: self.limits.lenient };
        let doc = s2_kv3::decode_with(block, options).map_err(|source| Error::Kv3 { index: p, kind: s2_resource::FourCC::PHYS, source })?;
        let root = kv::root(&doc);
        let Some(fe) = member(root, "m_pFeModel") else { return Ok(None) };
        if !kv::is_object(fe) {
            return if fe.ty == s2_kv3::WireType::Null { Ok(None) } else { Err(Error::Field { index: p, path: "m_pFeModel".into(), want: "a table or null" }) };
        }
        Ok(Some(read(p, fe)?))
    }
}

#[cfg(test)]
mod tests {
    use s2_kv3::{Value, Version};
    use s2_resource::FourCC;

    use super::*;
    use crate::testutil::{ctrl, data, doc, entry, file, mdat, phys, refs, MAT};

    fn i(v: i64) -> Value {
        Value::Int(v)
    }

    fn f(v: f64) -> Value {
        Value::Double(v)
    }

    fn arr(v: Vec<Value>) -> Value {
        Value::Array(v)
    }

    fn obj(m: Vec<(&str, Value)>) -> Value {
        Value::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    // Three nodes: one static bone and a two-node chain under it.
    pub(super) fn fe_value() -> Value {
        let integ = |g: f64| {
            obj(vec![("flPointDamping", f(0.1)), ("flAnimationForceAttraction", f(0.2)), ("flAnimationVertexAttraction", f(0.3)), ("flGravity", f(g))])
        };
        let pose = |z: f64| arr(vec![f(0.0), f(0.0), f(z), f(1.0), f(0.0), f(0.0), f(0.0), f(1.0)]);
        obj(vec![
            ("m_CtrlHash", arr(vec![i(1), i(2), i(3)])),
            ("m_CtrlName", arr(vec![Value::String("root".into()), Value::String("Hair_0".into()), Value::String("$cloth_1".into())])),
            ("m_nStaticNodeFlags", i(0)),
            ("m_nDynamicNodeFlags", i(0)),
            ("m_nNodeCount", i(3)),
            ("m_nStaticNodes", i(1)),
            ("m_nRotLockStaticNodes", i(0)),
            ("m_nFirstPositionDrivenNode", i(3)),
            ("m_NodeBases", arr(vec![])),
            ("m_InitPose", arr(vec![pose(0.0), pose(1.0), pose(2.0)])),
            (
                "m_Rods",
                arr(vec![obj(vec![
                    ("nNode", arr(vec![i(1), i(2)])),
                    ("flMaxDist", f(1.0)),
                    ("flMinDist", f(0.5)),
                    ("flWeight0", f(0.5)),
                    ("flRelaxationFactor", f(1.0)),
                ])]),
            ),
            ("m_NodeInvMasses", arr(vec![f(0.0), f(1.0), f(1.0)])),
            ("m_NodeIntegrator", arr(vec![integ(0.0), integ(360.0), integ(360.0)])),
            ("m_NodeCollisionRadii", arr(vec![f(1.5), f(2.5)])),
            ("m_DynNodeFriction", arr(vec![])),
            (
                "m_SphereRigids",
                arr(vec![obj(vec![
                    ("vSphere", arr(vec![f(0.0), f(0.0), f(0.0), f(3.0)])),
                    ("nNode", i(0)),
                    ("nCollisionMask", i(1)),
                    ("nVertexMapIndex", i(65535)),
                    ("nFlags", i(0)),
                ])]),
            ),
            ("m_TreeParents", arr(vec![i(2), i(2), i(65535)])),
            ("m_TreeCollisionMasks", arr(vec![i(4), i(8), i(12)])),
            ("m_TreeChildren", arr(vec![obj(vec![("nChild", arr(vec![i(0), i(1)]))])])),
            ("m_SkelParents", arr(vec![i(-1), i(0), i(1)])),
            ("m_DynNodeWindBases", arr(vec![])),
            ("m_nExtraIterations", i(2)),
            ("m_nExtraGoalIterations", i(0)),
            ("m_flDefaultGravityScale", f(1.0)),
            ("m_flAddWorldCollisionRadius", f(0.0)),
        ])
    }

    fn model_with(version: Version, fe: Value) -> Vec<u8> {
        let phys_doc = doc(version, &obj(vec![("m_nFlags", i(0)), ("m_pFeModel", fe)])).encode().unwrap();
        file(vec![
            (FourCC::MVTX, vec![0; 36]),
            (FourCC::MIDX, vec![0; 6]),
            (FourCC::MDAT, mdat(version, MAT, &[])),
            (FourCC::PHYS, phys_doc),
            (FourCC::CTRL, ctrl(version, vec![entry(0, 0, 1, 2)], vec![phys(3)])),
            (FourCC::RERL, refs()),
            (FourCC::DATA, data(version, 1)),
        ])
    }

    #[test]
    fn reads_the_cloth_model_the_block_map_names() {
        for v in [Version::V4, Version::V5] {
            let bytes = model_with(v, fe_value());
            let m = Model::parse(&bytes).unwrap();
            let fe = m.fe_model().unwrap().unwrap();
            assert_eq!(fe.ctrl_name, ["root", "Hair_0", "$cloth_1"]);
            assert_eq!((fe.node_count, fe.static_nodes, fe.extra_iterations), (3, 1, 2));
            assert_eq!(fe.init_pose[2].position, [0.0, 0.0, 2.0]);
            assert_eq!(fe.init_pose[2].rotation, [0.0, 0.0, 0.0, 1.0]);
            assert_eq!(fe.node_integrator[1].gravity, 360.0);
            assert_eq!(fe.rods[0].node, [1, 2]);
            assert_eq!(fe.rods[0].min_dist, 0.5);
            assert_eq!(fe.skel_parents, [-1, 0, 1]);
            assert_eq!(fe.sphere_rigids[0].sphere[3], 3.0);
            assert_eq!(fe.sphere_rigids[0].vertex_map_index, 65535);
            assert!(fe.is_static(0) && !fe.is_static(1));
            assert_eq!((fe.dynamic_slot(0), fe.dynamic_slot(2), fe.dynamic_slot(3)), (None, Some(1), None));
            assert_eq!((fe.collision_radius(2), fe.collision_radius(0), fe.friction(1)), (Some(2.5), None, None));
            assert_eq!((fe.collision_mask(1), fe.collision_mask(2)), (Some(4), Some(8)));
            assert!(fe.free_nodes.is_empty() && fe.reverse_offsets.is_empty());
            fe.check().unwrap();
            let bones = m.skeleton().unwrap();
            let nb = fe.node_bones(&bones);
            assert_eq!(nb[0], bones.iter().position(|b| b.name == "root"));
            assert_eq!(nb[2], None);
        }
    }

    #[test]
    fn no_physics_or_a_null_model_is_none() {
        let v = Version::V5;
        let bytes = model_with(v, Value::Null);
        assert_eq!(Model::parse(&bytes).unwrap().fe_model().unwrap(), None);
        let plain = file(vec![
            (FourCC::MVTX, vec![0; 36]),
            (FourCC::MIDX, vec![0; 6]),
            (FourCC::MDAT, mdat(v, MAT, &[])),
            (FourCC::CTRL, ctrl(v, vec![entry(0, 0, 1, 2)], vec![])),
            (FourCC::RERL, refs()),
            (FourCC::DATA, data(v, 1)),
        ]);
        assert_eq!(Model::parse(&plain).unwrap().fe_model().unwrap(), None);
    }

    #[test]
    fn a_wrong_field_is_an_error_not_a_panic() {
        let mut fe = fe_value();
        let Value::Object(m) = &mut fe else { unreachable!() };
        for (k, v) in m.iter_mut() {
            if k == "m_Rods" {
                *v = arr(vec![obj(vec![("nNode", arr(vec![i(1), i(70000)]))])]);
            }
        }
        let bytes = model_with(Version::V5, fe);
        let e = Model::parse(&bytes).unwrap().fe_model().unwrap_err();
        assert!(matches!(&e, Error::Field { path, .. } if path == "m_pFeModel.m_Rods[0]"), "{e}");
        let bytes = model_with(Version::V5, i(3));
        assert!(matches!(Model::parse(&bytes).unwrap().fe_model(), Err(Error::Field { .. })));
    }

    #[test]
    fn a_model_that_fails_check_is_an_error() {
        // 65535 static nodes in a three-node model: the per-node helpers would all answer None.
        let mut fe = fe_value();
        let Value::Object(m) = &mut fe else { unreachable!() };
        for (k, v) in m.iter_mut() {
            if k == "m_nStaticNodes" {
                *v = i(65535);
            }
        }
        let bytes = model_with(Version::V5, fe);
        let m = Model::parse(&bytes).unwrap();
        assert!(matches!(m.fe_model(), Err(Error::FeModel { .. })));
        // Its values can still be read, and the helpers stay inside the arrays.
        let fe = m.fe_model_unchecked().unwrap().unwrap();
        assert_eq!((fe.static_nodes, fe.ctrl_name.len(), fe.rods.len()), (65535, 3, 1));
        assert!(matches!(fe.check(), Err(Error::FeModel { .. })));
        for node in [0, 2, 3, usize::MAX] {
            assert_eq!((fe.dynamic_slot(node), fe.collision_radius(node), fe.friction(node), fe.collision_mask(node)), (None, None, None, None));
        }
    }

    #[test]
    fn check_finds_what_does_not_agree() {
        let bytes = model_with(Version::V5, fe_value());
        let fe = Model::parse(&bytes).unwrap().fe_model().unwrap().unwrap();
        let broken = [
            FeModel { node_count: 4, ..fe.clone() },
            FeModel { node_collision_radii: vec![1.0], ..fe.clone() },
            FeModel { skel_parents: vec![-1, 0, 3], ..fe.clone() },
            FeModel { rods: vec![FeRod { node: [1, 3], ..fe.rods[0] }], ..fe.clone() },
            FeModel { tree_parents: vec![2, 2], ..fe.clone() },
            FeModel { static_nodes: 4, ..fe.clone() },
        ];
        for b in broken {
            assert!(matches!(b.check(), Err(Error::FeModel { .. })), "{b:?}");
        }
    }
}
