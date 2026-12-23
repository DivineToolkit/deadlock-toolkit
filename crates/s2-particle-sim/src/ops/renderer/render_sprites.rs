// Draws each particle as a flat square.
use s2_particle_sim::draw::{
    AlphaReference, Animation, BlendMode, DrawCx, Factor, Feathering, Orientation, Sort, SpriteBatch, SpriteParams, SpriteSettings, SpriteTexture,
    TextureFactors, TextureParams,
};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RenderSprites", list: List::Renderers, engine: &[0x2D4710, 0x2D70A0, 0x2CB730, 0x2C6520], notes: &[], build };

struct Sprites {
    settings: SpriteSettings,
    inputs: Inputs,
    textures: Vec<TextureInputs>,
}

struct Inputs {
    radius_scale: FloatValue,
    alpha_scale: FloatValue,
    roll_scale: FloatValue,
    color_scale: VectorValue,
    alpha2: Attribute,
    sequence: FloatValue,
    center: [FloatValue; 2],
    self_illum: FloatValue,
    diffuse: FloatValue,
    add_self: FloatValue,
    desaturation: FloatValue,
    overbright: FloatValue,
    alpha_to: [FloatValue; 2],
    alpha_softness: FloatValue,
    feather: [FloatValue; 3],
    depth_bias: FloatValue,
    size: [FloatValue; 4],
}

struct TextureInputs {
    blend: FloatValue,
    scale: [FloatValue; 2],
    offset: [FloatValue; 2],
    rotation: FloatValue,
    zoom: FloatValue,
    distortion: FloatValue,
}

// Defaults of the base class's fields are those of its constructor, `2C6520`.
fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let inputs = Inputs {
        radius_scale: b.float_input_or("m_flRadiusScale", 1.0)?,
        alpha_scale: b.float_input_or("m_flAlphaScale", 1.0)?,
        roll_scale: b.float_input_or("m_flRollScale", 1.0)?,
        color_scale: b.vector_input_or("m_vecColorScale", [1.0; 3])?,
        alpha2: b.attribute_or("m_nAlpha2Field", Attribute::ALPHA2)?,
        center: [b.float_input_or("m_flCenterXOffset", 0.0)?, b.float_input_or("m_flCenterYOffset", 0.0)?],
        self_illum: b.float_input_or("m_flSelfIllumAmount", 0.0)?,
        diffuse: b.float_input_or("m_flDiffuseAmount", 1.0)?,
        add_self: b.float_input_or("m_flAddSelfAmount", 0.0)?,
        desaturation: b.float_input_or("m_flDesaturation", 0.0)?,
        overbright: b.float_input_or("m_flOverbrightFactor", 1.0)?,
        alpha_to: [b.float_input_or("m_flSourceAlphaValueToMapToZero", 0.0)?, b.float_input_or("m_flSourceAlphaValueToMapToOne", 1.0)?],
        alpha_softness: b.float_input_or("m_flAlphaReferenceSoftness", 0.0)?,
        feather: [
            b.float_input_or("m_flFeatheringMinDist", 0.0)?,
            b.float_input_or("m_flFeatheringMaxDist", 15.0)?,
            b.float_input_or("m_flFeatheringFilter", 0.0)?,
        ],
        depth_bias: b.float_input_or("m_flDepthBias", 0.0)?,
        sequence: b.float_input_or("m_nSequenceOverride", -1.0)?,
        size: [
            b.float_input_or("m_flMinSize", 0.0)?,
            b.float_input_or("m_flMaxSize", 5000.0)?,
            b.float_input_or("m_flStartFadeSize", 1e8)?,
            b.float_input_or("m_flEndFadeSize", 2e8)?,
        ],
    };
    let color_blend = b.choice_or("m_nColorBlendType", 0)?;
    b.expect("m_nColorBlendType", color_blend == 0);
    let settings = settings(b, &inputs.overbright)?;
    let entries = b.objects("m_vecTexturesInput", texture)?;
    let (textures, texture_inputs) = entries.into_iter().flatten().unzip();
    unsupported(b)?;
    Ok(Built::renderer(Sprites { settings: SpriteSettings { textures, ..settings }, inputs, textures: texture_inputs }))
}

