// Each particle is a light of the scene.
use s2_particle_sim::draw::{
    facing, falloff_curve, shine, tinted, DrawCx, Falloff, LightBatch, LightKind, LightParams, LightRecord, LightSettings, LightSlots,
};
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Particles;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RenderStandardLight",
    list: List::Renderers,
    engine: &[0x2F6A80, 0x37F930, 0x380A00, 0x380B70, 0x2F6390, 0x2F6970, 0x31E880],
    notes: &[],
    build,
};

struct Light {
    settings: LightSettings,
    capsule: Capsule,
    order: Order,
    max: usize,
    color: VectorValue,
    blend: i64,
    intensity: FloatValue,
    range: FloatValue,
    linearity: FloatValue,
    half: FloatValue,
    zero: FloatValue,
    cone: [FloatValue; 2],
    fog: FloatValue,
    bounce: FloatValue,
    style_time: FloatValue,
}

/// Where a capsule's other end is.
#[derive(Clone, Copy, PartialEq)]
enum Capsule {
    /// So far along the particle's own direction.
    Along(f32),
    /// One unit towards the next particle, whose colour it has there.
    Rope,
    /// Towards where the particle was.
    Trail { per_second: bool, scale: f32, fade_in: f32, min: f32, max: f32 },
}

#[derive(Clone, Copy)]
struct Order {
    reverse: bool,
    closed: bool,
}

impl Order {
    /// The k-th of n particles and the one after it.
    fn of(self, k: usize, n: usize) -> (usize, usize) {
        let next = if k + 1 < n {
            k + 1
        } else if self.closed {
            0
        } else {
            k
        };
        if self.reverse {
            (n - 1 - k, n - 1 - next)
        } else {
            (k, next)
        }
    }
}

// The defaults are those of the constructor, `31E880`.
fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let kind = match b.choice_or("m_nLightType", 0)? {
        1 => LightKind::Spot,
        2 => LightKind::Fx,
        3 => LightKind::Capsule,
        _ => LightKind::Point,
    };
    let fx = kind == LightKind::Fx;
    let settings = LightSettings {
        kind,
        falloff: if b.choice_or("m_nAttenuationStyle", 0)? == 0 { Falloff::Old } else { Falloff::New },
        diffuse: b.bool_or("m_bRenderDiffuse", true)? || fx,
        specular: b.bool_or("m_bRenderSpecular", true)? && !fx,
        shadows: b.bool_or("m_bCastShadows", false)? && !fx,
    };
    let along = Capsule::Along(b.float_or("m_flCapsuleLength", 100.0)?);
    let trail = Capsule::Trail {
        // The way itself is always from the previous position.
        per_second: b.int_or("m_nPrevPntSource", 2)? == 2 && !b.bool_or("m_bIgnoreDT", false)?,
        scale: b.float_or("m_flLengthScale", 1.0)?,
        fade_in: b.float_or("m_flLengthFadeInTime", 0.0)?,
        min: b.float_or("m_flMinLength", 0.0)?,
        max: b.float_or("m_flMaxLength", 2000.0)?,
    };
    let capsule = match b.choice_or("m_nCapsuleLightBehavior", 0)? {
        1 => Capsule::Rope,
        2 => trail,
        _ => along,
    };
    let style = b.text_or("m_strLightStyle", String::new())?;
    b.expect("m_strLightStyle", style.is_empty());
    let cookie = b.text_or("m_lightCookie", String::new())?;
    b.expect("m_lightCookie", cookie.is_empty());
    let fog = b.choice_or("m_nFogLightingMode", 0)?;
    b.expect("m_nFogLightingMode", fog == 0);
    b.expect_false("m_bDynamicBounce")?;
    b.expect_false("m_bIgnoreParticleLightsDisabled")?;
    let bounce = b.float_input_or("m_flBounceScale", 1.0)?;
    b.expect("m_flBounceScale", bounce.literal() == Some(1.0));
    b.ignore(&["m_nPriority", "m_flConstrainRadiusToLengthRatio", "m_bCannotBeRefracted"]);
    Ok(Built::renderer(Light {
        settings,
        capsule,
        order: Order { reverse: b.bool_or("m_bReverseOrder", false)?, closed: b.bool_or("m_bClosedLoop", false)? },
        max: b.int_or("m_nMaxAllowed", 32)? as u16 as usize,
        color: b.vector_input_or("m_vecColorScale", [1.0; 3])?,
        blend: b.choice_or("m_nColorBlendType", 0)?,
        intensity: b.float_input_or("m_flIntensity", 1.0)?,
        range: b.float_input_or("m_flRadiusMultiplier", 8.0)?,
        linearity: b.float_input_or("m_flFalloffLinearity", 0.0)?,
        half: b.float_input_or("m_flFiftyPercentFalloff", 0.5)?,
        zero: b.float_input_or("m_flZeroPercentFalloff", 1.0)?,
        cone: [b.float_input_or("m_flTheta", 45.0)?, b.float_input_or("m_flPhi", 60.0)?],
        fog: b.float_input_or("m_flFogContribution", 1.0)?,
        bounce,
        style_time: b.float_input_or("m_flLightStyleTime", 0.0)?,
    }))
}

