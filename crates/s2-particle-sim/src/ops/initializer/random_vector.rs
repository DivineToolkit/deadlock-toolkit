// Gives each new particle a vector between two corners.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_RandomVector", list: List::Initializers, engine: &[0x1433C0, 0x1433A0, 0x123B00], notes: &[], build };

struct Between {
    min: Vec3,
    max: Vec3,
    field: Attribute,
    /// The seed of the evenly spread vectors, when they are asked for.
    evenly: Option<i32>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let min = b.vector("m_vecMin")?;
    let max = b.vector("m_vecMax")?;
    let (evenly, seed) = b.object("m_randomnessParameters", |o| Ok((o.bool("m_bDistributeEvenly")?, o.int("m_nSeed")?)))?;
    Ok(Built::initializer(Between { min, max, field, evenly: evenly.then_some(seed) }))
}

impl Between {
    fn at(&self, r: Vec3) -> Vec3 {
        std::array::from_fn(|k| (self.max[k] - self.min[k]) * r[k] + self.min[k])
    }

    fn set(&self, cx: &mut StepCx, new: Range<usize>) {
        for (number, i) in (cx.batch_number()..).zip(new) {
            let r = match self.evenly {
                Some(seed) => {
                    let seed = if seed < 0 { seed.wrapping_add(cx.random.seed()) } else { seed };
                    math::spread(seed.wrapping_add(number))
                }
                None => {
                    // The system's seed counts twice here.
                    let query = cx.random.reserve(3).wrapping_add(cx.random.seed());
                    std::array::from_fn(|k| cx.random.drawn(query.wrapping_add(k as i32)))
                }
            };
            cx.particles.set_vector(self.field, i, self.at(r));
        }
    }
}

impl Initializer for Between {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        self.set(cx, new);
    }

    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        self.set(cx, groups.start * 4..groups.end * 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn between(min: Vec3, max: Vec3) -> Between {
        Between { min, max, field: Attribute::NORMAL, evenly: None }
    }

    // 1801436A0: each part by its own number.
    #[test]
    fn each_part_has_its_own_number() {
        let v = between([-1.0, 0.0, 10.0], [1.0, 4.0, 20.0]).at([0.25, 0.5, 1.0]);
        assert_eq!(v, [-0.5, 2.0, 20.0]);
    }

    #[test]
    fn corners_may_be_crossed() {
        assert_eq!(between([4.0; 3], [2.0; 3]).at([0.5; 3]), [3.0; 3]);
    }

    // 1801434A0: the spread numbers are of the bases 2, 3 and 5.
    #[test]
    fn the_spread_vectors_follow_three_bases() {
        let v = between([0.0; 3], [1.0; 3]).at(math::spread(1));
        assert_eq!(v, [0.5, 0.33333334, 0.2]);
    }
}
