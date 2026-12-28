// Draws each particle as a straight band along its movement.
use s2_particle_sim::draw::{scaled, DrawCx, Look, Orientation, Sort, SpriteParams, StripBatch, StripPoint, StripRecord, StripSettings, StripTexture};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RenderTrails",
    list: List::Renderers,
    engine: &[0x2DCE00, 0x34CCD0, 0x34DDA0, 0x3339A0, 0x332D90, 0x2D9AF0, 0x2DA0C0],
    notes: &[],
    build,
};

struct Trails {
    look: Look,
    settings: StripSettings,
    keep_order: bool,
    size: [f32; 2],
    fade_size: [FloatValue; 2],
    length: Length,
    radius_to_length: f32,
    forward: f32,
    /// At the tail, the first point drawn, and at the head.
    ends: [End; 2],
    crop: [Option<Attribute>; 2],
    flips: bool,
}

struct Length {
    /// The trail goes from here to the particle.
    from: Attribute,
    /// Whether it is by the speed, not by the way of one step.
    per_second: bool,
    scale: f32,
    fade_in: f32,
    min: f32,
    max: f32,
}

struct End {
    radius: FloatValue,
    color: VectorValue,
    alpha: FloatValue,
}

// The defaults are those of the constructor, `2DA0C0`.
fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let look = Look::new(b, false)?;
    b.ignore_unwatched()?;
    // The point is only named to those who ask which points an effect uses (`2D99F0`).
    b.ignore(&["m_flSubPixelAAScale", "m_nOrientationControlPoint"]);
    let from = b.attribute_or("m_nPrevPntSource", Attribute::PREVIOUS_POSITION)?;
    let settings = StripSettings {
        limits_size: b.bool_or("m_bEnableFadingAndClamping", false)?,
        clamp_v: b.bool_or("m_bClampV", false)?,
        ..StripSettings::new(look.settings(), Sort::Nearest, StripTexture::HeadToTail)
    };
    let ends =
        [end(b, "m_flRadiusTaper", "m_vecTailColorScale", "m_flTailAlphaScale")?, end(b, "m_flRadiusHeadTaper", "m_vecHeadColorScale", "m_flHeadAlphaScale")?];
    Ok(Built::renderer(Trails {
        keep_order: look.settings().sort == Sort::CreationTime,
        look,
        settings,
        size: [b.float_or("m_flMinSize", 0.0)?, b.float_or("m_flMaxSize", 2000.0)?],
        fade_size: [b.float_input_or("m_flStartFadeSize", 1000.0)?, b.float_input_or("m_flEndFadeSize", 2000.0)?],
        length: Length {
            from,
            per_second: from == Attribute::PREVIOUS_POSITION && !b.bool_or("m_bIgnoreDT", false)?,
            scale: b.float_or("m_flLengthScale", 1.0)?,
            fade_in: b.float_or("m_flLengthFadeInTime", 0.0)?,
            min: b.float_or("m_flMinLength", 0.0)?,
            max: b.float_or("m_flMaxLength", 2000.0)?,
        },
        radius_to_length: b.float_or("m_flConstrainRadiusToLengthRatio", 1.0)?,
        forward: b.float_or("m_flForwardShift", 0.0)?,
        ends,
        crop: [crop(b, "m_nHorizCropField")?, crop(b, "m_nVertCropField")?],
        flips: b.bool_or("m_bFlipUVBasedOnPitchYaw", false)?,
    }))
}

fn end(b: &mut Build<'_>, radius: &str, color: &str, alpha: &str) -> Result<End, BuildError> {
    let radius = of_particle(b, radius)?;
    Ok(End { radius, color: b.vector_input_or(color, [1.0; 3])?, alpha: of_particle(b, alpha)? })
}

// The engine hands such values out from far to near, whichever particle they are from.
fn of_particle(b: &mut Build<'_>, field: &str) -> Result<FloatValue, BuildError> {
    let v = b.float_input_or(field, 1.0)?;
    b.expect(field, !v.varies());
    Ok(v)
}

fn crop(b: &mut Build<'_>, field: &str) -> Result<Option<Attribute>, BuildError> {
    match b.int_or(field, 19)? {
        -1 | 19 => Ok(None),
        _ => b.attribute(field).map(Some),
    }
}

