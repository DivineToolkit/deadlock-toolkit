// Carries particles along with a transform as it moves and turns, less as they age.
use s2_particle_sim::op::prelude::*;

use crate::point::Transform;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_PositionLock",
    list: List::Operators,
    engine: &[0x1DD520, 0x1DCFE0, 0x1DCE80],
    notes: &[Note::Rounding("the game divides by the lifetime and the end of the lock with the processor's approximate reciprocal")],
    build,
};

/// Rows of three rotation terms and a translation.
type Matrix = [[f32; 4]; 3];

struct PositionLock {
    transform: TransformValue,
    fade: Option<[Time; 2]>,
    range: f32,
    range_bias: FloatValue,
    scale: VectorValue,
    jump_squared: f32,
    previous_scale: f32,
    turns: bool,
    field: Attribute,
    previous_field: Attribute,
}

/// When the lock starts or ends to let go, as a part of the lifetime.
#[derive(Clone, Copy)]
struct Time {
    min: f32,
    max: f32,
    quarters: i32,
}

/// Where the transform was when the operator last moved anything.
#[derive(Clone, Copy)]
pub struct Seen {
    position: Vec3,
    matrix: Matrix,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let range_bias = b.float_input("m_flRangeBias")?;
    let scale = b.vector_input("m_vecScale")?;
    let transform = b.transform("m_TransformInput")?;
    let mut time = |min: &str, max: &str, exp: &str| -> Result<Time, BuildError> {
        let exponent = b.float(exp)?.clamp(-255.0, 255.0);
        Ok(Time { min: b.float(min)?, max: b.float(max)?, quarters: math::truncate(exponent * 4.0) })
    };
    let start = time("m_flStartTime_min", "m_flStartTime_max", "m_flStartTime_exp")?;
    let end = time("m_flEndTime_min", "m_flEndTime_max", "m_flEndTime_exp")?;
    let fade = (start.min < 1.0).then_some([start, end]);
    // The game draws these anew every step from a generator of the running thread.
    if fade.is_some() {
        b.expect("m_flStartTime_max", start.min == start.max);
        b.expect("m_flEndTime_max", end.min == end.max);
    }
    let range = b.float("m_flRange")?;
    let jump = b.float("m_flJumpThreshold")?;
    let previous_scale = b.float("m_flPrevPosScale")?;
    let turns = b.bool_or("m_bLockRot", false)?;
    let field = b.attribute("m_nFieldOutput")?;
    let previous_field = b.attribute("m_nFieldOutputPrev")?;
    for (name, a) in [("m_nFieldOutput", field), ("m_nFieldOutputPrev", previous_field)] {
        if a.kind() != AttributeKind::Vector && a != Attribute::UNUSED {
            return Err(BuildError(Reason::Field { field: format!("{name} = {a}") }));
        }
    }
    let lock = PositionLock { transform, fade, range, range_bias, scale, jump_squared: jump * jump, previous_scale, turns, field, previous_field };
    Ok(Built::operator(lock))
}

// `35480`
fn matrix(t: Transform) -> Matrix {
    let rows = math::to_rows(t.rotation);
    std::array::from_fn(|r| {
        let [x, y, z] = math::scale(rows[r], t.scale);
        [x, y, z, t.position[r]]
    })
}

/// What takes a point from where `before` had it to where `now` has it (`3656C0`, `364E20`).
fn between(now: &Matrix, before: &Matrix) -> Matrix {
    let square = (before[1][0] * before[1][0] + before[0][0] * before[0][0]) + before[2][0] * before[2][0];
    // The square of the scale is taken back out, unless it is near 1.
    let part = if (square - 1.0).abs() < 0.001 || square == 0.0 { 1.0 } else { 1.0 / square };
    let back: Matrix = std::array::from_fn(|r| {
        let row = [before[0][r], before[1][r], before[2][r]];
        let moved = -((before[2][3] * row[2] + before[1][3] * row[1]) + before[0][3] * row[0]);
        [row[0] * part, row[1] * part, row[2] * part, moved * part]
    });
    std::array::from_fn(|r| {
        let mut row: [f32; 4] = std::array::from_fn(|k| (now[r][2] * back[2][k] + now[r][1] * back[1][k]) + now[r][0] * back[0][k]);
        row[3] += now[r][3];
        row
    })
}

fn apply(m: &Matrix, p: Vec3) -> Vec3 {
    let [x, y, z] = *m;
    [x[3] + ((p[0] * x[0] + x[1] * p[1]) + x[2] * p[2]), y[3] + ((p[0] * y[0] + y[1] * p[1]) + y[2] * p[2]), z[3] + (z[2] * p[2] + (z[0] * p[0] + z[1] * p[1]))]
}

