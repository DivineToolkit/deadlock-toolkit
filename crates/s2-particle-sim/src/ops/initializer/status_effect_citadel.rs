// Hands a status effect's settings to each new particle, in attributes its material reads instead of their usual use.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_StatusEffectCitadel", list: List::Initializers, engine: &[0x1663F0, 0x166310], notes: &[], build };

struct Status {
    numbers: [(Attribute, f32); 10],
    vectors: [(Attribute, Vec3); 3],
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let combo = b.choice("m_nDetailCombo")? as i32 as f32;
    let numbers = [
        (Attribute::SEQUENCE, combo),
        (Attribute::RADIUS, b.float("m_flSFXColorWarpAmount")?),
        (Attribute::ROTATION, b.float("m_flSFXNormalAmount")?),
        (Attribute::ROTATION_SPEED, b.float("m_flSFXMetalnessAmount")?),
        (Attribute::ALPHA, b.float("m_flSFXRoughnessAmount")?),
        (Attribute::TRAIL_LENGTH, b.float("m_flSFXSelfIllumAmount")?),
        (Attribute::YAW, b.float("m_flSFXSDetailAmount")?),
        (Attribute::SEQUENCE1, b.float("m_flSFXSDetailScale")?),
        (Attribute::ALPHA2, b.float("m_flSFXSScale")?),
        (Attribute::PITCH, b.float("m_flSFXSUseModelUVs")?),
    ];
    let mut three = |[x, y, z]: [&str; 3]| Ok::<_, BuildError>([b.float(x)?, b.float(y)?, b.float(z)?]);
    let vectors = [
        (Attribute::POSITION, three(["m_flSFXSDetailScrollX", "m_flSFXSDetailScrollY", "m_flSFXSDetailScrollZ"])?),
        (Attribute::PREVIOUS_POSITION, three(["m_flSFXSScrollX", "m_flSFXSScrollY", "m_flSFXSScrollZ"])?),
        (Attribute::HITBOX_RELATIVE, three(["m_flSFXSOffsetX", "m_flSFXSOffsetY", "m_flSFXSOffsetZ"])?),
    ];
    Ok(Built::initializer(Status { numbers, vectors }))
}

impl Initializer for Status {
    type State = ();

    fn access(&self) -> Access {
        let numbers = self.numbers.iter().fold(AttributeSet::EMPTY, |all, (a, _)| all | a.set());
        let writes = self.vectors.iter().fold(numbers, |all, (a, _)| all | a.set());
        Access { writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        for i in new {
            for (a, v) in self.numbers {
                cx.particles.set_float(a, i, v);
            }
            for (a, v) in self.vectors {
                cx.particles.set_vector(a, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> Status {
        let numbers = [
            Attribute::SEQUENCE,
            Attribute::RADIUS,
            Attribute::ROTATION,
            Attribute::ROTATION_SPEED,
            Attribute::ALPHA,
            Attribute::TRAIL_LENGTH,
            Attribute::YAW,
            Attribute::SEQUENCE1,
            Attribute::ALPHA2,
            Attribute::PITCH,
        ];
        let mut k = 0.0;
        let numbers = numbers.map(|a| {
            k += 1.0;
            (a, k)
        });
        let vectors = [Attribute::POSITION, Attribute::PREVIOUS_POSITION, Attribute::HITBOX_RELATIVE].map(|a| (a, [1.0, 2.0, 3.0]));
        Status { numbers, vectors }
    }

    // 166310: the thirteen attributes of the engine's table.
    #[test]
    fn every_attribute_it_sets_is_named() {
        let writes = status().access().writes;
        let want = [0, 2, 3, 4, 5, 7, 9, 10, 12, 13, 15, 16, 20];
        let want = want.into_iter().filter_map(Attribute::new).fold(AttributeSet::EMPTY, |all, a| all | a.set());
        assert_eq!(writes, want);
        assert_eq!(status().access().reads, AttributeSet::EMPTY);
    }
}
