// Keeps particles between two distances of a place.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_ConstrainDistance", list: List::Constraints, engine: &[0xE8220, 0x1031D0], notes: &[], build };

struct ConstrainDistance {
    min: FloatValue,
    max: FloatValue,
    transform: AnyTransform,
    offset: VectorValue,
    global: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::constraint(ConstrainDistance {
        min: b.float_input("m_fMinDistance")?,
        max: b.float_input("m_fMaxDistance")?,
        transform: b.any_transform("m_nControlPointNumber")?,
        offset: b.vector_input("m_CenterOffset")?,
        global: b.bool("m_bGlobalCenter")?,
    }))
}

// Below 0 there is no greatest distance.
fn limit(max: f32) -> f32 {
    if max < 0.0 {
        f32::MAX
    } else {
        max
    }
}

/// Four neighbours at once, from the centre: `random` gives a direction to one that is in the middle.
fn kept(from: [Vec3; 4], [min, max]: [f32; 2], r: Reciprocal, random: impl FnOnce() -> [Vec3; 4]) -> [Vec3; 4] {
    let mut d = from;
    let mut squares = d.map(|[x, y, z]| z * z + (y * y + x * x));
    let near = squares.map(|s| s < min * min);
    let out: [bool; 4] = std::array::from_fn(|k| near[k] || max * max < squares[k]);
    if !out.contains(&true) {
        return d;
    }
    if min > 0.0 && squares.iter().any(|s| *s <= 0.0) {
        for ((d, square), random) in d.iter_mut().zip(&mut squares).zip(random()) {
            // The others of the four get their own x for y and z, as in the game (`103312`).
            *d = if *square <= 0.0 { random } else { [d[0]; 3] };
            *square = (d[0] * d[0] + d[1] * d[1]) + d[2] * d[2];
        }
    }
    std::array::from_fn(|k| {
        if !out[k] {
            return d[k];
        }
        let to = if min > 0.0 && near[k] { min } else { max };
        math::scale(d[k], r.refined_root(squares[k]) * to)
    })
}

impl Constraint for ConstrainDistance {
    type State = ();

    fn access(&self) -> Access {
        let position = Attribute::POSITION.set();
        Access { reads: position, writes: position, ..Access::default() }
    }

    fn enforce(&self, _: &mut (), cx: &mut StepCx) -> bool {
        let mut center = self.offset.collection(cx);
        if !self.global {
            let at = self.transform.now(cx);
            center = math::add(at.position, math::rotate(at.rotation, center));
        }
        let between = [self.min.collection(cx), limit(self.max.collection(cx))];
        let (mut moved, reciprocal) = (false, cx.reciprocal);
        for first in (0..cx.particles.lanes()).step_by(4) {
            let lanes: [usize; 4] = std::array::from_fn(|k| first + k);
            let before = lanes.map(|i| cx.particles.vector(Attribute::POSITION, i));
            let from = before.map(|p| math::sub(p, center));
            let random = || {
                let [x, y, z] = [(); 3].map(|()| cx.random.four().map(|r| r * (0.001 + 0.001) - 0.001));
                std::array::from_fn(|k| [x[k], y[k], z[k]])
            };
            let after = kept(from, between, reciprocal, random).map(|d| math::add(center, d));
            for ((i, before), after) in lanes.into_iter().zip(before).zip(after) {
                moved |= before != after;
                cx.particles.set_vector(Attribute::POSITION, i, after);
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(from: [Vec3; 4], between: [f32; 2]) -> [Vec3; 4] {
        kept(from, between, Reciprocal::Exact, || [[0.0, 0.001, 0.0]; 4])
    }

    #[test]
    fn only_those_out_of_the_shell_move() {
        let from = [[3.0, 0.0, 0.0], [0.0, 30.0, 0.0], [0.0, 0.0, -1.0], [5.0, 0.0, 0.0]];
        let to = run(from, [2.0, 10.0]);
        assert_eq!([to[0], to[3]], [from[0], from[3]]);
        assert!((to[1][1] - 10.0).abs() < 1e-5 && (to[2][2] + 2.0).abs() < 1e-5);
        // Without a least distance the middle is as good as any place.
        assert_eq!(run([[0.0; 3]; 4], [0.0, 10.0]), [[0.0; 3]; 4]);
        assert_eq!(run(from, [0.0, limit(-1.0)]), from);
    }

    #[test]
    fn one_in_the_middle_goes_anywhere_and_spoils_its_neighbours() {
        let [a, b, ..] = run([[0.0; 3], [3.0, 4.0, 0.0], [5.0; 3], [5.0; 3]], [2.0, 10.0]);
        assert!((a[1] - 2.0).abs() < 1e-6 && a[0] == 0.0);
        assert_eq!(b, [3.0; 3]);
    }
}
