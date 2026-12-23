// Keeps the speed of every particle between two inputs by changing how far its last step went.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_MaxVelocity", list: List::Operators, engine: &[0x1FB730, 0x373E60], notes: &[], build };

struct Limit {
    max: FloatValue,
    min: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let min = b.float_input_or("m_flMinVelocity", 0.0)?;
    let max = b.float_input("m_flMaxVelocity")?;
    Ok(Built::operator(Limit { max, min }))
}

/// How much longer or shorter a step of this length gets. The lower bound wins when they cross.
fn factor(length: f32, min: f32, max: f32) -> f32 {
    let mut by = 1.0;
    if max < length {
        by = max / length;
    }
    if length < min {
        by = min / length;
    }
    by
}

/// The new place: the step from the one before, lengthened or shortened, mixed with the old place by the strength.
fn limited(position: Vec3, before: Vec3, step: Vec3, by: f32, strength: f32) -> Vec3 {
    let moved: Vec3 = std::array::from_fn(|k| by * step[k] + before[k]);
    if 1.0 > strength {
        std::array::from_fn(|k| moved[k] * strength + position[k] * (1.0 - strength))
    } else {
        moved
    }
}

impl Operator for Limit {
    type State = ();

    fn access(&self) -> Access {
        let places = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: places, writes: places, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let count = cx.particles.lanes();
        let dt = cx.time.dt;
        let min = self.min.reader(cx);
        let max = self.max.reader(cx);
        for first in (0..count).step_by(4) {
            let block: [usize; 4] = std::array::from_fn(|k| first + k);
            let position = block.map(|i| cx.particles.vector(Attribute::POSITION, i));
            let before = block.map(|i| cx.particles.vector(Attribute::PREVIOUS_POSITION, i));
            let most = block.map(|i| max.at(cx, i) * dt);
            let least = block.map(|i| min.at(cx, i));
            let mut step: [Vec3; 4] = std::array::from_fn(|k| math::sub(position[k], before[k]));
            let square = |d: Vec3| d[2] * d[2] + (d[1] * d[1] + d[0] * d[0]);
            let squares = step.map(square);
            // A particle that stands still and may not is sent a random way, in the whole block's third number too.
            if least.iter().any(|&m| 0.0 < m) && squares.iter().any(|&s| s <= 0.0) {
                let x = cx.random.four().map(|r| r * (0.1 - -0.1) + -0.1);
                let y = cx.random.four().map(|r| r * (0.1 - -0.1) + -0.1);
                for k in 0..4 {
                    if squares[k] <= 0.0 {
                        (step[k][0], step[k][1]) = (x[k], y[k]);
                    }
                    step[k][2] = (0.1 - step[k][0]) - step[k][1];
                }
            }
            for k in 0..4 {
                let by = factor(square(step[k]).sqrt(), least[k] * dt, most[k]);
                let to = limited(position[k], before[k], step[k], by, strength);
                cx.particles.set_vector(Attribute::POSITION, first + k, to);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1FBCDC to 1FBD08
    #[test]
    fn the_step_is_brought_between_the_bounds() {
        assert_eq!([factor(8.0, 0.0, 2.0), factor(1.0, 0.0, 2.0), factor(1.0, 4.0, 8.0)], [0.25, 1.0, 4.0]);
        assert_eq!(factor(3.0, 6.0, 1.5), 2.0);
    }

    // 1FB940 to 1FBB52
    #[test]
    fn the_strength_mixes_with_the_old_place() {
        let (position, before, step) = ([5.0, 0.0, 0.0], [1.0, 0.0, 0.0], [4.0, 0.0, 0.0]);
        assert_eq!(limited(position, before, step, 0.5, 1.0), [3.0, 0.0, 0.0]);
        assert_eq!(limited(position, before, step, 0.5, 0.25), [4.5, 0.0, 0.0]);
    }

    #[test]
    fn a_still_particle_without_a_least_speed_stays() {
        let still = [0.0; 3];
        assert_eq!(limited([2.0; 3], [2.0; 3], still, factor(0.0, 0.0, 5.0), 1.0), [2.0; 3]);
    }
}
