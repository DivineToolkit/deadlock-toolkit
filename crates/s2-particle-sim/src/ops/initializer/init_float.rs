// Sets one number of each new particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_InitFloat", list: List::Initializers, engine: &[0x16FD70, 0x171790, 0x16FC70], notes: &[], build };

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

    // `171790`
    fn result_in_group(&self, v: f32, s: f32, cur: f32, dt: f32) -> f32 {
        let to = match self.method {
            Method::Multiply => (self.scale * v) * cur,
            Method::Ramp => (self.scale * v) * dt + cur,
            _ => return self.result(v, s, cur, dt),
        };
        (to - cur) * s + cur
    }

    fn set(&self, cx: &mut StepCx, i: usize, whole: fn(f32) -> i32, result: impl Fn(f32, f32) -> f32) {
        let whole_number = self.field.kind() == AttributeKind::Int;
        // The engine takes a whole number's bits for a float here.
        let cur = if whole_number { f32::from_bits(cx.particles.int(self.field, i) as u32) } else { cx.particles.float(self.field, i) };
        let out = result(cur, cx.time.dt);
        cx.particles.set(self.field, i, if whole_number { Cell::Int(whole(out)) } else { Cell::Float(out) });
    }
}

impl Initializer for InitFloat {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let value = self.value.reader(cx, new.clone());
        let strength = self.strength.reader(cx, new.clone());
        for i in new {
            let v = value.at(cx, i);
            let s = strength.at(cx, i);
            self.set(cx, i, truncate, |cur, dt| self.result(v, s, cur, dt));
        }
    }

    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        // Set up to the last particle, past the groups.
        let [value, strength] = [&self.value, &self.strength].map(|v| v.reader(cx, groups.start * 4..usize::MAX));
        for i in groups.start * 4..groups.end * 4 {
            let v = value.at(cx, i);
            let s = strength.at(cx, i);
            self.set(cx, i, round, |cur, dt| self.result_in_group(v, s, cur, dt));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(field: Attribute, method: Method, scale: f32) -> f32 {
        let f = InitFloat { value: 90.0.into(), strength: 0.5.into(), field, method, scale };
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
        let f = InitFloat { value: 0.0.into(), strength: 1.0.into(), field: Attribute::LIFETIME, method: Method::Replace, scale: 1.0 };
        assert_eq!(f.result(f32::from_bits(0x3E08_9997), 1.0, 1.0, 0.0).to_bits(), 0x3E08_9998);
    }
}
