// Turns each particle's velocity towards the mean of the step before, and its speed with it.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_VelocityMatchingForce",
    list: List::Operators,
    engine: &[0x1F3EB0, 0x1F3E00],
    notes: &[Note::Rounding("the game takes its square roots' inverses with the processor's approximate instruction")],
    build,
};

struct Matching {
    turn: f32,
    speed: f32,
    /// The point told of the mean velocity; none below 0.
    broadcast: Option<usize>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let near = b.float("m_flNeighborDistance")?;
    // From 0 up the game matches pairs of near particles instead.
    if near >= 0.0 {
        return Err(BuildError(Reason::Field { field: format!("m_flNeighborDistance = {near}") }));
    }
    Ok(Built::operator(Matching {
        turn: b.float("m_flDirScale")?,
        speed: b.float("m_flSpdScale")?,
        broadcast: usize::try_from(b.int("m_nCPBroadcast")?).ok(),
    }))
}

/// `v` at length 1, as the game refines its root; a zero stays zero.
fn unit(v: [f32; 3], r: Reciprocal) -> [f32; 3] {
    let square = ((v[0] * v[0] + f32::EPSILON) + v[1] * v[1]) + v[2] * v[2];
    let root = r.root(square);
    math::scale(v, (3.0 - (root * square) * root) * (root * 0.5))
}

impl Operator for Matching {
    /// The mean direction of the step before, and its mean speed.
    type State = ([f32; 3], f32);

    fn access(&self) -> Access {
        let moved = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: moved, writes: moved, ..Access::default() }
    }

    // A restart keeps the memory.
    fn restart(&self, _: &mut Self::State, _: &mut StepCx) {}

    // The strength is not asked.
    fn run(&self, state: &mut Self::State, cx: &mut StepCx, _strength: f32) {
        let (mean, mean_speed) = *state;
        let (dt, per) = (cx.time.dt, 1.0 / cx.time.dt);
        let count = cx.particles.len();
        let (mut ways, mut speeds) = ([0.0; 3], 0.0);
        for i in 0..count {
            let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            let way = math::scale(math::sub(cx.particles.vector(Attribute::POSITION, i), previous), per);
            ways = math::add(ways, way);
            let speed = ((way[1] * way[1] + way[2] * way[2]) + way[0] * way[0]).sqrt();
            speeds += speed;
            if mean == [0.0; 3] {
                continue;
            }
            let own = unit(way, cx.reciprocal);
            let turned = unit(math::add(math::scale(math::sub(mean, own), self.turn), own), cx.reciprocal);
            let matched = (mean_speed - speed) * self.speed + speed;
            let moved = math::scale(math::scale(turned, matched), dt);
            cx.particles.set_vector(Attribute::POSITION, i, math::add(moved, previous));
        }
        let speed = speeds / count as f32;
        *state = (unit(ways, cx.reciprocal), speed);
        if let Some(index) = self.broadcast {
            let (left, up) = math::basis(state.0);
            cx.set_point(index, ControlPoint { position: [speed; 3], forward: state.0, left, up });
        }
    }
}
