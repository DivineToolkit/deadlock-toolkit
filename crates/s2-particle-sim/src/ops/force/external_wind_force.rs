// Pushes by the wind of the world and by a force of its own.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_ExternalWindForce", list: List::Forces, engine: &[0x1159F0, 0x114D80, 0x114DE0, 0x396050], notes: &[], build };

struct Wind {
    place: VectorValue,
    scale: VectorValue,
    blows: bool,
    /// The class calls it the force of gravity.
    force: VectorValue,
    /// For under water and for a sampled gravity: read, and used by neither here.
    unused: (VectorValue, [FloatValue; 2]),
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let place = b.vector_input("m_vecSamplePosition")?;
    let scale = b.vector_input("m_vecScale")?;
    let force = b.vector_input("m_vecGravityForce")?;
    let unused = (b.vector_input("m_vecBuoyancyForce")?, [b.float_input("m_flLocalGravityScale")?, b.float_input("m_flLocalBuoyancyScale")?]);
    // Read and never compared: a sample for every particle, water and gravity.
    if place.is_of_particle() {
        return Err(BuildError(Reason::Field { field: "m_vecSamplePosition".to_owned() }));
    }
    for field in ["m_bSampleWater", "m_bSampleGravity", "m_bUseBasicMovementGravity"] {
        b.expect_false(field)?;
    }
    // Only looked at where every particle has its own sample.
    b.ignore(&["m_bDampenNearWaterPlane"]);
    Ok(Built::force(Wind { place, scale, blows: b.bool("m_bSampleWind")?, force, unused }))
}

/// The wind of the last sample.
#[derive(Debug, Clone)]
struct Kept {
    until: f32,
    wind: Vec3,
    at: Vec3,
}

impl Default for Kept {
    fn default() -> Self {
        Kept { until: -1.0, wind: [0.0; 3], at: [0.0; 3] }
    }
}

impl Force for Wind {
    type State = Kept;

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), ..Access::default() }
    }

    // The strength is not used.
    fn add(&self, kept: &mut Kept, cx: &mut StepCx, _: f32, total: &mut [Vec3]) {
        let mut scale = self.scale.reader(cx);
        let mut force = self.force.reader(cx);
        let (buoyancy, scales) = &self.unused;
        buoyancy.reader(cx);
        scales.iter().for_each(|s| _ = s.reader(cx));
        let at = self.place.reader(cx).at(cx, 0);
        if at != kept.at || kept.until <= cx.time.current || cx.time.current.is_nan() {
            let wind = if self.blows { cx.wind(at) } else { [0.0; 3] };
            *kept = Kept { until: cx.time.current + 0.1, wind, at };
        }
        // Asked once more, so the wind at the place counts twice.
        let fresh = self.blows.then(|| {
            let at = self.place.reader(cx).at(cx, 0);
            (cx.wind(at), cx.wind_in_volumes(at))
        });
        for (i, total) in total.iter_mut().enumerate() {
            let mut sum = math::add(force.at(cx, i), kept.wind);
            if let Some((point, volumes)) = fresh {
                sum = math::add(math::add(sum, point), volumes);
            }
            *total = math::add(math::mul(scale.at(cx, i), sum), *total);
        }
    }
}
