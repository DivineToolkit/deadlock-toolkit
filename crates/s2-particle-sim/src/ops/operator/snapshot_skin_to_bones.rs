// Carries particles along with the bones of a model, less as they age.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::snapshot::Space;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_SnapshotSkinToBones",
    list: List::Operators,
    engine: &[0x1F0740, 0x1EFE80, 0x1EF670, 0x1EFE60, 0xA3F10],
    notes: &[Note::Rounding("the bones at rest are turned back here and stored that way in the game")],
    build,
};

struct SkinToBones {
    point: usize,
    normals: bool,
    radii: bool,
    fade: [f32; 2],
    jump_squared: f32,
    previous_scale: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let jump = b.float("m_flJumpThreshold")?;
    Ok(Built::operator(SkinToBones {
        point: b.int("m_nControlPointNumber")?.clamp(0, 63) as usize,
        normals: b.bool("m_bTransformNormals")?,
        radii: b.bool("m_bTransformRadii")?,
        fade: [b.float("m_flLifeTimeFadeStart")?, b.float("m_flLifeTimeFadeEnd")?],
        jump_squared: jump * jump,
        previous_scale: b.float("m_flPrevPosScale")?,
    }))
}

impl Operator for SkinToBones {
    type State = ();

    fn access(&self) -> Access {
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::RADIUS.set() | Attribute::NORMAL.set();
        let bones = Attribute::BONES.set() | Attribute::BONE_WEIGHTS.set();
        let reads = bones | Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::CREATION_TIME.set();
        Access { reads, writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let Some(skin) = cx.skin(self.point, &[]).filter(Skin::has_moved) else { return };
        if !cx.particles.is_stored(Attribute::BONES) || !cx.particles.is_stored(Attribute::BONE_WEIGHTS) {
            return;
        }
        let [x, y, z] = math::sub(cx.points.get(self.point).position, cx.points.previous(self.point).position);
        let jumped = (y * y + x * x) + z * z > self.jump_squared;
        let previous_scale = if jumped { 1.0 } else { self.previous_scale };
        let [start, last] = self.fade;
        let per_fade = if last > start { 1.0 / (last - start) } else { 0.0 };
        let end = if last <= 0.0 { 1.0e20 } else { last };
        for i in 0..cx.particles.len() {
            let age = cx.age(i);
            if !jumped && age >= end {
                continue;
            }
            let Cell::Bones(bones) = cx.particles.get(Attribute::BONES, i) else { continue };
            let Some([now, before]) = skin.both(bones, cx.particles.vector(Attribute::BONE_WEIGHTS, i)) else { continue };
            let turn = Space::of_matrix(&math::between(&now, &before));
            // One born within the step is where it belongs already.
            let mut part = if cx.time.dt >= age { 0.0 } else { 1.0 };
            if !jumped && age > start {
                part *= (1.0 - (age - start) * per_fade) * strength;
            }
            for (a, part) in [(Attribute::POSITION, part), (Attribute::PREVIOUS_POSITION, part * previous_scale)] {
                let from = cx.particles.vector(a, i);
                let to = turn.place(from);
                cx.particles.set_vector(a, i, std::array::from_fn(|k| (to[k] - from[k]) * part + from[k]));
            }
            if self.normals {
                let normal = turn.normal(cx.particles.vector(Attribute::NORMAL, i), cx.reciprocal);
                cx.particles.set_vector(Attribute::NORMAL, i, normal);
            }
            if self.radii {
                let radius = cx.particles.float(Attribute::RADIUS, i);
                cx.particles.set_float(Attribute::RADIUS, i, turn.largest() * radius);
            }
        }
    }
}
