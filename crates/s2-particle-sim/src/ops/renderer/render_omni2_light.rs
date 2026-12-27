// Each particle is a light of the scene that is as bright as so many lumens or candelas.
use std::collections::HashMap;

use s2_particle_sim::draw::{facing, shine, tinted, DrawCx, LightSlots, OmniBatch, OmniRecord, OmniSettings, IN_FOG};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RenderOmni2Light", list: List::Renderers, engine: &[0x2F9650, 0x2F9490, 0x2F9220, 0x2F8710, 0x3826E0, 0x3823D0], notes: &[], build };

struct Omni {
    settings: OmniSettings,
    /// A light through a barn door, which is not drawn.
    barn: bool,
    max: usize,
    color: VectorValue,
    blend: i64,
    in_lumens: bool,
    lumens: FloatValue,
    candelas: FloatValue,
    towards: Towards,
    target: VectorValue,
    normal: VectorValue,
    rolls: bool,
    range: FloatValue,
    skirt: FloatValue,
    radius: FloatValue,
    /// Inner and outer.
    cone: [FloatValue; 2],
    style_time: FloatValue,
    bounce: FloatValue,
    /// What is not used, but may draw random numbers: before the bounce and after it.
    idle: [Vec<FloatValue>; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum Towards {
    Angles,
    Normal,
    Target,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let kind = b.choice_or("m_nLightType", 0)?;
    b.expect("m_nLightType", kind != 2);
    let orientation = b.choice_or("m_nOrientationType", 0)?;
    // The roll turns a cookie or a barn door only.
    let towards = match orientation {
        1 | 2 => Towards::Normal,
        3 | 4 => Towards::Target,
        _ => Towards::Angles,
    };
    let style = b.text_or("m_strLightStyle", String::new())?;
    let cookie = b.resource("m_hLightCookie")?;
    b.expect("m_hLightCookie", cookie.is_none());
    b.expect_false("m_bDynamicBounce")?;
    if b.bool_or("m_bFog", false)? {
        b.differs(Reason::Unproven(IN_FOG));
    }
    let spherical = b.bool("m_bSphericalCookie")?;
    b.expect("m_bSphericalCookie", spherical);
    b.expect_false("m_bIgnoreParticleLightsDisabled")?;
    let style_time = b.float_input("m_flLightStyleTime")?;
    let bounce = b.float_input("m_flBounceScale")?;
    b.expect("m_flBounceScale", bounce.literal() == Some(1.0));
    let mut inputs = |fields: &[&str]| fields.iter().map(|f| b.float_input(f)).collect::<Result<Vec<_>, _>>();
    let idle =
        [inputs(&["m_flFogScale"])?, inputs(&["m_flFOVAngle", "m_flBarnShape", "m_flBarnSoftX", "m_flBarnSoftY", "m_flBarnNearSizeX", "m_flBarnNearSizeY"])?];
    Ok(Built::renderer(Omni {
        settings: OmniSettings { sphere: kind == 1, shadows: b.bool_or("m_bCastShadows", false)?, style: (!style.is_empty()).then_some(style) },
        barn: kind == 2,
        max: b.int_or("m_nMaxAllowed", 32)? as u16 as usize,
        color: b.vector_input_or("m_vColorBlend", [1.0; 3])?,
        blend: b.choice_or("m_nColorBlendType", 0)?,
        in_lumens: b.choice_or("m_nBrightnessUnit", 1)? == 1,
        lumens: b.float_input("m_flBrightnessLumens")?,
        candelas: b.float_input("m_flBrightnessCandelas")?,
        towards,
        target: b.vector_input_or("m_vTarget", [0.0; 3])?,
        normal: b.vector_input("m_vNormal")?,
        rolls: !matches!(orientation, 1 | 3),
        range: b.float_input("m_flRange")?,
        skirt: b.float_input("m_flSkirt")?,
        radius: b.float_input("m_flLuminaireRadius")?,
        cone: [b.float_input("m_flInnerConeAngle")?, b.float_input("m_flOuterConeAngle")?],
        style_time,
        bounce,
        idle,
    }))
}

const CANDELA: f32 = 0.007_957_747;

/// What the scene's colour is multiplied by; lumens are spread over the cone.
fn strength(lumens: bool, brightness: f32, [inner, outer]: [f32; 2]) -> Option<f32> {
    let per = if lumens {
        let cos = |v: f32| (v * 0.017_453_292).cos();
        (1.0 - (cos(outer) + cos(inner)) * 0.5) * std::f32::consts::TAU * CANDELA
    } else {
        CANDELA
    };
    Some(brightness / per).filter(|v| per > 0.0 && *v != 0.0)
}

// Not a number counts as 0.
fn angle(v: f32, most: f32) -> f32 {
    v.max(0.0).min(most)
}

/// The lights there are, each with its particle's id.
#[derive(Debug, Clone, Default)]
struct Lights {
    slots: LightSlots,
    lit: Vec<(i32, OmniRecord)>,
}

impl Renderer for Omni {
    type Batch = OmniBatch;
    type State = Lights;

    // `2F8710`
    fn access(&self) -> Access {
        let own = [Attribute::POSITION, Attribute::TINT, Attribute::ALPHA, Attribute::ID];
        let mut reads = own.into_iter().fold(AttributeSet::EMPTY, AttributeSet::with);
        if self.rolls {
            reads = reads.with(Attribute::ROTATION);
        }
        if self.towards == Towards::Angles {
            reads = reads.with(Attribute::YAW).with(Attribute::PITCH);
        }
        Access { reads, ..Access::default() }
    }

    fn settings(&self) -> OmniSettings {
        self.settings.clone()
    }

    fn follow(&self, state: &mut Lights, cx: &mut DrawCx<'_>, shown: bool, most: usize) {
        state.slots.grow(most.min(self.max));
        if !shown || cx.particles().is_empty() {
            state.slots.assign(cx, std::iter::empty(), |_| false);
            state.lit.clear();
            return;
        }
        // In the engine's order, as each may draw.
        let [range, skirt, radius, inner, outer, lumens, candelas] =
            [&self.range, &self.skirt, &self.radius, &self.cone[0], &self.cone[1], &self.lumens, &self.candelas].map(|v| v.reader(cx));
        self.idle[0].iter().for_each(|v| _ = v.reader(cx));
        let style_time = self.style_time.reader(cx);
        self.bounce.collection(cx);
        let (mut target, mut normal) = (self.target.reader(cx), self.normal.reader(cx));
        self.idle[1].iter().for_each(|v| _ = v.reader(cx));
        let scale = self.color.collection(cx);
        let brightness = if self.in_lumens { lumens } else { candelas };
        let wanted: Vec<usize> = (0..cx.particles().len()).filter(|&i| range.at(cx, i) > 0.0 && brightness.at(cx, i) != 0.0).collect();
        state.slots.assign(cx, wanted.iter().copied(), |_| true);
        let old: HashMap<_, _> = state.lit.drain(..).collect();
        for i in wanted {
            let id = cx.particles().int(Attribute::ID, i);
            if !state.slots.has(id) || self.barn {
                continue;
            }
            // Read only here, which matters when it draws.
            let towards = match self.towards {
                Towards::Angles => [0.0; 3],
                Towards::Normal => normal.at(cx, i),
                Towards::Target => target.at(cx, i),
            };
            let cx = &*cx;
            let p = cx.particles();
            let outer = angle(outer.at(cx, i), 180.0);
            let inner = angle(inner.at(cx, i), outer);
            let Some(strength) = strength(self.in_lumens, brightness.at(cx, i), [inner, outer]) else {
                // Its light stays as it was.
                state.lit.extend(old.get(&id).map(|r| (id, *r)));
                continue;
            };
            let position = p.vector(Attribute::POSITION, i);
            let range = range.at(cx, i);
            let color = shine(tinted(p.vector(Attribute::TINT, i).map(byte), self.blend, scale), p.float(Attribute::ALPHA, i), strength);
            let color = match &self.settings.style {
                Some(name) => math::mul(color, cx.light_style(name, style_time.at(cx, i))),
                None => color,
            };
            let direction = match self.towards {
                Towards::Angles => facing(p, i),
                Towards::Normal => math::unit(towards),
                Towards::Target => math::unit(math::sub(towards, position)),
            };
            let fade = (1.0 - skirt.at(cx, i)) * range;
            let radius = if self.settings.sphere { radius.at(cx, i) } else { 0.0 };
            state.lit.push((id, OmniRecord { position, range, color, direction, fade, radius, cone: [inner, outer.max(1.0)] }));
        }
    }

    fn draw(&self, state: &Lights, _cx: &mut DrawCx<'_>, out: &mut OmniBatch) {
        out.records.extend(state.lit.iter().map(|l| l.1));
    }
}

// Not rounded, and what is outside 0 to 1 wraps.
fn byte(v: f32) -> u8 {
    truncate(v * 255.0) as u8
}
