// Gives new particles a value by how far they are from a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_DistanceToCPInit", list: List::Initializers, engine: &[0x154C20, 0x154BE0, 0x3649C0], notes: &[], build };

struct DistanceValue {
    field: Attribute,
    /// The distances and the values they give, then the longest line of sight, in the engine's order.
    inputs: [FloatValue; 5],
    point: usize,
    method: i64,
    /// Whether only particles between the two distances get a value.
    in_range: bool,
    scale: Vec3,
    bias: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let inputs = [
        b.float_input("m_flInputMin")?,
        b.float_input("m_flInputMax")?,
        b.float_input("m_flOutputMin")?,
        b.float_input("m_flOutputMax")?,
        b.float_input("m_flMaxTraceLength")?,
    ];
    // A line of sight needs the world.
    b.expect_false("m_bLOS")?;
    b.ignore(&["m_CollisionGroupName", "m_nTraceSet", "m_flLOSScale"]);
    Ok(Built::initializer(DistanceValue {
        field,
        inputs,
        point: b.int("m_nStartCP")?.clamp(0, 63) as usize,
        method: b.choice("m_nSetMethod")?,
        in_range: b.bool("m_bActiveRange")?,
        scale: b.vector("m_vecDistanceScale")?,
        bias: b.float("m_flRemapBias")?,
    }))
}

/// The engine's bias of a number between 0 and 1; 0.5 changes nothing.
fn biased(v: f32, bias: f32) -> f32 {
    let v = math::saturate(v);
    let k = if bias >= f32::MIN_POSITIVE { bias.min(1.0) } else { f32::MIN_POSITIVE };
    v / ((1.0 / k - 2.0) * (1.0 - v) + 1.0)
}

impl DistanceValue {
    /// The value at `distance`; none outside the distances when only those count.
    fn value(&self, distance: f32, [near, far, mut low, mut high]: [f32; 4]) -> Option<f32> {
        if self.field == Attribute::ALPHA || self.field == Attribute::ALPHA2 {
            (low, high) = (math::saturate(low), math::saturate(high));
        }
        if self.in_range && !(near <= distance && distance <= far) {
            return None;
        }
        let v = if near == far {
            if distance - far < 0.0 {
                low
            } else {
                high
            }
        } else {
            ((distance - near) / (far - near)).max(0.0).min(1.0) * (high - low) + low
        };
        Some(if self.bias == 0.5 { v } else { biased(v, self.bias) })
    }

    fn set(&self, current: f32, value: f32, dt: f32) -> f32 {
        match self.method {
            1 | 4 => current * value,
            2 | 5 => current + value,
            3 => value * dt + current,
            _ => value,
        }
    }
}

impl Initializer for DistanceValue {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let at = cx.points.get(self.point).position;
        let readers = self.inputs.each_ref().map(|v| v.reader(cx));
        for i in new {
            let [near, far, low, high, _] = readers.each_ref().map(|v| v.at(cx, i));
            let p = cx.particles.vector(Attribute::POSITION, i);
            let [x, y, z]: Vec3 = std::array::from_fn(|k| (at[k] - p[k]) * self.scale[k]);
            let distance = ((z * z + y * y) + x * x).sqrt();
            if let Some(value) = self.value(distance, [near, far, low, high]) {
                let value = self.set(cx.particles.float(self.field, i), value, cx.time.dt);
                cx.particles.set_float(self.field, i, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(field: Attribute, in_range: bool, bias: f32) -> DistanceValue {
        let inputs = [0.0, 0.0, 0.0, 0.0, -1.0].map(FloatValue::from);
        DistanceValue { field, inputs, point: 0, method: 0, in_range, scale: [1.0; 3], bias }
    }

    // 155A00 to 155B20
    #[test]
    fn the_distance_is_remapped_and_held() {
        let o = op(Attribute::RADIUS, false, 0.5);
        let r = [10.0, 20.0, 100.0, 200.0];
        assert_eq!([0.0, 15.0, 30.0].map(|d| o.value(d, r)), [Some(100.0), Some(150.0), Some(200.0)]);
        // Without a width it steps at the distance.
        assert_eq!([9.0, 10.0].map(|d| o.value(d, [10.0, 10.0, 1.0, 2.0])), [Some(1.0), Some(2.0)]);
    }

    #[test]
    fn only_the_active_range_is_set_when_asked() {
        let o = op(Attribute::RADIUS, true, 0.5);
        let r = [10.0, 20.0, 1.0, 2.0];
        assert_eq!([9.0, 10.0, 20.0, 21.0].map(|d| o.value(d, r)), [None, Some(1.0), Some(2.0), None]);
    }

    // 3649C0: the bias works on the value itself.
    #[test]
    fn the_bias_bends_the_value() {
        assert_eq!(biased(0.5, 0.25), 0.25);
        assert_eq!(biased(3.0, 0.25), 1.0);
        assert_eq!(op(Attribute::ALPHA, false, 0.25).value(5.0, [0.0, 10.0, -1.0, 2.0]), Some(0.25));
    }

    // 155BA0
    #[test]
    fn the_method_joins_it_with_the_current_value() {
        let with = |method| DistanceValue { method, ..op(Attribute::RADIUS, false, 0.5) }.set(4.0, 3.0, 0.5);
        assert_eq!([0, 1, 2, 3, 4, 5].map(with), [3.0, 12.0, 7.0, 5.5, 12.0, 7.0]);
    }
}
