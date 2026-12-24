// Sets each particle's speed from a control point, three times it at birth and down to it over the latency.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_LagCompensation",
    list: List::Operators,
    engine: &[0x1FBF00, 0x1FBEC0],
    notes: &[Note::Rounding("the game takes its square roots' inverses with the processor's approximate instruction")],
    build,
};

struct Catch {
    /// The points the speed and the latency come from; nothing happens without both.
    points: Option<[usize; 2]>,
    latency_field: usize,
    /// `None` for the speed point's distance from the origin.
    speed_field: Option<usize>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let speed = usize::try_from(b.int("m_nDesiredVelocityCP")?).ok();
    let latency = usize::try_from(b.int("m_nLatencyCP")?).ok();
    Ok(Built::operator(Catch {
        points: speed.zip(latency).map(|(speed, latency)| [speed, latency]),
        // Put in range after loading (`1FBEC0`).
        latency_field: b.int("m_nLatencyCPField")?.clamp(0, 2) as usize,
        speed_field: usize::try_from(b.int("m_nDesiredVelocityCPField")?.min(2)).ok(),
    }))
}

impl Operator for Catch {
    type State = ();

    fn access(&self) -> Access {
        let moved = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: moved | Attribute::CREATION_TIME.set(), writes: moved, ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let Some([speed_point, latency_point]) = self.points else { return };
        let latency = (cx.points.get(latency_point).position[self.latency_field] + f32::EPSILON) / 1000.0;
        let from = cx.points.get(speed_point).position;
        let speed = match self.speed_field {
            Some(field) => from[field],
            None => ((from[2] * from[2] + from[1] * from[1]) + from[0] * from[0]).sqrt(),
        };
        let early = speed * 3.0;
        for i in 0..cx.particles.len() {
            let age = cx.time.current - cx.particles.float(Attribute::CREATION_TIME, i);
            let now = if latency != 0.0 {
                math::saturate(age / latency) * (speed - early) + early
            } else if age - latency >= 0.0 {
                speed
            } else {
                early
            };
            let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            let way = math::sub(cx.particles.vector(Attribute::POSITION, i), previous);
            let square = ((way[0] * way[0] + f32::EPSILON) + way[1] * way[1]) + way[2] * way[2];
            let root = cx.reciprocal.root(square);
            let unit = math::scale(way, (3.0 - (root * square) * root) * (root * 0.5));
            let moved = math::add(math::scale(unit, now * cx.time.dt), previous);
            cx.particles.set_vector(Attribute::POSITION, i, moved);
        }
    }
}