impl Light {
    // In the engine's order, and all of it: what is not used here may still draw random numbers.
    fn params(&self, cx: &mut DrawCx<'_>) -> LightParams {
        let linearity = math::saturate(self.linearity.collection(cx));
        let half = self.half.collection(cx);
        let zero = self.zero.collection(cx).max(f32::EPSILON * 2.0);
        self.fog.collection(cx);
        let outer = self.cone[1].collection(cx);
        let inner = self.cone[0].collection(cx);
        self.bounce.collection(cx);
        self.style_time.reader(cx);
        LightParams {
            linearity: match linearity {
                _ if self.settings.kind == LightKind::Fx || 1.0 - linearity < 0.001 => 1.0,
                l if l < 0.001 => 0.0,
                l => l,
            },
            half: half.max(f32::EPSILON).min(zero - f32::EPSILON),
            zero,
            cone: [inner, outer],
        }
    }

    /// The particles that ask for a light: which value of the intensity it is, the particle and the next one.
    fn wanted<'a>(&'a self, strengths: &'a [f32]) -> impl Iterator<Item = (f32, usize, usize)> + 'a {
        let n = strengths.len();
        strengths.iter().enumerate().filter(|(_, s)| **s > 0.0).map(move |(k, s)| {
            let (i, next) = self.order.of(k, n);
            (*s, i, next)
        })
    }

    // In the order of the particles, whichever way they are gone through.
    fn strengths(&self, cx: &mut DrawCx<'_>) -> Vec<f32> {
        let values = self.intensity.reader(cx);
        (0..cx.particles().len()).map(|i| values.at(cx, i)).collect()
    }

    fn capsule_end(&self, cx: &DrawCx<'_>, i: usize, next: usize) -> Vec3 {
        let p = cx.particles();
        let at = p.vector(Attribute::POSITION, i);
        match self.capsule {
            Capsule::Along(length) => math::scale(facing(p, i), length),
            Capsule::Rope => {
                let way = math::unit(math::sub(p.vector(Attribute::POSITION, next), at));
                if way == [0.0; 3] {
                    [0.0, 0.0, 1.0]
                } else {
                    way
                }
            }
            Capsule::Trail { per_second, scale, fade_in, min, max } => {
                let way = math::sub(p.vector(Attribute::PREVIOUS_POSITION, i), at);
                let moved = (way[2] * way[2] + way[1] * way[1] + way[0] * way[0]).sqrt().max(f32::EPSILON);
                let dt = cx.time().dt;
                let scale = if per_second && dt != 0.0 { 1.0 / dt * scale } else { scale };
                let grown = ((cx.time().current - p.float(Attribute::CREATION_TIME, i)) * (1.0 / fade_in.max(1e-9))).min(1.0);
                let length = (grown * (scale * p.float(Attribute::TRAIL_LENGTH, i) * moved)).min(max).max(min);
                way.map(|v| v * (1.0 / moved) * length)
            }
        }
    }
}

/// The range, cut where the light is down to a thousandth (`37F930`).
fn reach([r, g, b]: Vec3, near: f32, linearity: f32, square: f32, range: f32) -> f32 {
    let seen = near * g * 0.7152 + near * r * 0.2126 + near * b * 0.0722;
    let mut far = 0.0;
    if seen > 0.0 {
        let share = 0.001 / seen;
        let (a, b) = (share * square, share * linearity);
        let c = -1.0;
        far = if a == 0.0 {
            -c / b
        } else {
            let root = (b * b - a * 4.0 * c).sqrt();
            ((root - b) / (a + a)).max((-b - root) / (a + a))
        }
        .max(0.0);
    }
    if range > 0.0 {
        far.min(range)
    } else {
        far
    }
}