fn or_epsilon(v: f32) -> f32 {
    if v.abs() < f32::MIN_POSITIVE {
        f32::from_bits(v.to_bits() | f32::EPSILON.to_bits())
    } else {
        v
    }
}

/// The hold left over a particle's life: 1 before `start`, 0 past `end`.
fn hold(age: f32, life: f32, start: f32, end: f32, r: Reciprocal) -> f32 {
    let part = math::saturate(r.of(or_epsilon(life)) * age);
    1.0 - math::saturate((part - start) * r.of(or_epsilon(end - start)))
}

/// How much of the movement the distance from the transform takes away.
fn lost(distance: f32, range: f32, bias: f32) -> f32 {
    if bias <= 0.0 {
        return 0.0;
    }
    if bias >= 1.0 {
        return 1.0;
    }
    let near = (distance * (1.0 / range)).min(1.0);
    near / ((1.0 / bias - 2.0) * (1.0 - near) + 1.0)
}

/// What every particle of a step shares.
struct Step {
    /// Where the transform is now.
    now: Vec3,
    /// Its movement times the strength.
    shift: Vec3,
    scale: Vec3,
    bias: f32,
    strength: f32,
}

/// What one particle gets this step: a shift, or the part of the turn it follows.
struct Share {
    moved: Vec3,
    turned: f32,
}

