// Takes a vector from its value at creation to a given one after the stop.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_LerpEndCapVector", list: List::Operators, engine: &[0x1D13D0, 0x1D1100], notes: &[], build };

struct Lerp {
    field: Attribute,
    goal: Vec3,
    time: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute_or("m_nFieldOutput", Attribute::POSITION)?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(Lerp { field, goal: b.vector_or("m_vecOutput", [0.0; 3])?, time: b.float_or("m_flLerpTime", 1.0)? }))
}

impl Lerp {
    /// The value `t` of the way from the one at creation; the strength shrinks or grows `t` again for every particle.
    fn step(&self, from: Vec3, t: &mut f32, strength: f32) -> Vec3 {
        *t *= strength;
        math::add(math::scale(math::sub(self.goal, from), *t), from)
    }
}

impl Operator for Lerp {
    /// When it first ran in an endcap.
    type State = Option<f32>;

    fn access(&self) -> Access {
        let field = self.field.set();
        Access { writes: field, initial: field, live: field, ..Access::default() }
    }

    /// The class has none, so after a restart it takes no values again.
    fn restart(&self, _: &mut Option<f32>, _: &mut StepCx) {}

    fn run(&self, start: &mut Option<f32>, cx: &mut StepCx, strength: f32) {
        if !cx.time.in_endcap {
            return;
        }
        let count = cx.particles.len();
        let start = *start.get_or_insert_with(|| {
            for i in 0..count {
                // Only the first number is taken; the other two stay those of creation.
                let mut from = cx.particles.initial_vector(self.field, i);
                from[0] = cx.particles.vector(self.field, i)[0];
                cx.particles.set_initial(self.field, i, Cell::Vector(from));
            }
            cx.time.current
        });
        let mut t = (cx.time.current - start) / (self.time + f32::EPSILON);
        if t > 1.0 {
            return;
        }
        for i in 0..count {
            let value = self.step(cx.particles.initial_vector(self.field, i), &mut t, strength);
            cx.particles.set_vector(self.field, i, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lerp() -> Lerp {
        Lerp { field: Attribute::POSITION, goal: [10.0, 20.0, 30.0], time: 1.0 }
    }

    // 1D15C0
    #[test]
    fn from_the_value_at_creation_towards_the_goal() {
        let mut t = 0.25;
        assert_eq!(lerp().step([2.0, 4.0, -2.0], &mut t, 1.0), [4.0, 8.0, 6.0]);
        assert_eq!(t, 0.25);
    }

    #[test]
    fn the_strength_compounds_from_particle_to_particle() {
        let (l, mut t) = (lerp(), 1.0);
        assert_eq!(l.step([0.0; 3], &mut t, 0.5), [5.0, 10.0, 15.0]);
        assert_eq!(l.step([0.0; 3], &mut t, 0.5), [2.5, 5.0, 7.5]);
    }

    #[test]
    fn the_ends_are_the_value_and_the_goal() {
        let from = [1.0, 2.0, 3.0];
        assert_eq!(lerp().step(from, &mut 0.0, 1.0), from);
        assert_eq!(lerp().step(from, &mut 1.0, 1.0), [10.0, 20.0, 30.0]);
    }
}
