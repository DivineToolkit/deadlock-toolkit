// Throws each new particle along its normal at a random speed.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_VelocityFromNormal", list: List::Initializers, engine: &[0x13DF10], notes: &[], build };

struct FromNormal {
    min: f32,
    max: f32,
    ignore_dt: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::initializer(FromNormal { min: b.float("m_fSpeedMin")?, max: b.float("m_fSpeedMax")?, ignore_dt: b.bool("m_bIgnoreDt")? }))
}

impl FromNormal {
    /// The way one frame takes a particle with this normal, from its draw.
    fn step(&self, normal: Vec3, draw: f32, seconds: f32) -> Vec3 {
        let speed = (self.max - self.min) * draw + self.min;
        let step = math::scale(normal, speed);
        if self.ignore_dt {
            step
        } else {
            math::scale(step, seconds)
        }
    }
}

impl Initializer for FromNormal {
    type State = ();

    fn access(&self) -> Access {
        let reads = Attribute::PREVIOUS_POSITION.set() | Attribute::NORMAL.set();
        Access { reads, writes: Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        for i in new {
            let normal = cx.particles.vector(Attribute::NORMAL, i);
            let step = self.step(normal, cx.random.query(), cx.time.previous_dt);
            let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::sub(previous, step));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OP: FromNormal = FromNormal { min: 10.0, max: 30.0, ignore_dt: false };

    // 13DFA0 to 13E000: the speed between the two, along the normal, for one frame.
    #[test]
    fn the_speed_goes_along_the_normal() {
        assert_eq!(OP.step([0.0, 0.0, 1.0], 0.0, 0.5), [0.0, 0.0, 5.0]);
        assert_eq!(OP.step([1.0, -2.0, 0.0], 0.5, 0.25), [5.0, -10.0, 0.0]);
    }

    // 13E008
    #[test]
    fn without_the_frame_the_speed_is_the_step() {
        assert_eq!(FromNormal { ignore_dt: true, ..OP }.step([1.0, 0.0, 0.0], 1.0, 0.5), [30.0, 0.0, 0.0]);
    }

    #[test]
    fn no_time_is_no_step() {
        assert_eq!(OP.step([1.0, 1.0, 1.0], 0.5, 0.0), [0.0; 3]);
    }
}
