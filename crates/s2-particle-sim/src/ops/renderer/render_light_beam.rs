// Lays lights along the longest way through the particles.
use std::collections::HashMap;

use s2_particle_sim::draw::{shine, tinted, BeamBatch, BeamRecord, BeamSettings, DrawCx, LightSlots};
use s2_particle_sim::math::Quat;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RenderLightBeam",
    list: List::Renderers,
    engine: &[0x2FCEF0, 0x2FCE40, 0x2F9490, 0x383930, 0x384180, 0x383C70, 0x369020, 0x3826E0, 0x382440],
    notes: &[],
    build,
};

struct Beam {
    settings: BeamSettings,
    max: usize,
    color: VectorValue,
    blend: i64,
    range: FloatValue,
    skirt: FloatValue,
    thickness: FloatValue,
    /// Lumens for each metre.
    brightness: FloatValue,
    count: FloatValue,
    bounce: FloatValue,
    /// Inner and outer.
    cone: [FloatValue; 2],
    fog: FloatValue,
    turn: VectorValue,
    filter: FloatValue,
    style_time: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let style = b.text_or("m_strLightStyle", String::new())?;
    b.expect("m_strLightStyle", style.is_empty());
    let mode = b.choice_or("m_nFogLightingMode", 0)?;
    b.expect("m_nFogLightingMode", mode == 0);
    b.expect_false("m_bDynamicBounce")?;
    let bounce = b.float_input_or("m_flBounceScale", 1.0)?;
    b.expect("m_flBounceScale", bounce.literal() == Some(1.0));
    // Lines for whoever makes the effect, and what a console setting turns off.
    b.ignore(&["m_bDebugOrientation", "m_bIgnoreParticleLightsDisabled"]);
    Ok(Built::renderer(Beam {
        settings: BeamSettings { shadows: b.bool_or("m_bCastShadows", false)? },
        max: b.int_or("m_nMaxAllowed", 32)?.max(0) as usize,
        color: b.vector_input_or("m_vColorBlend", [1.0; 3])?,
        blend: b.choice_or("m_nColorBlendType", 0)?,
        range: b.float_input_or("m_flRange", 512.0)?,
        skirt: b.float_input_or("m_flSkirt", 0.1)?,
        thickness: b.float_input_or("m_flThickness", 1.0)?,
        brightness: b.float_input_or("m_flBrightnessLumensPerMeter", 1000.0)?,
        count: b.float_input_or("m_flNumberOfLightsToCreate", 1.0)?,
        bounce,
        cone: [b.float_input_or("m_flInnerConeAngle", 180.0)?, b.float_input_or("m_flOuterConeAngle", 180.0)?],
        fog: b.float_input_or("m_flFogContribution", 1.0)?,
        turn: b.vector_input_or("m_vecConeRotationOffset", [0.0; 3])?,
        filter: b.float_input_or("m_flRenderFilter", 1.0)?,
        style_time: b.float_input_or("m_flLightStyleTime", 0.0)?,
    }))
}

/// The lights there are, by the ids of the particles that hold them.
#[derive(Debug, Clone, Default)]
struct Lights {
    slots: LightSlots,
    lit: Vec<(i32, BeamRecord)>,
}

impl Renderer for Beam {
    type Batch = BeamBatch;
    type State = Lights;

    fn access(&self) -> Access {
        let reads = [Attribute::POSITION, Attribute::TINT, Attribute::ALPHA, Attribute::ID].into_iter().fold(AttributeSet::EMPTY, AttributeSet::with);
        Access { reads, ..Access::default() }
    }

    fn settings(&self) -> BeamSettings {
        self.settings.clone()
    }

