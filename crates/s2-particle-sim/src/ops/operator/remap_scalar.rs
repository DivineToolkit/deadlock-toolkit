// Maps one number of every particle onto another.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapScalar", list: List::Operators, engine: &[0x1CD4E0, 0x1C9230, 0x1C9640], notes: &[], build };

struct Remap {
    from: Attribute,
    to: Attribute,
    input: [f32; 2],
    output: [f32; 2],
    /// One particle at a time, by another formula.
    old: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let [from, to] = ["m_nFieldInput", "m_nFieldOutput"].map(|field| (field, b.attribute(field)));
    let [from, to] = [from, to].map(|(field, a)| match a {
        Ok(a) if a.kind() != AttributeKind::Float => Err(BuildError(Reason::Field { field: format!("{field} = {a}") })),
        a => a,
    });
    let (from, to) = (from?, to?);
    let input = [b.float("m_flInputMin")?, b.float("m_flInputMax")?];
    let mut output = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    // An alpha is given nothing outside 0 to 1.
    if to == Attribute::ALPHA || to == Attribute::ALPHA2 {
        output = output.map(math::saturate);
    }
    Ok(Built::operator(Remap { from, to, input, output, old: b.bool("m_bOldCode")? }))
}

impl Remap {
    fn unheld(&self, value: f32) -> f32 {
        let ([min, max], [low, high]) = (self.input, self.output);
        if min == max {
            return if value - max < 0.0 { low } else { high };
        }
        math::saturate((value - min) / (max - min)) * (high - low) + low
    }

    /// The input is held between its bounds first; what is no number goes through.
    fn held(&self, value: f32) -> f32 {
        let ([min, max], [low, high]) = (self.input, self.output);
        let held = if max < value { max } else { value };
        let held = if min > held { min } else { held };
        if min == max {
            return if held - max >= 0.0 { high } else { low };
        }
        ((high - low) * (held - min)) / (max - min) + low
    }

    fn blend(&self, value: f32, current: f32, strength: f32) -> f32 {
        if self.old {
            (self.unheld(value) - current) * strength + current
        } else if strength >= 1.0 {
            self.held(value)
        } else {
            self.held(value) * strength + current * (1.0 - strength)
        }
    }
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.from.set(), writes: self.to.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let count = if self.old { cx.particles.len() } else { cx.particles.lanes() };
        for i in 0..count {
            let v = self.blend(cx.particles.float(self.from, i), cx.particles.float(self.to, i), strength);
            cx.particles.set_float(self.to, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(input: [f32; 2], old: bool) -> Remap {
        Remap { from: Attribute::RADIUS, to: Attribute::ROTATION, input, output: [10.0, 30.0], old }
    }

    // 1CD700 to 1CD760
    #[test]
    fn maps_one_span_onto_the_other() {
        for old in [false, true] {
            let o = op([1.0, 3.0], old);
            assert_eq!([0.0, 2.0, 9.0].map(|v| o.blend(v, 0.0, 1.0)), [10.0, 20.0, 30.0]);
            assert_eq!(o.blend(2.0, 4.0, 0.25), 8.0);
        }
    }

    // A span of no length: the new code holds the input to it first, so every number takes the upper value.
    #[test]
    fn a_span_of_no_length() {
        assert_eq!([1.0, 9.0].map(|v| op([2.0, 2.0], false).blend(v, 0.0, 1.0)), [30.0; 2]);
        assert_eq!([1.0, 2.0].map(|v| op([2.0, 2.0], true).blend(v, 0.0, 1.0)), [10.0, 30.0]);
    }

    #[test]
    fn no_number_goes_through_the_new_code_only() {
        assert!(op([1.0, 3.0], false).blend(f32::NAN, 0.0, 1.0).is_nan());
        assert_eq!(op([1.0, 3.0], true).blend(f32::NAN, 0.0, 1.0), 10.0);
    }
}
