// Pulls particles towards a control point, less the further they are.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_AttractToControlPoint", list: List::Forces, engine: &[0x111AF0, 0x374410], notes: &[], build };

struct Attract {
    /// How hard each axis pulls, turned with the transform when it has an orientation.
    component_scale: Vec3,
    amount: FloatValue,
    amount_min: FloatValue,
    min_distance: FloatValue,
    apply_min: bool,
    /// The power of the distance, in quarters.
    quarters: i32,
    transform: TransformValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let component_scale = b.vector("m_vecComponentScale")?;
    let amount = b.float_input("m_fForceAmount")?;
    let amount_min = b.float_input_or("m_fForceAmountMin", 0.0)?;
    let transform = b.transform("m_TransformInput")?;
    let min_distance = b.float_input_or("m_fMinimumDistance", 0.0)?;
    let apply_min = b.bool_or("m_bApplyMinForce", false)?;
    let falloff = b.float("m_fFalloffPower")?.clamp(-255.0, 255.0);
    let quarters = math::truncate(falloff * -4.0);
    Ok(Built::force(Attract { component_scale, amount, amount_min, min_distance, apply_min, quarters, transform }))
}

/// The pull on a particle `d` away from the point. Closer than the least distance it counts as 1 away.
fn pull(d: Vec3, amount: f32, min_distance: f32, quarters: i32, reciprocal: Reciprocal) -> Vec3 {
    let length = ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt();
    let length = if length < min_distance { 1.0 } else { length };
    if f32::EPSILON >= length {
        return [0.0; 3];
    }
    // The processor's approximate 1/x with one step of refinement.
    let r = reciprocal.of(length);
    let per_length = (r + r) - (r * r) * length;
    let k = per_length * amount;
    let power = math::quarter_power(length, quarters, reciprocal);
    d.map(|c| (c * k) * power)
}

impl Force for Attract {
    type State = ();

    fn access(&self) -> Access {
        let reads = Attribute::POSITION.set() | Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set();
        Access { reads, writes: Attribute::POSITION.set(), ..Access::default() }
    }

    fn add(&self, _: &mut (), cx: &mut StepCx, strength: f32, total: &mut [Vec3]) {
        let amount = self.amount.reader(cx);
        let amount_min = self.amount_min.reader(cx);
        let min_distance = self.min_distance.reader(cx);
        let at = self.transform.at(&cx.points, &cx.time, cx.time.current);
        let scale = math::scale(math::rotate(at.rotation, self.component_scale), strength);
        for (i, total) in total.iter_mut().enumerate() {
            let mut force = amount.at(cx, i);
            if self.apply_min {
                let least = amount_min.at(cx, i);
                force = if force > least { force } else { least };
            }
            let d = math::sub(cx.particles.vector(Attribute::POSITION, i), at.position);
            let f = pull(d, force, min_distance.at(cx, i), self.quarters, cx.reciprocal);
            *total = math::sub(*total, math::mul(f, scale));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(d: Vec3, amount: f32, min_distance: f32, quarters: i32) -> Vec3 {
        pull(d, amount, min_distance, quarters, Reciprocal::Exact)
    }

    fn close(a: Vec3, b: Vec3) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6), "{a:?} {b:?}");
    }

    // 111E2D to 111F19: the direction, the amount and the distance to the minus falloff.
    #[test]
    fn the_pull_falls_with_the_distance() {
        close(of([3.0, 0.0, 4.0], 10.0, 0.0, 0), [6.0, 0.0, 8.0]);
        close(of([3.0, 0.0, 4.0], 10.0, 0.0, -8), [0.24, 0.0, 0.32]);
        close(of([3.0, 0.0, 4.0], 10.0, 0.0, -2), [6.0 / 5.0_f32.sqrt(), 0.0, 8.0 / 5.0_f32.sqrt()]);
        close(of([0.0, -2.0, 0.0], 3.0, 0.0, 4), [0.0, -6.0, 0.0]);
    }

    // 111E55: inside the least distance the offset itself is scaled, as if the distance were 1.
    #[test]
    fn close_in_the_distance_counts_as_one() {
        close(of([0.3, 0.0, 0.4], 10.0, 2.0, -8), [3.0, 0.0, 4.0]);
        close(of([3.0, 0.0, 4.0], 10.0, 5.0, -8), [0.24, 0.0, 0.32]);
    }

    // 111EE1
    #[test]
    fn at_the_point_there_is_no_pull() {
        assert_eq!(of([0.0; 3], 10.0, 0.0, -8), [0.0; 3]);
        assert_eq!(of([1e-8, 0.0, 0.0], 10.0, 0.0, -8), [0.0; 3]);
    }
}