fn settings(b: &mut Build<'_>, overbright: &FloatValue) -> Result<SpriteSettings, BuildError> {
    let blend = match b.choice_or("m_nOutputBlendMode", 0)? {
        1 => BlendMode::Add,
        2 => BlendMode::BlendAdd,
        3 => BlendMode::HalfBlendAdd,
        4 => BlendMode::NegHalfBlendAdd,
        // The engine turns it into the plain mode when it loads (`2C88D0`).
        5 if overbright.literal().is_some_and(|v| v > 1.0) => BlendMode::Alpha,
        5 => BlendMode::Mod2x,
        6 => BlendMode::Lighten,
        _ => BlendMode::Alpha,
    };
    let orientation = match b.choice("m_nOrientationType")? {
        1 => Orientation::ScreenZAligned,
        2 => Orientation::WorldZAligned,
        3 => Orientation::ParticleNormal,
        4 => Orientation::ScreenAlignToNormal,
        5 => Orientation::Full3Axis,
        _ => Orientation::ScreenAligned,
    };
    let animation = match b.choice_or("m_nAnimationType", 0)? {
        // Older systems always play at a fixed rate.
        _ if b.definition().behavior_version < 10 => Animation::FixedRate,
        1 => Animation::FitLifetime,
        2 => Animation::ManualFrames,
        _ => Animation::FixedRate,
    };
    // What the records lack for these two.
    b.expect("m_nAnimationType", animation == Animation::FixedRate);
    Ok(SpriteSettings {
        blend,
        orientation,
        sort: if b.choice_or("m_nSortMethod", 0)? == 1 { Sort::CreationTime } else { Sort::Nearest },
        textures: Vec::new(),
        gamma_correct_colors: b.bool_or("m_bGammaCorrectVertexColors", true)?,
        animation,
        animation_rate: b.float_or("m_flAnimationRate", 0.1)?,
        animate_in_fps: b.bool_or("m_bAnimateInFPS", false)?,
        blend_frames: b.bool_or("m_bBlendFramesSeq0", true)?,
        start_fade_dot: b.float("m_flStartFadeDot")?,
        end_fade_dot: b.float("m_flEndFadeDot")?,
        feathering: match b.choice_or("m_nFeatheringMode", 0)? {
            1 => Feathering::Optional,
            2 => Feathering::Required,
            _ => Feathering::Off,
        },
        disable_depth_test: b.bool_or("m_bDisableZBuffering", false)?,
        alpha_reference: alpha_reference(b)?,
    })
}

// 2CB730, near its end
fn alpha_reference(b: &mut Build<'_>) -> Result<Option<AlphaReference>, BuildError> {
    let [reference, window] = [factor(b, "m_nPerParticleAlphaReference")?, factor(b, "m_nPerParticleAlphaRefWindow")?];
    let kind = b.choice_or("m_nAlphaReferenceType", 0)?;
    Ok((reference != Factor(0)).then_some(AlphaReference { reference, window, opaque_texture: matches!(kind, 1 | 3), opaque_particle: matches!(kind, 2 | 3) }))
}

fn factor(b: &mut Build<'_>, field: &str) -> Result<Factor, BuildError> {
    Ok(Factor(b.choice_or(field, 0)?.try_into().unwrap_or(0)))
}

/// `None` for an entry that is off.
fn texture(b: &mut Build<'_>) -> Result<Option<(SpriteTexture, TextureInputs)>, BuildError> {
    let enabled = b.bool("m_bEnabled")?;
    if !enabled {
        let all: Vec<&str> = s2_particle::schema::schema().fields("TextureGroup_t").into_iter().map(|(_, f)| f.name).collect();
        b.ignore(&all);
        return Ok(None);
    }
    let gradient = b.gradient_texels("m_Gradient")?;
    let gradient = b.bool("m_bReplaceTextureWithGradient")?.then(|| Box::new(gradient));
    let kind = b.choice("m_nTextureType")?;
    // Normal maps, motion vectors and light that was worked out before.
    b.expect("m_nTextureType", kind < 5);
    let mut entry = SpriteTexture {
        name: b.resource("m_hTexture")?.filter(|_| gradient.is_none()),
        gradient,
        kind,
        channels: b.choice("m_nTextureChannels")?,
        blend_mode: b.choice("m_nTextureBlendMode")?,
        randomize_offsets: false,
        clamp_uvs: false,
        factors: TextureFactors::default(),
    };
    let blend = b.float_input_or("m_flTextureBlend", 1.0)?;
    let inputs = b.object("m_TextureControls", |b| {
        entry.randomize_offsets = b.bool("m_bRandomizeOffsets")?;
        entry.clamp_uvs = b.bool("m_bClampUVs")?;
        entry.factors = TextureFactors {
            blend: factor(b, "m_nPerParticleBlend")?,
            scale: factor(b, "m_nPerParticleScale")?,
            offset: [factor(b, "m_nPerParticleOffsetU")?, factor(b, "m_nPerParticleOffsetV")?],
            rotation: factor(b, "m_nPerParticleRotation")?,
            zoom: factor(b, "m_nPerParticleZoom")?,
            distortion: factor(b, "m_nPerParticleDistortion")?,
        };
        Ok(TextureInputs {
            blend: blend.clone(),
            scale: [b.float_input_or("m_flFinalTextureScaleU", 1.0)?, b.float_input_or("m_flFinalTextureScaleV", 1.0)?],
            offset: [b.float_input_or("m_flFinalTextureOffsetU", 0.0)?, b.float_input_or("m_flFinalTextureOffsetV", 0.0)?],
            rotation: b.float_input_or("m_flFinalTextureUVRotation", 0.0)?,
            zoom: b.float_input_or("m_flZoomScale", 1.0)?,
            distortion: b.float_input_or("m_flDistortion", 1.0)?,
        })
    })?;
    Ok(Some((entry, inputs)))
}

