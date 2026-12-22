// Scales the radius over a particle's life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_InterpolateRadius",
    list: List::Operators,
    engine: &[0x1DB810, 0x1DB720],
    notes: &[Note::Rounding("the game divides by the lifetime with the processor's approximate reciprocal")],
    build,
};

struct InterpolateRadius {
    time: [f32; 2],
    scale: [f32; 2],
    curve: Curve,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Curve {
    Ease,
    Bias(f32),
    Constant(f32),
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let bias = b.float("m_flBias")?;
    let curve = if b.bool("m_bEaseInAndOut")? { Curve::Ease } else { curve(bias) };
    Ok(Built::operator(InterpolateRadius {
        time: [b.float("m_flStartTime")?, b.float("m_flEndTime")?],
        scale: [b.float("m_flStartScale")?, b.float("m_flEndScale")?],
        curve,
    }))
}

fn curve(bias: f32) -> Curve {
    match bias {
        0.0 => Curve::Bias(0.0),
        b if b <= 0.0 => Curve::Constant(0.0),
        b if b >= 1.0 => Curve::Constant(1.0),
        b => Curve::Bias(1.0 / b - 2.0),
    }
}

impl InterpolateRadius {
    /// The scale at `age`; `None` outside the time range.
    fn at(&self, age: f32, life: f32, dt: f32, r: Reciprocal) -> Option<f32> {
        let [start, end] = self.time;
        let per_life = r.of(life);
        let t = age * per_life;
        let step = per_life * dt;
        // One step longer than the range, so that the last value is reached.
        let last = step + if life * (end - start) <= dt { step + start } else { end };
        if !(0.0 < life && start <= t && t <= last) {
            return None;
        }
        // 1DB920
        let x = (t - start) * r.refined(end - start);
        let y = match self.curve {
            Curve::Ease => (x * x) * (x * -2.0 + 3.0),
            Curve::Bias(k) => x / ((1.0 - x) * k + 1.0),
            Curve::Constant(c) => c,
        };
        let [from, to] = self.scale;
        Some((y * (to - from) + from).min(from.max(to)).max(from.min(to)))
    }
}

impl Operator for InterpolateRadius {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(),
            writes: Attribute::RADIUS.set(),
            initial: Attribute::RADIUS.set(),
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        if self.time[0] >= self.time[1] {
            return;
        }
        for i in 0..cx.particles.lanes() {
            let life = cx.particles.float(Attribute::LIFETIME, i);
            if let Some(scale) = self.at(cx.age(i), life, cx.time.dt, cx.reciprocal) {
                let radius = scale * cx.particles.initial_float(Attribute::RADIUS, i);
                cx.particles.set_float(Attribute::RADIUS, i, radius);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(time: [f32; 2], scale: [f32; 2], curve: Curve) -> InterpolateRadius {
        InterpolateRadius { time, scale, curve }
    }

    // 1DB720
    #[test]
    fn bias_set_up() {
        assert_eq!([curve(0.5), curve(0.0), curve(0.25)], [Curve::Bias(0.0), Curve::Bias(0.0), Curve::Bias(2.0)]);
        assert_eq!([curve(-1.0), curve(1.0), curve(7.0)], [Curve::Constant(0.0), Curve::Constant(1.0), Curve::Constant(1.0)]);
        assert!(matches!(curve(0.75), Curve::Bias(k) if k.to_bits() == 0xBF2A_AAAA));
    }

    // 1DB920: the refinement moves the last bit of the true 1/0.7 too.
    #[test]
    fn the_range_is_divided_by_refined() {
        let r = Reciprocal::Exact;
        let scale = op([0.0, 0.7], [0.0, 1.0], Curve::Bias(0.0)).at(0.35, 1.0, 0.1, r);
        assert_eq!(scale, Some(0.35 * r.refined(0.7)));
        assert_ne!(r.refined(0.7), r.of(0.7));
    }

    // 1DB92D
    #[test]
    fn curves_over_life() {
        let r = Reciprocal::Exact;
        let line = op([0.0, 1.0], [2.0, 4.0], Curve::Bias(0.0));
        assert_eq!([line.at(0.0, 2.0, 0.1, r), line.at(1.0, 2.0, 0.1, r), line.at(2.0, 2.0, 0.1, r)], [Some(2.0), Some(3.0), Some(4.0)]);
        // Up to one step past the end the last value holds; later the radius is left alone.
        assert_eq!([line.at(2.05, 2.0, 0.1, r), line.at(2.2, 2.0, 0.1, r)], [Some(4.0), None]);
        assert_eq!(op([0.0, 1.0], [0.0, 1.0], Curve::Ease).at(0.25, 1.0, 0.1, r), Some(0.15625));
        assert_eq!(op([0.0, 1.0], [0.0, 1.0], Curve::Bias(2.0)).at(0.5, 1.0, 0.1, r), Some(0.25));
        assert_eq!(op([0.5, 1.0], [0.0, 1.0], Curve::Bias(0.0)).at(0.75, 1.0, 0.1, r), Some(0.5));
        assert_eq!(op([0.5, 1.0], [0.0, 1.0], Curve::Bias(0.0)).at(0.25, 1.0, 0.1, r), None);
        assert_eq!([line.at(0.0, 0.0, 0.1, r), line.at(0.1, -1.0, 0.1, r)], [None, None]);
    }

    #[test]
    fn a_range_shorter_than_a_step_reaches_one_step_further() {
        let short = op([0.5, 0.51], [0.0, 1.0], Curve::Bias(0.0));
        assert_eq!(short.at(0.69, 1.0, 0.1, Reciprocal::Exact), Some(1.0));
        assert_eq!(short.at(0.71, 1.0, 0.1, Reciprocal::Exact), None);
    }
}
