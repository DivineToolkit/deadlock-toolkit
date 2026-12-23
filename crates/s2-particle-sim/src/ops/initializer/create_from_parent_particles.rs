// Puts each new particle on a particle of the parent system.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_CreateFromParentParticles", list: List::Initializers, engine: &[0x153040], notes: &[], build };

struct FromParent {
    velocity_scale: f32,
    increment: f32,
    random: bool,
    seed: i32,
    sub_frame: bool,
    rope: bool,
    /// From behavior version 9 on the parent particle of each is kept.
    keep: bool,
}

/// Where in the parent the next particle goes, and the draws made with a seed of its own.
#[derive(Debug, Clone, Default)]
struct Cursor {
    at: f32,
    draws: i32,
}

/// The number of the engine's rope segment attribute.
const ROPE_SEGMENT_ID: i64 = 47;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let keep = b.definition().behavior_version >= 9;
    Ok(Built::initializer(FromParent {
        velocity_scale: b.float("m_flVelocityScale")?,
        increment: b.float("m_flIncrement")?,
        random: b.bool("m_bRandomDistribution")?,
        seed: b.int("m_nRandomSeed")?,
        sub_frame: b.bool("m_bSubFrame")?,
        rope: b.bool("m_bSetRopeSegmentID")?,
        keep,
    }))
}

/// Blocks of four are found by dividing towards 0, so below 0 the places come out turned round. `None` before the first:
/// the engine reads memory that is not the particles' there, here it is 0.
fn place(i: i32) -> Option<usize> {
    usize::try_from(i / 4 * 4 + (i & 3)).ok()
}

fn read(parent: &Parent, a: Attribute, i: i32) -> Vec3 {
    place(i).map_or([0.0; 3], |i| parent.particles().vector(a, i))
}

impl FromParent {
    /// The next place to go to, for a parent whose last particle is `last`.
    fn choose(&self, cx: &mut StepCx, state: &mut Cursor, last: i32, between: bool) {
        if !self.random {
            if state.at > last as f32 {
                state.at = 0.0;
            }
            return;
        }
        let draw = if self.seed == 0 {
            cx.random.query()
        } else {
            let index = cx.random.seed().wrapping_add(state.draws).wrapping_add(self.seed);
            state.draws = state.draws.wrapping_add(1);
            cx.random.at(index)
        };
        state.at = if between { last as f32 * draw } else { math::truncate(last.wrapping_add(1) as f32 * draw) as f32 };
    }

    /// How far into the parent's last step a particle born at `born` is.
    fn share(&self, time: &Time, born: f32) -> f32 {
        if !self.sub_frame {
            return 1.0;
        }
        let (now, before) = (time.current, time.current - time.dt);
        if before == now {
            return if born - now >= 0.0 { 1.0 } else { 0.0 };
        }
        math::saturate((born - before) / (now - before))
    }
}

impl Initializer for FromParent {
    type State = Cursor;

    fn access(&self) -> Access {
        let mut writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::LIFETIME.set();
        writes |= Attribute::PARENT_INDEX.set() | Attribute::PARENT_ID.set();
        if let Some(rope) = Attribute::new(ROPE_SEGMENT_ID).filter(|_| self.rope) {
            writes |= rope.set();
        }
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    // The class has no slot 21.
    fn restart(&self, _: &mut Cursor, _: &mut StepCx) {}

    fn run(&self, state: &mut Cursor, cx: &mut StepCx, new: Range<usize>) {
        let count = cx.parent().map(|p| p.particles().len());
        let Some(last) = count.and_then(|n| n.checked_sub(1)) else {
            for i in new {
                // A parent without particles gives nothing to live for.
                if count.is_some() {
                    cx.particles.set_float(Attribute::LIFETIME, i, 0.0);
                }
                cx.particles.set_vector(Attribute::POSITION, i, [0.0; 3]);
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, [0.0; 3]);
            }
            return;
        };
        let last = i32::try_from(last).unwrap_or(i32::MAX);
        let between = self.increment - self.increment.floor() != 0.0;
        for i in new {
            self.choose(cx, state, last, between);
            let f = self.share(&cx.time, cx.particles.float(Attribute::CREATION_TIME, i));
            let Some(parent) = cx.parent() else { return };
            let whole = math::truncate(state.at.floor());
            let mut now = read(parent, Attribute::POSITION, whole);
            let mut before = read(parent, Attribute::PREVIOUS_POSITION, whole);
            if between {
                let next = math::truncate((last as f32).min(state.at.ceil()));
                let t = state.at - state.at.floor();
                let toward = |from: Vec3, to: Vec3| std::array::from_fn(|k| (to[k] - from[k]) * t + from[k]);
                now = toward(now, read(parent, Attribute::POSITION, next));
                before = toward(before, read(parent, Attribute::PREVIOUS_POSITION, next));
            }
            let id = place(whole).map_or(0, |i| parent.particles().int(Attribute::ID, i));
            let position: Vec3 = std::array::from_fn(|k| (now[k] - before[k]) * f + before[k]);
            let previous = std::array::from_fn(|k| (before[k] - position[k]) * self.velocity_scale + position[k]);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, previous);
            cx.particles.set_vector(Attribute::POSITION, i, position);
            if self.keep {
                cx.particles.set(Attribute::PARENT_ID, i, Cell::Int(id));
                cx.particles.set(Attribute::PARENT_INDEX, i, Cell::Int(whole));
                if let Some(rope) = Attribute::new(ROPE_SEGMENT_ID).filter(|_| self.rope) {
                    cx.particles.set(rope, i, Cell::Int(id));
                }
            }
            state.at += self.increment;
        }
    }
}