    fn follow(&self, state: &mut Lights, cx: &mut DrawCx<'_>, shown: bool, most: usize) {
        state.slots.grow(most.min(self.max));
        let particles = cx.particles().len();
        if !shown || particles < 2 {
            state.slots.assign(cx, std::iter::empty(), |_| false);
            state.lit.clear();
            return;
        }
        // In the engine's order, as each may draw.
        let [range, skirt, thickness, brightness, count, _, inner, outer, _] =
            [&self.range, &self.skirt, &self.thickness, &self.brightness, &self.count, &self.bounce, &self.cone[0], &self.cone[1], &self.fog]
                .map(|v| v.collection(cx));
        let inner = inner.clamp(0.0, 180.0);
        let outer = outer.clamp(1.0, 180.0).max(inner);
        let turn = math::from_angles(self.turn.collection(cx));
        let scale = self.color.collection(cx);
        let beams = usize::try_from(truncate(count)).unwrap_or(0).min(particles);
        // Not even the lights of dead particles go.
        if beams == 0 {
            return;
        }
        state.slots.assign(cx, 0..beams, |_| true);
        let old: HashMap<_, _> = state.lit.drain(..).collect();
        let step = (particles as f32 / beams as f32).max(1.0);
        for k in 0..beams {
            let id = cx.particles().int(Attribute::ID, k);
            if !state.slots.has(id) {
                continue;
            }
            let run = Run { first: (k as f32 * step).floor() as usize, end: ((k + 1) as f32 * step).ceil() as usize };
            let new = (range > 0.0 && thickness > 0.0).then(|| self.line(cx, run, scale)).flatten().and_then(|line| {
                let power = line.length * brightness * 0.0254 / (0.007_957_747 * 12.566_371);
                (line.length > 0.0 && power != 0.0).then(|| BeamRecord {
                    center: line.center,
                    rotation: math::product(line.rotation, turn),
                    half_length: line.length * 0.5,
                    radius: thickness,
                    range,
                    fade: (1.0 - skirt) * range,
                    color: math::scale(line.light, power / line.points as f32),
                    cone: [inner, outer],
                })
            });
            // Without a new light the old one stays as it was.
            state.lit.extend(new.or_else(|| old.get(&id).copied()).map(|r| (id, r)));
        }
    }

    fn draw(&self, state: &Lights, _: &mut DrawCx<'_>, out: &mut BeamBatch) {
        out.records.extend(state.lit.iter().map(|l| l.1));
    }
}

/// The particles of one beam. Neighbours share those at the ends.
struct Run {
    first: usize,
    end: usize,
}

struct Line {
    center: Vec3,
    /// Turns +Y along it.
    rotation: Quat,
    length: f32,
    /// The light of its points together.
    light: Vec3,
    points: usize,
}

impl Beam {
    /// `None` when one of its particles is filtered out.
    fn line(&self, cx: &mut DrawCx<'_>, run: Run, scale: Vec3) -> Option<Line> {
        let last = cx.particles().len() - 1;
        let count = run.end.saturating_sub(run.first).clamp(2, last + 1);
        // Drawn for the particles of this beam only (`123B20`).
        (cx.first, cx.end) = (run.first, run.first + count);
        let filter = self.filter.reader(cx);
        self.style_time.reader(cx);
        (cx.first, cx.end) = (0, usize::MAX);
        let (mut points, mut light) = (Vec::with_capacity(count), [0.0; 3]);
        for i in (run.first..run.first + count).map(|i| i.min(last)) {
            if filter.at(cx, i) < 1.0 {
                return None;
            }
            let p = cx.particles();
            points.push(p.vector(Attribute::POSITION, i));
            let color = tinted(p.vector(Attribute::TINT, i).map(byte), self.blend, scale);
            light = math::add(light, shine(color, 1.0, p.float(Attribute::ALPHA, i)));
        }
        let (rotation, spread) = main_axes(&points);
        let (center, size) = box_along(&points, rotation);
        let [x, y, z] = spread.map(f32::abs);
        let axis = match (x <= y, y <= z, x <= z) {
            (true, false, _) => 1,
            (false, _, false) => 0,
            _ => 2,
        };
        let way = math::to_rows(rotation).map(|row| row[axis]);
        Some(Line { center, rotation: turn_to(way), length: size[axis], light, points: count })
    }
}

type Matrix3 = [Vec3; 3];

/// How the points spread about their middle (`383930`).
fn spread_of(points: &[Vec3]) -> Matrix3 {
    let part = 1.0 / points.len() as f32;
    let middle = math::scale(points.iter().fold([0.0; 3], |sum, p| math::add(sum, *p)), part);
    let mut spread = [[0.0; 3]; 3];
    for p in points {
        let d = math::sub(*p, middle);
        for (row, a) in spread.iter_mut().zip(d) {
            *row = math::add(*row, math::scale(d, a));
        }
    }
    spread.map(|row| math::scale(row, part))
}