impl Length {
    /// The length, and the way from the tail to the head (`34DDA0`).
    fn of(&self, cx: &DrawCx<'_>, i: usize, position: Vec3) -> (f32, Vec3) {
        let p = cx.particles();
        let dt = cx.time().dt;
        let scale = if self.per_second && dt != 0.0 { 1.0 / dt * self.scale } else { self.scale };
        let way = math::sub(position, p.vector(self.from, i));
        let [x, y, z] = way;
        let moved = (z * z + y * y + x * x).sqrt().max(f32::EPSILON);
        let grown = (cx.age(i) * (1.0 / self.fade_in.max(1e-9))).min(1.0);
        let length = (p.float(Attribute::TRAIL_LENGTH, i) * scale * moved * grown).min(self.max).max(self.min);
        let r = cx.reciprocal.of(moved);
        (length, way.map(|v| r * v * length))
    }
}

impl Renderer for Trails {
    type Batch = StripBatch;
    type State = ();

    // `2D9AF0`
    fn access(&self) -> Access {
        let mut reads = self.look.reads().with(Attribute::TRAIL_LENGTH).with(self.length.from);
        for a in self.crop.into_iter().flatten() {
            reads |= a.set();
        }
        if self.settings.orientation == Orientation::ParticleNormal {
            reads |= Attribute::NORMAL.set();
        }
        if self.flips {
            reads |= Attribute::YAW.set() | Attribute::PITCH.set();
        }
        let reach = Reach { max: self.length.max, per_second: self.length.per_second };
        Access { reads, keep_order: self.keep_order, reach: Some(reach), ..Access::default() }
    }

    fn settings(&self) -> StripSettings {
        self.settings.clone()
    }

    fn draw(&self, (): &(), cx: &mut DrawCx<'_>, out: &mut StripBatch) {
        let [start_fade_size, end_fade_size] = self.fade_size.each_ref().map(|v| v.collection(cx));
        let [min_size, max_size] = self.size;
        out.params = SpriteParams { min_size, max_size, start_fade_size, end_fade_size, center_offset: [0.0; 2], ..self.look.params(cx, &mut out.textures) };
        out.lit = self.look.is_lit(&out.params);
        let mut scales = self.look.scales(cx);
        // `2DCE00`
        if scales.radius == 0.0 {
            return;
        }
        if scales.radius < 0.0 {
            scales.radius = 1.0;
        }
        let ends = self.ends.each_ref().map(|e| (e.radius.reader(cx), e.color.collection(cx), e.alpha.reader(cx)));
        let cx = &*cx;
        let p = cx.particles();
        let has_normals = self.settings.orientation == Orientation::ParticleNormal;
        out.records.extend((0..p.len()).map(|i| {
            let r = cx.record(i, &scales);
            let (length, way) = self.length.of(cx, i, r.position);
            let radius = r.radius.min(self.radius_to_length * length);
            let [tail, head] = ends.each_ref().map(|(taper, ..)| radius * taper.at(cx, i));
            let at = |shift: f32, radius: f32| StripPoint { position: math::add(r.position, math::scale(way, self.forward + shift)), radius };
            let upright = |a: Attribute| if self.flips && cx.float(a, i) >= std::f32::consts::PI { 0 } else { 255 };
            StripRecord {
                random: r.random,
                extra1: r.extra1,
                age: r.age,
                extra2: r.extra2,
                sequence: r.sequence,
                colors: ends.each_ref().map(|(_, color, alpha)| {
                    let [red, green, blue, a] = r.color;
                    [scaled(red, color[0]), scaled(green, color[1]), scaled(blue, color[2]), scaled(a, alpha.at(cx, i))]
                }),
                points: [at(-2.0, tail - (head - tail)), at(-1.0, tail), at(0.0, head), at(1.0, head - tail + head)],
                crop: self.crop.map(|a| a.map_or(0, |a| truncate((p.float(a, i) * 0.5).clamp(0.0, 1.0) * 255.0) as u8)),
                upright: [upright(Attribute::YAW), upright(Attribute::PITCH)],
                normals: if has_normals { [p.vector(Attribute::NORMAL, i); 2] } else { Default::default() },
                ..StripRecord::default()
            }
        }));
    }
}
