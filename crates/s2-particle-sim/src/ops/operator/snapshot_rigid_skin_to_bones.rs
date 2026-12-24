// Puts particles where the bones of a model have them now, each one from where it was in the model when it was created.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::snapshot::Space;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_SnapshotRigidSkinToBones",
    list: List::Operators,
    engine: &[0x1EF740, 0x1EF670, 0x1EF680, 0xA3F10],
    notes: &[Note::Rounding("the bones at rest are turned back here and stored that way in the game")],
    build,
};

struct RigidSkin {
    point: usize,
    normals: bool,
    radii: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    Ok(Built::operator(RigidSkin { point, normals: b.bool("m_bTransformNormals")?, radii: b.bool("m_bTransformRadii")? }))
}

impl Operator for RigidSkin {
    type State = ();

    fn access(&self) -> Access {
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::RADIUS.set() | Attribute::NORMAL.set();
        let bones = Attribute::HITBOX_RELATIVE.set() | Attribute::BONES.set() | Attribute::BONE_WEIGHTS.set();
        let reads = bones | Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::CREATION_TIME.set();
        Access { reads, writes, initial: writes, ..Access::default() }
    }

    // The strength is not asked for.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let Some(skin) = cx.skin(self.point, &[]) else { return };
        if !cx.particles.is_stored(Attribute::BONES) || !cx.particles.is_stored(Attribute::BONE_WEIGHTS) {
            return;
        }
        for i in 0..cx.particles.len() {
            let Cell::Bones(bones) = cx.particles.get(Attribute::BONES, i) else { continue };
            let Some(now) = skin.now(bones, cx.particles.vector(Attribute::BONE_WEIGHTS, i)) else { continue };
            let space = Space::of_matrix(&now);
            let place = cx.particles.vector(Attribute::HITBOX_RELATIVE, i);
            let first = |a| cx.particles.initial(a, i);
            let previous = if let Cell::Vector(p) = first(Attribute::PREVIOUS_POSITION) { math::add(place, p) } else { place };
            let (normal, radius) = (first(Attribute::NORMAL), first(Attribute::RADIUS));
            cx.particles.set_vector(Attribute::POSITION, i, space.place(place));
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, space.place(previous));
            if let (true, Cell::Vector(n)) = (self.normals, normal) {
                cx.particles.set_vector(Attribute::NORMAL, i, space.normal(n, cx.reciprocal));
            }
            if let (true, Cell::Float(r)) = (self.radii, radius) {
                cx.particles.set_float(Attribute::RADIUS, i, space.largest() * r);
            }
        }
    }
}
