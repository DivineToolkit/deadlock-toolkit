// Lights the colour of every particle by lights at up to four control points.
use s2_particle::typed::Color;
use s2_particle_sim::draw::{falloff_curve, reach};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_ControlpointLight", list: List::Operators, engine: &[0x1DEA20, 0x1DE6E0, 0x380A00, 0x37F930, 0x37F3E0], notes: &[], build };

struct Lit {
    scale: f32,
    lights: [Light; 4],
    use_normal: bool,
    clamp_low: bool,
    clamp_high: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct Light {
    point: usize,
    offset: Vec3,
    color: Vec3,
    falloff: [f32; 3],
    /// 0 when it has none.
    range: f32,
    /// What the falloff still is at the range.
    cut: f32,
}

impl Light {
    fn new(color: Vec3, [half, zero]: [f32; 2]) -> Light {
        let falloff = falloff_curve(half, zero);
        let [near, linear, square] = falloff;
        let range = if near == 0.0 { reach(color, 1.0, linear, square, 0.0) } else { 0.0 };
        let cut = if near > 0.0 || range <= 0.0 { 0.0 } else { 1.0 / ((range * range) * square + (range * linear + f32::EPSILON)) };
        Light { color, falloff, range, cut, ..Light::default() }
    }
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut lights = [Light::default(); 4];
    for (k, light) in lights.iter_mut().enumerate() {
        let n = k + 1;
        let color = b.color_or(&format!("m_LightColor{n}"), Color { rgb: [0; 3], alpha: None })?.rgb.map(|v| f32::from(v) / 255.0);
        let distances = [b.float(&format!("m_LightFiftyDist{n}"))?, b.float(&format!("m_LightZeroDist{n}"))?];
        // Spots, which the class never aims, and colours that the game's own lights answer: no effect has them.
        b.expect_false(&format!("m_bLightType{n}"))?;
        b.expect_false(&format!("m_bLightDynamic{n}"))?;
        *light = Light {
            point: b.int_or(&format!("m_nControlPoint{n}"), 0)?.clamp(0, 63) as usize,
            offset: b.vector_or(&format!("m_vecCPOffset{n}"), [0.0; 3])?,
            ..Light::new(color, distances)
        };
    }
    // The engine copies the third light's colour and falloff for the fourth.
    lights[3] = Light { point: lights[3].point, offset: lights[3].offset, ..lights[2] };
    let use_normal = b.bool_or("m_bUseNormal", false)?;
    // It asks for a second colour of the light that this class never sets.
    if use_normal && b.bool("m_bUseHLambert")? {
        lights.iter_mut().for_each(|l| l.color = [0.0; 3]);
    }
    b.ignore(&["m_bUseHLambert"]);
    Ok(Built::operator(Lit {
        scale: b.float_or("m_flScale", 0.0)?,
        lights,
        use_normal,
        clamp_low: b.bool_or("m_bClampLowerRange", false)?,
        clamp_high: b.bool_or("m_bClampUpperRange", false)?,
    }))
}

// As the processor does it: the second when one of them is no number.
fn max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

fn min(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

/// The summands from last to first, as the engine adds them.
fn dot(a: Vec3, b: Vec3) -> f32 {
    (a[2] * b[2] + a[1] * b[1]) + a[0] * b[0]
}

impl Light {
    /// The share of its colour that arrives at a place. `from` is its control point, for the normal.
    fn arrives(&self, at: Vec3, from: Option<Vec3>, source: Vec3, reciprocal: Reciprocal) -> f32 {
        let way = math::sub(source, at);
        let square = max(1.0, dot(way, way));
        let [near, linear, squared] = self.falloff;
        let mut divisor = if near != 0.0 { near } else { f32::EPSILON };
        if linear != 0.0 {
            divisor += linear * square.sqrt();
        }
        if squared != 0.0 {
            divisor += squared * square;
        }
        let mut share = reciprocal.of(divisor);
        if self.cut != 0.0 {
            share = max(0.0, share - self.cut);
        }
        let within = square < self.range * self.range;
        if self.range != 0.0 && !within {
            share = 0.0;
        }
        let Some(from) = from else { return share };
        let out = math::sub(at, from);
        let length = out[2] * out[2] + (out[1] * out[1] + out[0] * out[0]);
        let length = if length.abs() < f32::MIN_POSITIVE { f32::from_bits(length.to_bits() | f32::EPSILON.to_bits()) } else { length };
        let normal = math::scale(out, reciprocal.root(length));
        let toward = math::scale(way, reciprocal.root(way[2] * way[2] + (way[1] * way[1] + way[0] * way[0])));
        share * max(0.0, dot(normal, toward))
    }
}

impl Operator for Lit {
    type State = ();

    fn access(&self) -> Access {
        let tint = Attribute::TINT.set();
        // It has the first colours kept too (slot 32) and never looks at them.
        Access { reads: Attribute::POSITION.set(), writes: tint, initial: tint, ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let points = self.lights.map(|l| cx.points.get(l.point).position);
        for i in 0..cx.particles.lanes() {
            let at = cx.particles.vector(Attribute::POSITION, i);
            let base = cx.particles.vector(Attribute::TINT, i);
            let mut color = math::scale(base, self.scale);
            for (light, point) in self.lights.iter().zip(points) {
                let share = light.arrives(at, self.use_normal.then_some(point), math::add(point, light.offset), cx.reciprocal);
                color = math::add(math::scale(light.color, share), color);
            }
            let color = std::array::from_fn(|k| {
                let low = max(color[k], if self.clamp_low { base[k] } else { 0.0 });
                min(low, if self.clamp_high { base[k] } else { 1.0 })
            });
            cx.particles.set_vector(Attribute::TINT, i, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 37F3E0
    #[test]
    fn half_of_a_light_arrives_at_its_half_distance() {
        let light = Light::new([1.0, 0.0, 0.0], [100.0, 200.0]);
        let at = |d: f32| light.arrives([d, 0.0, 0.0], None, [0.0; 3], Reciprocal::Exact);
        assert!((at(100.0) - 0.5).abs() < 1e-3, "{}", at(100.0));
        // Nearer than one unit is one unit.
        assert_eq!(at(0.0), at(1.0));
    }

    #[test]
    fn only_what_faces_the_light_has_any() {
        let light = Light::new([1.0; 3], [100.0, 200.0]);
        let lit = |z: f32| light.arrives([0.0, 0.0, z], Some([0.0; 3]), [0.0, 0.0, 300.0], Reciprocal::Exact);
        assert!(lit(50.0) > 0.0);
        assert_eq!(lit(-50.0), 0.0);
    }

    // 37F930
    #[test]
    fn a_light_with_one_distance_for_both_ends_at_a_range() {
        let light = Light::new([1.0; 3], [100.0; 2]);
        assert!(light.range > 0.0 && light.cut > 0.0, "{light:?}");
        assert_eq!(light.arrives([light.range + 1.0, 0.0, 0.0], None, [0.0; 3], Reciprocal::Exact), 0.0);
    }
}