impl PositionLock {
    /// `hold` is `None` when the lock lasts the whole life.
    fn share(&self, step: &Step, p: Vec3, age: f32, hold: Option<f32>) -> Share {
        let Step { now, shift, scale, bias, strength } = *step;
        let mut moved: Vec3 = std::array::from_fn(|k| age * shift[k]);
        // A fading lock is weighed and scaled before the distance is taken, a whole one after.
        if let Some(w) = hold {
            moved = std::array::from_fn(|k| moved[k] * w * scale[k]);
        }
        let mut turned = hold.unwrap_or(strength);
        if self.range != 0.0 {
            let d: Vec3 = std::array::from_fn(|k| (p[k] + moved[k]) - now[k]);
            let f = lost(((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt(), self.range, bias);
            turned = 1.0 - f * turned;
            moved = moved.map(|v| v * (1.0 - f));
        }
        if hold.is_none() {
            moved = math::mul(moved, scale);
        }
        Share { moved, turned: turned * age }
    }
}

impl Operator for PositionLock {
    type State = Option<Seen>;

    fn access(&self) -> Access {
        Access {
            reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set() | Attribute::ID.set(),
            writes: self.field.set() | self.previous_field.set(),
            ..Access::default()
        }
    }

    fn run(&self, state: &mut Option<Seen>, cx: &mut StepCx, strength: f32) {
        let point = self.transform.point();
        if point.is_some_and(|p| !cx.points.is_given(p)) {
            return;
        }
        let count = cx.particles.len();
        let time = cx.time;
        let now = self.transform.at(&cx.points, &time, time.current);
        let seen = *state.get_or_insert_with(|| {
            let before = matrix(self.transform.at(&cx.points, &time, time.current - time.dt));
            let placed = point.filter(|p| cx.points.was_placed(*p));
            Seen { position: placed.map_or(now.position, |p| cx.points.previous(p).position), matrix: before }
        });
        let current = matrix(now);
        let turn = between(&current, &seen.matrix);
        let delta = math::sub(now.position, seen.position);
        let squared = (delta[1] * delta[1] + delta[0] * delta[0]) + delta[2] * delta[2];
        let jumped = self.jump_squared != 0.0 && squared > self.jump_squared;
        let step =
            Step { now: now.position, shift: math::scale(delta, strength), scale: self.scale.collection(cx), bias: self.range_bias.collection(cx), strength };
        let previous = (self.previous_scale != 0.0 && self.previous_field != Attribute::UNUSED).then_some(self.previous_field);
        for first in (0..count).step_by(4) {
            let group = first..count.min(first + 4);
            let mut holds = [0.0; 4];
            if let Some(times) = &self.fade {
                for (w, i) in holds.iter_mut().zip(group.clone()) {
                    // A stand-in: it changes each step, as the game's does, and repeats from run to run.
                    let step = (time.current.to_bits().wrapping_mul(0x9E37_79B1) >> 20) as i32;
                    let key = cx.particles.int(Attribute::ID, i).wrapping_add(cx.random.seed()).wrapping_add(cx.random.salt()).wrapping_add(step);
                    let [start, end] = std::array::from_fn(|k| {
                        let t = times[k];
                        math::quarter_power(cx.random.at(key.wrapping_add(k as i32 * 2048)), t.quarters, cx.reciprocal) * (t.max - t.min) + t.min
                    });
                    // A jump carries every particle along whole.
                    *w = if jumped { 1.0 } else { hold(cx.age(i), cx.particles.float(Attribute::LIFETIME, i), start, end, cx.reciprocal) };
                }
                // With no hold left in a group of four the whole group stays.
                if !holds.iter().any(|w| *w > 0.0) {
                    continue;
                }
            }
            for (w, i) in holds.into_iter().zip(group) {
                let age = cx.age(i).min(time.dt) * (1.0 / time.dt);
                let p = cx.particles.vector(self.field, i);
                let share = self.share(&step, p, age, self.fade.map(|_| w));
                let targets = [(Some(self.field), 1.0), (previous, self.previous_scale)];
                for (field, part) in targets {
                    let Some(field) = field else { continue };
                    let q = cx.particles.vector(field, i);
                    let out: Vec3 = if self.turns {
                        let to = apply(&turn, q);
                        std::array::from_fn(|k| (to[k] - q[k]) * share.turned * part * step.scale[k] + q[k])
                    } else {
                        std::array::from_fn(|k| share.moved[k] * part + q[k])
                    };
                    cx.particles.set_vector(field, i, out);
                }
            }
        }
        *state = Some(Seen { position: now.position, matrix: current });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock(range: f32) -> PositionLock {
        PositionLock {
            transform: TransformValue::Identity,
            fade: None,
            range,
            range_bias: 0.5.into(),
            scale: [1.0; 3].into(),
            jump_squared: 0.0,
            previous_scale: 1.0,
            turns: false,
            field: Attribute::POSITION,
            previous_field: Attribute::PREVIOUS_POSITION,
        }
    }

    const STEP: Vec3 = [8.0, 0.0, 0.0];
    const SCALE: Vec3 = [2.0, 1.0, 1.0];

    fn share(range: f32, hold: Option<f32>, bias: f32) -> ([f32; 3], f32) {
        let step = Step { now: [8.0, 0.0, 0.0], shift: STEP, scale: SCALE, bias, strength: 0.5 };
        let s = lock(range).share(&step, [0.0; 3], 0.5, hold);
        (s.moved, s.turned)
    }

    // 1DD520
    #[test]
    fn a_new_particle_gets_the_part_of_the_step_it_lived() {
        assert_eq!(share(0.0, None, 0.5), ([8.0, 0.0, 0.0], 0.25));
        assert_eq!(share(0.0, Some(0.5), 0.5), ([4.0, 0.0, 0.0], 0.25));
    }

    #[test]
    fn the_range_measures_a_fading_lock_scaled_and_a_whole_one_unscaled() {
        // Unscaled the particle would be at 4, scaled at 8; the transform is at 8, the range 8.
        assert_eq!(share(8.0, None, 0.5), ([4.0, 0.0, 0.0], (1.0 - 0.5 * 0.5) * 0.5));
        assert_eq!(share(8.0, Some(1.0), 0.5), ([8.0, 0.0, 0.0], 0.5));
    }

    #[test]
    fn the_bias_bends_how_distance_takes_the_lock_away() {
        assert_eq!([0.0, 0.25, 0.5, 1.0].map(|bias| lost(4.0, 8.0, bias)), [0.0, 0.25, 0.5, 1.0]);
        assert_eq!(lost(100.0, 8.0, 0.25), 1.0);
    }

    #[test]
    fn the_hold_runs_out_between_start_and_end() {
        let at = |age| hold(age, 2.0, 0.25, 0.75, Reciprocal::Exact);
        assert_eq!([0.0, 0.5, 1.0, 1.5, 3.0].map(at), [1.0, 1.0, 0.5, 0.0, 0.0]);
        assert_eq!(hold(1.0, 2.0, 0.5, 0.5, Reciprocal::Exact), 1.0);
        assert_eq!(hold(1.5, 2.0, 0.5, 0.5, Reciprocal::Exact), 0.0);
    }

    #[test]
    fn a_quarter_turn_about_a_moved_point() {
        let before: Matrix = [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let now: Matrix = [[0.0, -1.0, 0.0, 5.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        // One ahead of the old place is one to the left of the new.
        assert_eq!(apply(&between(&now, &before), [2.0, 0.0, 3.0]), [5.0, 1.0, 3.0]);
    }
}
