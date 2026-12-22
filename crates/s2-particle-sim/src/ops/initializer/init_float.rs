// Sets one number of each new particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_InitFloat", list: List::Initializers, engine: &[0x16FD70, 0x16FC70], notes: &[], build };

struct InitFloat {
    value: FloatValue,
    strength: FloatValue,
    field: Attribute,
    method: Method,
    scale: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Method {
    Replace,
    Multiply,
    Add,
    Ramp,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let value = b.float_input("m_InputValue")?;
    let strength = b.float_input("m_InputStrength")?;
    let field = b.attribute("m_nOutputField")?;
    if field.kind() == AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nOutputField = {field}") }));
    }
    let method = match b.choice("m_nSetMethod")? {
        1 | 4 => Method::Multiply,
        2 | 5 => Method::Add,
        3 => Method::Ramp,
        _ => Method::Replace,
    };
    let scale = if field.is_angle() && method != Method::Multiply { 0.017453292 } else { 1.0 };
    Ok(Built::initializer(InitFloat { value, strength, field, method, scale }))
}

impl InitFloat {
    fn result(&self, v: f32, s: f32, cur: f32, dt: f32) -> f32 {
        let to = match self.method {
            Method::Replace => v * self.scale,
            Method::Multiply => (v * cur) * self.scale,
            Method::Add => v * self.scale + cur,
            Method::Ramp => (v * dt) * self.scale + cur,
        };
        (to - cur) * s + cur
    }
}

impl Initializer for InitFloat {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let mut value = self.value.reader(&mut cx.random, new.start);
        let mut strength = self.strength.reader(&mut cx.random, new.start);
        for i in new {
            let v = value.at(&mut cx.random, &cx.particles, i);
            let s = strength.at(&mut cx.random, &cx.particles, i);
            let out = self.result(v, s, cx.particles.float(self.field, i), cx.time.dt);
            let cell = if self.field.kind() == AttributeKind::Int { Cell::Int(truncate(out)) } else { Cell::Float(out) };
            cx.particles.set(self.field, i, cell);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(field: Attribute, method: Method, scale: f32) -> f32 {
        let f = InitFloat { value: FloatValue::Literal(90.0), strength: FloatValue::Literal(0.5), field, method, scale };
        f.result(90.0, 0.5, 10.0, 0.25)
    }

    // 170BB0, 17126A, 170EDC, 1707F9
    #[test]
    fn each_method() {
        assert_eq!(run(Attribute::RADIUS, Method::Replace, 1.0), 50.0);
        assert_eq!(run(Attribute::RADIUS, Method::Multiply, 1.0), 455.0);
        assert_eq!(run(Attribute::RADIUS, Method::Add, 1.0), 55.0);
        assert_eq!(run(Attribute::RADIUS, Method::Ramp, 1.0), 21.25);
        assert_eq!(run(Attribute::ROTATION, Method::Replace, 0.5), 27.5);
    }

    // The lifetime of the worked example: the detour over the default moves the last bit.
    #[test]
    fn replacing_goes_through_the_default() {
        let f =
            InitFloat { value: FloatValue::Literal(0.0), strength: FloatValue::Literal(1.0), field: Attribute::LIFETIME, method: Method::Replace, scale: 1.0 };
        assert_eq!(f.result(f32::from_bits(0x3E08_9997), 1.0, 1.0, 0.0).to_bits(), 0x3E08_9998);
    }
}
