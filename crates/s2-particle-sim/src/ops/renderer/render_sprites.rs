// Draws each particle as a flat square.
use s2_particle_sim::draw::{linear, DrawCx, Look, Orientation, Outline, Scales, Seen, SoftEdges, Sort, SpriteBatch, SpriteParams, SpriteSettings};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RenderSprites",
    list: List::Renderers,
    engine: &[0x2D4710, 0x2D70A0, 0x2CB730, 0x2C6520, 0x2D22F0, 0x2CA9C0, 0x028B90],
    notes: &[],
    build,
};

struct Sprites {
    look: Look,
    seen: Option<Seen>,
    camera_bias: f32,
    yaw_with_normal: bool,
    raw_sequences: bool,
    outline: Option<Outline>,
    soft_edges: Option<SoftEdges>,
    sequence: FloatValue,
    size: [FloatValue; 4],
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let look = Look::new(b, true)?;
    // The point is only named to those who ask which points an effect uses (`358F50`).
    b.ignore(&["m_flSubPixelAAScale", "m_nOrientationControlPoint"]);
    let yaw_with_normal = b.bool("m_bUseYawWithNormalAligned")?;
    let (seen, camera_bias) = Seen::new(b)?;
    let whole = look.settings().alpha_reference.is_none();
    Ok(Built::renderer(Sprites {
        look,
        seen,
        camera_bias,
        yaw_with_normal,
        raw_sequences: b.bool_or("m_bSequenceNumbersAreRawSequenceIndices", false)?,
        outline: outline(b)?.filter(|_| whole),
        soft_edges: soft_edges(b)?.filter(|_| whole),
        sequence: b.float_input_or("m_nSequenceOverride", -1.0)?,
        size: [
            b.float_input_or("m_flMinSize", 0.0)?,
            b.float_input_or("m_flMaxSize", 5000.0)?,
            b.float_input_or("m_flStartFadeSize", 1e8)?,
            b.float_input_or("m_flEndFadeSize", 2e8)?,
        ],
    }))
}

// 2D22F0
fn outline(b: &mut Build<'_>) -> Result<Option<Outline>, BuildError> {
    let outline = Outline {
        color: b.color("m_OutlineColor")?.rgb.map(linear),
        alpha: b.int("m_nOutlineAlpha")? as f32 / 255.0,
        start0: b.float("m_flOutlineStart0")?,
        start1: b.float("m_flOutlineStart1")?,
        end0: b.float("m_flOutlineEnd0")?,
        end1: b.float("m_flOutlineEnd1")?,
    };
    Ok(b.bool("m_bOutline")?.then_some(outline))
}

fn soft_edges(b: &mut Build<'_>) -> Result<Option<SoftEdges>, BuildError> {
    let edges = SoftEdges { start: b.float("m_flEdgeSoftnessStart")?, end: b.float("m_flEdgeSoftnessEnd")? };
    // The first without the second changes nothing in the shader.
    let [distance, soft] = [b.bool("m_bDistanceAlpha")?, b.bool("m_bSoftEdges")?];
    Ok((distance && soft).then_some(edges))
}

impl Sprites {
    fn shows_normal(&self) -> bool {
        matches!(self.look.settings().orientation, Orientation::ParticleNormal | Orientation::ScreenAlignToNormal)
    }
}

impl Renderer for Sprites {
    type Batch = SpriteBatch;
    type State = ();

    fn access(&self) -> Access {
        let mut reads = self.look.reads().with(Attribute::YAW).with(Attribute::PITCH);
        if self.shows_normal() {
            reads |= Attribute::NORMAL.set();
        }
        Access { reads, keep_order: self.look.settings().sort == Sort::CreationTime, ..Access::default() }
    }

    fn settings(&self) -> SpriteSettings {
        let (outline, soft_edges, camera_bias) = (self.outline, self.soft_edges, self.camera_bias);
        let mut settings = SpriteSettings { outline, soft_edges, camera_bias, ..self.look.settings().clone() };
        // `F_NORMAL_MAP` turns `F_REFRACT` off.
        if settings.normal_map.is_some() {
            settings.refraction = None;
        }
        settings
    }

    fn draw(&self, (): &(), cx: &mut DrawCx<'_>, out: &mut SpriteBatch) {
        let sequence = truncate(self.sequence.collection(cx));
        let [min_size, max_size, start_fade_size, end_fade_size] = self.size.each_ref().map(|v| v.collection(cx));
        out.params = SpriteParams { min_size, max_size, start_fade_size, end_fade_size, ..self.look.params(cx, &mut out.textures) };
        // With a map of normals the light counts in every blend mode (`2D38B0` and the shader).
        out.lit = self.look.is_lit(&out.params) || self.look.settings().normal_map.is_some() && out.params.diffuse != 0.0;
        out.raw_sequences = self.raw_sequences;
        let scales = Scales {
            sequence: Some(sequence).filter(|n| *n != -1),
            normal: self.shows_normal(),
            yaw: self.yaw_with_normal || !self.shows_normal(),
            seen: self.seen.as_ref().map_or([1.0; 2], |s| s.scales(cx)),
            ..self.look.scales(cx)
        };
        out.records.extend((0..cx.particles().len()).map(|i| cx.record(i, &scales)));
    }
}
