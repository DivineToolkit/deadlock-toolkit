// Turns every particle as a transform is turned.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RemapTransformOrientationToRotations",
    list: List::Operators,
    engine: &[0x202A60, 0x202690],
    notes: &[Note::Rounding("the arctangent is the platform's")],
    build,
};

struct RemapOrientation {
    transform: TransformValue,
    /// Added to the orientation, in degrees.
    offset: Vec3,
    use_quat: bool,
    normal: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let transform = b.transform("m_TransformInput")?;
    let offset = b.vector("m_vecRotation")?;
    let use_quat = b.bool("m_bUseQuat")?;
    let normal = b.bool("m_bWriteNormal")?;
    Ok(Built::operator(RemapOrientation { transform, offset, use_quat, normal }))
}

impl Operator for RemapOrientation {
    type State = ();

    fn access(&self) -> Access {
        let writes = if self.normal { Attribute::NORMAL.set() } else { Attribute::PITCH.set() | Attribute::YAW.set() | Attribute::ROTATION.set() };
        Access { writes, ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let rotation = self.transform.at(&cx.points, &cx.time, cx.time.current).rotation;
        let v = math::remapped_orientation(rotation, self.offset, self.use_quat, self.normal, cx.reciprocal);
        for i in 0..cx.particles.lanes() {
            if self.normal {
                cx.particles.set_vector(Attribute::NORMAL, i, v);
            } else {
                for (attribute, angle) in [Attribute::PITCH, Attribute::YAW, Attribute::ROTATION].into_iter().zip(v) {
                    cx.particles.set_float(attribute, i, angle);
                }
            }
        }
    }
}
