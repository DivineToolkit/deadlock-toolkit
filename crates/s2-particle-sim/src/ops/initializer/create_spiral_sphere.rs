// Places new particles on a spiral that runs from the top of a sphere to its bottom and throws them outwards.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_CreateSpiralSphere",
    list: List::Initializers,
    engine: &[0x126CD0, 0x126CC0, 0x369280, 0x3730D0],
    notes: &[Note::Rounding("the sine and cosine come from another maths library than the game's")],
    build,
};

struct Spiral {
    radius: FloatValue,
    speed: [FloatValue; 2],
    density: FloatValue,
    transform: TransformValue,
    /// Whether the number of places on the sphere grows with the particles of a batch.
    by_count: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let radius = b.float_input("m_flInitialRadius")?;
    let speed = [b.float_input("m_flInitialSpeedMin")?, b.float_input("m_flInitialSpeedMax")?];
    let density = b.float_input("m_flDensity")?;
    let transform = b.transform("m_TransformInput")?;
    let by_count = b.bool("m_bUseParticleCount")?;
    Ok(Built::initializer(Spiral { radius, speed, density, transform, by_count }))
}

/// Where on the spiral the next particle goes.
#[derive(Clone, Default, Debug, PartialEq)]
struct Progress {
    placed: i32,
    turn: f32,
    height: f32,
}

/// The turn from one place to the next, the golden angle.
fn golden() -> f32 {
    (3.0 - 5.0_f32.sqrt()) * std::f32::consts::PI
}

/// The next place on a sphere of radius 1 that `places` particles fill.
fn next(p: &mut Progress, places: f32) -> Vec3 {
    let step = 2.0 / if 1.0 > places { 1.0 } else { places };
    if p.placed as f32 > places || p.placed == 0 {
        *p = Progress { placed: 0, turn: 0.0, height: 1.0 - step * 0.5 };
    }
    let left = 1.0 - p.height * p.height;
    let ring = if 0.0 > left { 0.0 } else { left }.sqrt();
    let at = [p.turn.cos() * ring, p.turn.sin() * ring, p.height];
    p.height -= step;
    p.turn += golden();
    p.placed = p.placed.wrapping_add(1);
    at
}

impl Initializer for Spiral {
    type State = Progress;

    fn access(&self) -> Access {
        Access { reads: Attribute::CREATION_TIME.set(), writes: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    fn run(&self, progress: &mut Progress, cx: &mut StepCx, new: Range<usize>) {
        let radius = self.radius.reader(cx);
        let [min, max] = self.speed.each_ref().map(|v| v.reader(cx));
        let density = self.density.reader(cx);
        let by = if self.by_count { new.len() as f32 } else { 1.0 };
        let time = cx.time;
        let throws = cx.is_pending(Attribute::PREVIOUS_POSITION);
        for i in new {
            let radius = radius.at(cx, i);
            let (min, max) = (min.at(cx, i), max.at(cx, i));
            let places = density.at(cx, i) * by;
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let frame = self.transform.at(&cx.points, &time, born);
            let [x, y, z] = math::scale(next(progress, places), radius);
            let rows = math::to_rows(frame.rotation).map(|r| math::scale(r, frame.scale));
            let position: Vec3 = std::array::from_fn(|k| (x * rows[k][0] + z * rows[k][2]) + (y * rows[k][1] + frame.position[k]));
            cx.particles.set_vector(Attribute::POSITION, i, position);
            let outwards = math::unit(math::sub(position, frame.position));
            let speed = ((max - min) * cx.random.query() + min) * time.previous_dt;
            if throws {
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::sub(position, math::scale(outwards, speed)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    // 127966 to 127991: the first height is half a step under the top.
    #[test]
    fn four_places_fill_the_sphere_from_the_top() {
        let mut p = Progress::default();
        let first = next(&mut p, 4.0);
        assert!(near(first, [0.4375_f32.sqrt(), 0.0, 0.75]), "{first:?}");
        let second = next(&mut p, 4.0);
        let ring = 0.9375_f32.sqrt();
        assert!(near(second, [golden().cos() * ring, golden().sin() * ring, 0.25]), "{second:?}");
    }

    // 12796D: one more than the places is still taken before it starts again.
    #[test]
    fn a_full_sphere_starts_again() {
        let mut p = Progress::default();
        let heights = [(); 6].map(|()| next(&mut p, 2.0)[2]);
        assert_eq!(heights, [0.5, -0.5, -1.5, 0.5, -0.5, -1.5]);
    }

    // 127961: fewer than one place counts as one.
    #[test]
    fn less_than_one_place_is_the_equator() {
        let mut p = Progress::default();
        assert_eq!(next(&mut p, 0.0), [1.0, 0.0, 0.0]);
        assert_eq!(next(&mut p, 0.0), [1.0, 0.0, 0.0]);
    }
}
