// Gives new particles a vector remapped from where a transform is.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_RemapTransformToVector", list: List::Initializers, engine: &[0x152120, 0x152000, 0x1520F0, 0x3649C0], notes: &[], build };

struct RemapPosition {
    field: Attribute,
    input: [Vec3; 2],
    output: [Vec3; 2],
    transform: TransformValue,
    /// Turns both ends of the output.
    local: Option<TransformValue>,
    /// The creation times that count; -1 at either end lets every particle through.
    times: [f32; 2],
    method: i64,
    offset: bool,
    accelerate: bool,
    bias: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let input = [b.vector("m_vInputMin")?, b.vector("m_vInputMax")?];
    let output = [b.vector("m_vOutputMin")?, b.vector("m_vOutputMax")?];
    let transform = b.transform("m_TransformInput")?;
    let local = if b.transform_is_set("m_LocalSpaceTransform")? { Some(b.transform("m_LocalSpaceTransform")?) } else { None };
    Ok(Built::initializer(RemapPosition {
        field,
        input,
        output,
        transform,
        local,
        times: [b.float("m_flStartTime")?, b.float("m_flEndTime")?],
        method: b.choice("m_nSetMethod")?,
        offset: b.bool("m_bOffset")?,
        accelerate: b.bool("m_bAccelerate")?,
        bias: b.float("m_flRemapBias")?,
    }))
}

/// The engine's bias of a number between 0 and 1.
fn biased(v: f32, bias: f32) -> f32 {
    let v = math::saturate(v);
    let k = if bias >= f32::MIN_POSITIVE { bias.min(1.0) } else { f32::MIN_POSITIVE };
    v / ((1.0 / k - 2.0) * (1.0 - v) + 1.0)
}

/// What a particle gets: its field, and what its previous position gains.
#[derive(Debug, PartialEq)]
struct Written {
    value: Vec3,
    previous: Option<Vec3>,
}

impl RemapPosition {
    fn remapped(&self, at: Vec3, [low, high]: [Vec3; 2]) -> Vec3 {
        std::array::from_fn(|k| {
            let [near, far] = [self.input[0][k], self.input[1][k]];
            let v = if near == far {
                if at[k] - far < 0.0 {
                    low[k]
                } else {
                    high[k]
                }
            } else {
                math::saturate((at[k] - near) / (far - near)) * (high[k] - low[k]) + low[k]
            };
            if self.bias == 0.5 {
                v
            } else {
                biased(v, self.bias)
            }
        })
    }

    fn counts(&self, born: f32) -> bool {
        let [start, end] = self.times;
        !((start > born || born >= end) && start != -1.0 && end != -1.0)
    }

    fn written(&self, current: Vec3, value: Vec3, dt: f32) -> Written {
        let value: Vec3 = std::array::from_fn(|k| match self.method {
            1 | 4 => value[k] * current[k],
            2 | 5 => value[k] + current[k],
            3 => dt * value[k] + current[k],
            _ => value[k],
        });
        // Colours and alphas only stay between 0 and 1.
        let capped = [Attribute::TINT, Attribute::ALPHA, Attribute::ALPHA2, Attribute::GLOW, Attribute::GLOW_ALPHA];
        if capped.contains(&self.field) {
            return Written { value: value.map(|v| math::saturate(v.min(1.0))), previous: None };
        }
        if !self.offset {
            let value = if self.accelerate { math::scale(value, dt) } else { value };
            return Written { value, previous: None };
        }
        let sum = math::add(value, current);
        let value = if self.accelerate { std::array::from_fn(|k| dt * sum[k] + sum[k]) } else { sum };
        Written { value, previous: Some(sum) }
    }
}

impl Initializer for RemapPosition {
    type State = ();

    fn access(&self) -> Access {
        let writes = self.field.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let at = self.transform.at(&cx.points, &cx.time, cx.time.current).position;
        let mut output = self.output;
        if let Some(local) = self.local {
            let rotation = local.at(&cx.points, &cx.time, cx.time.current).rotation;
            output = output.map(|end| math::rotate(rotation, end));
        }
        for i in new {
            if !self.counts(cx.particles.float(Attribute::CREATION_TIME, i)) {
                continue;
            }
            let written = self.written(cx.particles.vector(self.field, i), self.remapped(at, output), cx.time.dt);
            cx.particles.set_vector(self.field, i, written.value);
            if let Some(by) = written.previous {
                let before = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::add(by, before));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(field: Attribute, offset: bool, accelerate: bool) -> RemapPosition {
        RemapPosition {
            field,
            input: [[0.0, 0.0, 5.0], [10.0, 20.0, 5.0]],
            output: [[0.0; 3], [1.0, 2.0, 4.0]],
            transform: TransformValue::Identity,
            local: None,
            times: [-1.0; 2],
            method: 0,
            offset,
            accelerate,
            bias: 0.5,
        }
    }

    // 1525C0 to 1527A0
    #[test]
    fn each_part_of_the_position_is_remapped_by_itself() {
        let o = op(Attribute::NORMAL, false, false);
        assert_eq!(o.remapped([5.0, 40.0, 4.0], o.output), [0.5, 2.0, 0.0]);
        assert_eq!(o.remapped([-5.0, 5.0, 5.0], o.output), [0.0, 0.5, 4.0]);
    }

    // 1528A0 to 152950
    #[test]
    fn an_offset_moves_the_previous_position_by_all_of_it() {
        let at = |offset, accelerate| op(Attribute::POSITION, offset, accelerate).written([1.0, 2.0, 3.0], [1.0; 3], 0.5);
        assert_eq!(at(false, false), Written { value: [1.0; 3], previous: None });
        assert_eq!(at(false, true), Written { value: [0.5; 3], previous: None });
        assert_eq!(at(true, false), Written { value: [2.0, 3.0, 4.0], previous: Some([2.0, 3.0, 4.0]) });
        assert_eq!(at(true, true), Written { value: [3.0, 4.5, 6.0], previous: Some([2.0, 3.0, 4.0]) });
    }

    // 152860
    #[test]
    fn a_colour_is_only_capped() {
        let got = op(Attribute::TINT, true, true).written([0.0; 3], [-1.0, 0.5, 2.0], 0.5);
        assert_eq!(got, Written { value: [0.0, 0.5, 1.0], previous: None });
    }

    // 152510
    #[test]
    fn only_particles_born_between_the_times_count() {
        let o = RemapPosition { times: [1.0, 2.0], ..op(Attribute::NORMAL, false, false) };
        assert_eq!([0.5, 1.0, 1.9, 2.0].map(|t| o.counts(t)), [false, true, true, false]);
    }
}
