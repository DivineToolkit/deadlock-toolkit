// Sets one component of a control point from the distance between two others.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_DistanceBetweenCPsToCP", list: List::PreEmission, engine: &[0x285E30, 0x285DB0, 0x279700], notes: &[], build };

struct Set {
    start: usize,
    end: usize,
    out: usize,
    component: usize,
    once: bool,
    input: [f32; 2],
    output: [f32; 2],
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // A trace against the world shortens the distance.
    for field in ["m_bLOS", "m_nSetParent"] {
        let on = if field == "m_bLOS" { b.bool(field)? } else { b.choice(field)? != 0 };
        if on {
            return Err(BuildError(Reason::Field { field: field.to_owned() }));
        }
    }
    b.ignore(&["m_flMaxTraceLength", "m_flLOSScale", "m_CollisionGroupName", "m_nTraceSet"]);
    let point = |v: i32| v.clamp(0, 63) as usize;
    Ok(Built::operator(Set {
        start: point(b.int("m_nStartCP")?),
        end: point(b.int("m_nEndCP")?),
        out: point(b.int("m_nOutputCP")?),
        component: b.int("m_nOutputCPField")?.clamp(0, 2) as usize,
        once: b.bool("m_bSetOnce")?,
        input: [b.float("m_flInputMin")?, b.float("m_flInputMax")?],
        output: [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?],
    }))
}

impl Set {
    fn result(&self, a: Vec3, b: Vec3) -> f32 {
        let [x, y, z] = math::sub(a, b);
        let d = ((z * z + y * y) + x * x).sqrt();
        let ([min, max], [low, high]) = (self.input, self.output);
        if min == max {
            return if d - max < 0.0 { low } else { high };
        }
        // `clamp` would keep what is not a number.
        #[expect(clippy::manual_clamp, reason = "NaN goes low")]
        let part = ((d - min) / (max - min)).max(0.0).min(1.0);
        part * (high - low) + low
    }
}

impl Operator for Set {
    /// Whether it has run.
    type State = bool;

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, done: &mut bool, cx: &mut StepCx, _strength: f32) {
        if self.once && std::mem::replace(done, true) {
            return;
        }
        let v = self.result(cx.points.get(self.start).position, cx.points.get(self.end).position);
        cx.place_point_component(self.out, self.component, |_| v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(input: [f32; 2]) -> Set {
        Set { start: 0, end: 1, out: 2, component: 0, once: false, input, output: [10.0, 20.0] }
    }

    #[test]
    fn the_distance_is_mapped() {
        assert_eq!(set([0.0, 10.0]).result([1.0, 2.0, 2.0], [1.0, -1.0, -2.0]), 15.0);
    }

    // 180286230: held to the output range.
    #[test]
    fn the_ends_hold() {
        assert_eq!(set([1.0, 2.0]).result([0.0; 3], [0.0; 3]), 10.0);
        assert_eq!(set([1.0, 2.0]).result([9.0, 0.0, 0.0], [0.0; 3]), 20.0);
    }

    // A span of no length is a step.
    #[test]
    fn a_range_of_no_length_is_a_step() {
        assert_eq!(set([3.0, 3.0]).result([2.0, 0.0, 0.0], [0.0; 3]), 10.0);
        assert_eq!(set([3.0, 3.0]).result([3.0, 0.0, 0.0], [0.0; 3]), 20.0);
    }
}
