// Removes particles outside, or inside, a ball round a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_DistanceCull",
    list: List::Operators,
    engine: &[0x1F1CD0, 0x1F1CB0, 0x374480],
    notes: &[Note::Unproven("the box leaves out the models a renderer draws")],
    build,
};

struct Cull {
    point: usize,
    offset: Vec3,
    distance: FloatValue,
    inside: bool,
    field: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Cull {
        point: b.int("m_nControlPoint")?.clamp(0, 63) as usize,
        offset: b.vector("m_vecPointOffset")?,
        distance: b.float_input("m_flDistance")?,
        inside: b.bool("m_bCullInside")?,
        field: b.attribute("m_nAttribute")?,
    }))
}

/// Whether the ball reaches the box (`374480`).
fn touches(at: Vec3, radius: f32, [min, max]: [Vec3; 2]) -> bool {
    let apart = (0..3).fold(0.0, |sum, k| {
        let past = if min[k] > at[k] {
            at[k] - min[k]
        } else if at[k] > max[k] {
            max[k] - at[k]
        } else {
            0.0
        };
        sum + past * past
    });
    (radius * radius).max(f32::MIN_POSITIVE) > apart
}

impl Operator for Cull {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.field.set(), bounds: true, ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let radius = self.distance.collection(cx);
        let point = cx.points.get(self.point).position;
        // The engine first asks the box, where there is one.
        let around = cx.bounds();
        if around[0][0] <= around[1][0] && touches(point, radius, around) != self.inside {
            return;
        }
        let centre = math::add(point, self.offset);
        let tells = cx.answers(Events::CULLED);
        for i in 0..cx.particles.len() {
            let way = math::sub(cx.particles.vector(self.field, i), centre);
            let square = (way[1] * way[1] + way[0] * way[0]) + way[2] * way[2];
            if if self.inside { square < radius * radius } else { radius * radius < square } {
                if tells {
                    cx.raise(Events::CULLED, i);
                }
                cx.kill(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: [Vec3; 2] = [[0.0; 3], [2.0; 3]];

    #[test]
    fn a_ball_reaches_the_box_from_beside_a_corner_only_past_it() {
        // 3, 4 and 0 from the corner, so 5 away.
        assert!(!touches([-3.0, -4.0, 1.0], 5.0, BOX));
        assert!(touches([-3.0, -4.0, 1.0], 5.01, BOX));
    }

    #[test]
    fn a_ball_in_the_box_reaches_it_with_no_radius() {
        assert!(touches([1.0; 3], 0.0, BOX));
    }
}