fn times(a: &Matrix3, b: &Matrix3) -> Matrix3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (a[i][2] * b[2][j] + a[i][1] * b[1][j]) + a[i][0] * b[0][j]))
}

fn transposed(m: &Matrix3) -> Matrix3 {
    std::array::from_fn(|i| std::array::from_fn(|j| m[j][i]))
}

/// The axes along which the points spread most and least, and how far (`384180`): Jacobi's method, on a rotation.
fn main_axes(points: &[Vec3]) -> (Quat, Vec3) {
    let spread = spread_of(points);
    let mut q = math::IDENTITY;
    let mut along = [0.0; 3];
    for _ in 0..24 {
        let axes = math::to_rows(q);
        let d = times(&times(&transposed(&axes), &spread), &axes);
        along = [d[0][0], d[1][1], d[2][2]];
        let off = [d[1][2], d[0][2], d[0][1]];
        let [a, b, c] = off.map(f32::abs);
        let k = if a > b && a > c {
            0
        } else if b > c {
            1
        } else {
            2
        };
        if off[k] == 0.0 {
            break;
        }
        let (k1, k2) = ((k + 1) % 3, (k + 2) % 3);
        let half = (d[k2][k2] - d[k1][k1]) / (2.0 * off[k]);
        let sign = if half <= 0.0 { -1.0 } else { 1.0 };
        let half = half * sign;
        let root = if half >= 1e6 { half } else { (half * half + 1.0).sqrt() };
        let tan = sign / (root + half);
        let cos = 1.0 / (tan * tan + 1.0).sqrt();
        if cos == 1.0 {
            break;
        }
        let mut turn = [0.0; 4];
        turn[k] = -(((1.0 - cos) * 0.5).sqrt() * sign);
        turn[3] = (1.0 - turn[k] * turn[k]).sqrt();
        if turn[3] == 1.0 {
            break;
        }
        q = math::unit_rotation(math::product(q, turn));
    }
    (q, along)
}

/// The middle and the size of the box round the points that lies along a rotation's axes (`383C70`).
fn box_along(points: &[Vec3], q: Quat) -> (Vec3, Vec3) {
    let inverse = transposed(&math::to_rows(q));
    let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in points {
        let p = math::turn(&inverse, *p);
        (min, max) = (std::array::from_fn(|k| min[k].min(p[k])), std::array::from_fn(|k| max[k].max(p[k])));
    }
    (math::rotate(q, math::scale(math::add(max, min), 0.5)), math::sub(max, min))
}

/// The shortest turn from +Y (`369020`).
fn turn_to(way: Vec3) -> Quat {
    let from = [0.0, 1.0, 0.0];
    let half = math::scale(math::add(from, way), 0.5);
    let square = half[0] * half[0] + half[1] * half[1] + half[2] * half[2];
    if square <= f32::EPSILON {
        return [0.0, 0.0, 1.0, 0.0];
    }
    let [x, y, z] = math::cross(from, half);
    math::unit_rotation([x, y, z, half[1]])
}

// Not rounded, and what is outside 0 to 1 wraps.
fn byte(v: f32) -> u8 {
    truncate(v * 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        a.into_iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    // 384180, 383C70
    #[test]
    fn the_axes_follow_the_points() {
        let way = math::unit([1.0, 2.0, -0.5]);
        let side = math::unit(math::cross(way, [0.0, 0.0, 1.0]));
        let points: Vec<Vec3> = (0..9).map(|i| math::add(math::scale(way, 10.0 * i as f32), math::scale(side, (i % 2) as f32))).collect();
        let (q, spread) = main_axes(&points);
        let (_, size) = box_along(&points, q);
        let long = (0..3).max_by(|a, b| spread[*a].total_cmp(&spread[*b])).unwrap();
        assert!((size[long] - 80.0).abs() < 0.1, "{size:?}");
    }

    // 369020
    #[test]
    fn a_turn_ends_where_it_should() {
        for way in [[0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0], math::unit([-3.0, -5.0, 2.0])] {
            assert!(close(math::rotate(turn_to(way), [0.0, 1.0, 0.0]), way), "{way:?}");
        }
    }
}