/// Fields that change the picture and are not passed on, each with the value for which it does nothing.
fn unsupported(b: &mut Build<'_>) -> Result<(), BuildError> {
    for off in [
        "m_bRefract",
        "m_bRefractSolid",
        "m_bRefract2Passes",
        "m_bOnlyRenderInEffectsBloomPass",
        "m_bOnlyRenderInEffectsWaterPass",
        "m_bOnlyRenderInEffecsGameOverlay",
        "m_bReverseZBuffering",
        "m_bTintByFOW",
        "m_bTintByGlobalLight",
        "m_bMaxLuminanceBlendingSequence0",
        "m_bStencilTestExclude",
        "m_bWriteStencilOnDepthPass",
        "m_bWriteStencilOnDepthFail",
    ] {
        b.expect_false(off)?;
    }
    for (field, none) in [("m_nShaderType", 0), ("m_nCropTextureOverride", -1), ("m_nFogType", 0)] {
        let v = b.choice_or(field, none)?;
        b.expect(field, v == none);
    }
    for field in ["m_nLightingControlPoint", "m_nHSVShiftControlPoint"] {
        let v = b.int_or(field, -1)?;
        b.expect(field, v == -1);
    }
    // Fields of effects that are off, that no shader reads, or that only change the speed.
    b.ignore(&[
        "m_flRefractAmount",
        "m_nRefractBlurRadius",
        "m_nRefractBlurType",
        "m_flSubPixelAAScale",
        "m_flDiffuseClamp",
        "m_bSaturateColorPreAlphaBlend",
        "m_bUseMixedResolutionRendering",
        "m_bCannotBeRefracted",
    ]);
    Ok(())
}

impl Sprites {
    fn shows_normal(&self) -> bool {
        matches!(self.settings.orientation, Orientation::ParticleNormal | Orientation::ScreenAlignToNormal)
    }
}

impl Renderer for Sprites {
    type Batch = SpriteBatch;
    type State = ();

    fn access(&self) -> Access {
        let mut reads = self.inputs.alpha2.set() | Attribute::EXTRA_DATA1.set() | Attribute::EXTRA_DATA2.set() | Attribute::YAW.set() | Attribute::PITCH.set();
        if self.shows_normal() {
            reads |= Attribute::NORMAL.set();
        }
        for a in [
            Attribute::POSITION,
            Attribute::LIFETIME,
            Attribute::RADIUS,
            Attribute::ROTATION,
            Attribute::TINT,
            Attribute::ALPHA,
            Attribute::CREATION_TIME,
            Attribute::SEQUENCE,
            Attribute::SEQUENCE1,
        ] {
            reads |= a.set();
        }
        Access { reads, keep_order: self.settings.sort == Sort::CreationTime, ..Access::default() }
    }

    fn settings(&self) -> SpriteSettings {
        self.settings.clone()
    }

    fn draw(&self, (): &(), cx: &mut DrawCx<'_>, out: &mut SpriteBatch) {
        let v = &self.inputs;
        let mut get = |f: &FloatValue| f.collection(cx);
        let override_ = truncate(get(&v.sequence));
        out.params = SpriteParams {
            self_illum: get(&v.self_illum),
            diffuse: get(&v.diffuse),
            overbright: get(&v.overbright),
            add_self: get(&v.add_self),
            desaturation: get(&v.desaturation),
            min_size: get(&v.size[0]),
            max_size: get(&v.size[1]),
            start_fade_size: get(&v.size[2]),
            end_fade_size: get(&v.size[3]),
            center_offset: v.center.each_ref().map(&mut get),
            depth_bias: get(&v.depth_bias),
            feather_min: get(&v.feather[0]),
            feather_max: get(&v.feather[1]),
            feather_filter: get(&v.feather[2]),
            alpha_to_zero: get(&v.alpha_to[0]),
            alpha_to_one: get(&v.alpha_to[1]),
            alpha_softness: get(&v.alpha_softness),
        };
        out.lit = out.params.diffuse != 0.0 && self.settings.blend != BlendMode::Mod2x;
        out.textures.extend(self.textures.iter().map(|t| TextureParams {
            blend: get(&t.blend),
            scale: t.scale.each_ref().map(&mut get),
            offset: t.offset.each_ref().map(&mut get),
            rotation: get(&t.rotation),
            zoom: get(&t.zoom),
            distortion: get(&t.distortion),
        }));
        let scales = s2_particle_sim::draw::Scales {
            alpha: get(&v.alpha_scale),
            radius: get(&v.radius_scale),
            roll: get(&v.roll_scale),
            color: v.color_scale.collection(cx),
            sequence: Some(override_).filter(|n| *n != -1),
            alpha2: v.alpha2,
            normal: self.shows_normal(),
        };
        out.records.extend((0..cx.particles().len()).map(|i| cx.record(i, &scales)));
    }
}