/// The lights there are. While the range is 0 they stay as they were.
#[derive(Debug, Clone, Default)]
struct Lights {
    slots: LightSlots,
    params: LightParams,
    lit: Vec<LightRecord>,
}

impl Renderer for Light {
    type Batch = LightBatch;
    type State = Lights;

    // `2F6450`
    fn access(&self) -> Access {
        let mut reads =
            [Attribute::POSITION, Attribute::RADIUS, Attribute::ROTATION, Attribute::TINT, Attribute::ALPHA, Attribute::ID, Attribute::YAW, Attribute::PITCH]
                .into_iter()
                .fold(AttributeSet::EMPTY, AttributeSet::with);
        if self.settings.kind == LightKind::Capsule && matches!(self.capsule, Capsule::Trail { .. }) {
            reads = reads.with(Attribute::CREATION_TIME).with(Attribute::TRAIL_LENGTH).with(Attribute::PREVIOUS_POSITION);
        }
        Access { reads, keep_order: true, ..Access::default() }
    }

    fn settings(&self) -> LightSettings {
        self.settings.clone()
    }

    fn follow(&self, state: &mut Lights, cx: &mut DrawCx<'_>, shown: bool, most: usize) {
        state.slots.grow(most.min(self.max));
        if !shown {
            state.slots.assign(cx, std::iter::empty(), |_| false);
            state.lit.clear();
            return;
        }
        let scale = self.color.collection(cx);
        if cx.particles().is_empty() {
            state.slots.assign(cx, std::iter::empty(), |_| false);
            state.lit.clear();
            return;
        }
        let range = self.range.collection(cx);
        let params = self.params(cx);
        if range == 0.0 {
            return;
        }
        state.params = params;
        state.lit.clear();
        let strengths = self.strengths(cx);
        let cx = &*cx;
        let p = cx.particles();
        state.slots.assign(cx, self.wanted(&strengths).map(|(_, i, _)| i), |i| shines(p, i));
        for (strength, i, next) in self.wanted(&strengths).filter(|(_, i, _)| state.slots.has(p.int(Attribute::ID, *i)) && shines(p, *i)) {
            // Both ends have the alpha of the particle itself.
            let alpha = p.float(Attribute::ALPHA, i);
            let color = |i| shine(tinted(p.vector(Attribute::TINT, i).map(byte), self.blend, scale), strength, alpha);
            let position = p.vector(Attribute::POSITION, i);
            let mut r = LightRecord { position, range: range * p.float(Attribute::RADIUS, i), color: color(i), ..LightRecord::default() };
            match self.settings.kind {
                LightKind::Spot => r.to = facing(p, i),
                LightKind::Capsule => {
                    r.to = math::add(position, self.capsule_end(cx, i, next));
                    r.to_color = r.color;
                    if self.capsule == Capsule::Rope {
                        r.to_color = color(next);
                        r.range = (p.float(Attribute::RADIUS, next) + p.float(Attribute::RADIUS, i)) * 0.5 * range;
                    }
                }
                _ => {}
            }
            let LightParams { linearity, half, zero, .. } = state.params;
            if self.settings.falloff == Falloff::Old {
                let square = 1.0 - linearity;
                r.range = reach(r.color, square * 10000.0 + linearity * 100.0, linearity, square, r.range);
            } else {
                let [near, linear, square] = falloff_curve(half * r.range, zero * r.range);
                // Only when the two distances are as good as the same.
                if near == 0.0 {
                    r.range = reach(r.color, 1.0, linear, square, r.range);
                }
            }
            state.lit.push(r);
        }
    }

    fn draw(&self, state: &Lights, _cx: &mut DrawCx<'_>, out: &mut LightBatch) {
        out.params = state.params;
        out.records.extend_from_slice(&state.lit);
    }
}

fn shines(p: &Particles, i: usize) -> bool {
    p.float(Attribute::RADIUS, i) != 0.0 && p.float(Attribute::ALPHA, i) != 0.0
}

// Not rounded, and what is outside 0 to 1 wraps.
fn byte(v: f32) -> u8 {
    truncate(v * 255.0) as u8
}
