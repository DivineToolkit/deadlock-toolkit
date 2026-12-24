// Places new particles in the hitboxes or on the bones of the model at a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_CreateOnModel",
    list: List::Initializers,
    engine: &[0x12B0B0, 0x123B00, 0x4F560, 0x4EB80],
    notes: &[Note::Rounding("where a hitbox is comes from a matrix in the game and is given as a rotation here")],
    build,
};

struct OnModel {
    hitboxes: HitboxInput,
    transform: TransformValue,
    tries: i32,
    by_volume: bool,
    even: bool,
    wanted: FloatValue,
    /// The control point whose position names the hitbox instead.
    wanted_by: Option<usize>,
    scale: VectorValue,
    bone_velocity: f32,
    max_bone_velocity: f32,
    bias: VectorValue,
    local: bool,
    shell: FloatValue,
    /// Whether it was to pick places on the mesh, which has more attributes.
    mesh: bool,
}

/// More tries than any file asks for; each particle takes as long as it has tries.
const MOST_TRIES: i32 = 1024;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mesh = b.bool_or("m_bUseMesh", false)?;
    b.expect("m_bUseMesh", !mesh);
    b.ignore(&["m_flMeshNormalOffset"]);
    let tries = b.int("m_nForceInModel")?;
    if !(0..=MOST_TRIES).contains(&tries) {
        return Err(BuildError(Reason::Field { field: format!("m_nForceInModel = {tries}") }));
    }
    let point = b.model_input("m_modelInput")?;
    let hitboxes = b.hitboxes(point)?;
    let on_model = OnModel {
        transform: b.transform("m_transformInput")?,
        tries,
        by_volume: b.bool("m_bScaleToVolume")? && !hitboxes.uses_bones(),
        even: b.bool("m_bEvenDistribution")?,
        wanted: b.float_input("m_nDesiredHitbox")?,
        wanted_by: usize::try_from(b.int("m_nHitboxValueFromControlPointIndex")?.min(63)).ok(),
        scale: b.vector_input("m_vecHitBoxScale")?,
        bone_velocity: b.float("m_flBoneVelocity")?,
        max_bone_velocity: b.float("m_flMaxBoneVelocity")?,
        bias: b.vector_input("m_vecDirectionBias")?,
        local: b.bool("m_bLocalCoords")?,
        shell: b.float_input("m_flShellSize")?,
        mesh,
        hitboxes,
    };
    Ok(Built::initializer(on_model))
}

/// Whether a hitbox is more than the state it starts as.
fn is_set(b: &Placed) -> bool {
    b.mins != [0.0; 3] || b.maxs != [0.0; 3] || b.transform != Transform::IDENTITY
}

fn is_finite(b: &Placed) -> bool {
    b.transform.position.iter().chain(&b.transform.rotation).all(|v| v.is_finite())
}

impl OnModel {
    /// What a particle takes over from the movement of its hitbox since the time before.
    fn velocity(&self, hitboxes: &Hitboxes, hitbox: i32) -> Option<Vec3> {
        if self.bone_velocity == 0.0 || !hitboxes.have_moved() {
            return None;
        }
        let k = usize::try_from(hitbox).ok()?;
        let (now, before) = (hitboxes.now.get(k)?, hitboxes.before.get(k)?);
        if !is_set(now) || !is_set(before) || !is_finite(before) {
            return None;
        }
        let time = hitboxes.time - hitboxes.time_before;
        let v = math::sub(now.transform.position, before.transform.position).map(|d| (d / time) * self.bone_velocity);
        let max = self.max_bone_velocity;
        let fast = max > 0.0 && (v[1] * v[1] + v[0] * v[0]) + v[2] * v[2] > max * max;
        Some(if fast { math::scale(math::unit(v), max) } else { v })
    }
}

impl Initializer for OnModel {
    type State = ();

    fn access(&self) -> Access {
        let on_mesh = Attribute::NORMAL.set() | Attribute::BONES.set() | Attribute::BONE_WEIGHTS.set();
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::HITBOX.set() | Attribute::HITBOX_RELATIVE.set();
        Access {
            reads: Attribute::CREATION_TIME.set(),
            writes: writes | Attribute::CREATION_TIME.set() | if self.mesh { on_mesh } else { AttributeSet::EMPTY },
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let bias = self.bias.collection(cx);
        let shell = self.shell.collection(cx);
        let from = self.transform.at(&cx.points, &cx.time, cx.time.current);
        let bias = if self.local { math::rotate(from.rotation, bias) } else { bias };
        let mut hitbox = truncate(self.wanted.collection(cx));
        if let Some(point) = self.wanted_by {
            hitbox = truncate(cx.points.get(point).position[0]);
        }
        let scale = self.scale.collection(cx);
        let Some(hitboxes) = cx.hitboxes(&self.hitboxes, self.by_volume) else { return };
        let pick = Pick { tries: self.tries, hitbox, scale, shell, bias, even: self.even, by_volume: self.by_volume, from: from.position };
        let mut number = cx.batch_number();
        for i in new {
            let picked = cx.pick(&pick, &hitboxes, &mut number);
            if cx.is_pending(Attribute::HITBOX) {
                cx.particles.set(Attribute::HITBOX, i, Cell::Int(picked.hitbox));
            }
            cx.particles.set_vector(Attribute::POSITION, i, picked.position);
            if cx.is_pending(Attribute::PREVIOUS_POSITION) {
                let velocity = self.velocity(&hitboxes, cx.particles.int(Attribute::HITBOX, i));
                let before = velocity.map_or(picked.position, |v| math::sub(picked.position, v.map(|v| cx.time.previous_dt * v)));
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, before);
            }
            if cx.is_pending(Attribute::HITBOX_RELATIVE) {
                cx.particles.set_vector(Attribute::HITBOX_RELATIVE, i, picked.relative);
            }
        }
    }
}
