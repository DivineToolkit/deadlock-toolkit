use super::{
    AlphaReference, Animation, BlendMode, DrawCx, Factor, Feathering, MotionVectors, NormalMap, Orientation, Refraction, Scales, Sort, SpriteParams,
    SpriteSettings, SpriteTexture, TextureFactors, TextureParams,
};
use crate::attribute::{Attribute, AttributeSet};
use crate::op::{Build, BuildError};
use crate::value::{FloatValue, VectorValue};

/// The fields sprites, ropes and trails share. Those of `CBaseRendererSource2` have the defaults of its constructor,
/// `2C6520`.
pub struct Look {
    settings: SpriteSettings,
    radius_scale: FloatValue,
    alpha_scale: FloatValue,
    roll_scale: FloatValue,
    color_scale: VectorValue,
    color_blend: i64,
    alpha2: Attribute,
    center: [FloatValue; 2],
    hsv_point: Option<usize>,
    self_illum: FloatValue,
    diffuse: FloatValue,
    add_self: FloatValue,
    desaturation: FloatValue,
    overbright: FloatValue,
    refract_amount: FloatValue,
    alpha_to: [FloatValue; 2],
    alpha_softness: FloatValue,
    feather: [FloatValue; 3],
    depth_bias: FloatValue,
    motion_scale: [FloatValue; 2],
    textures: Vec<TextureInputs>,
}

/// The kind of a texture entry that is no layer but bends the light.
const NORMAL_MAP: i64 = 5;

/// Another: how a sheet moves between two frames.
const MOTION: i64 = 6;

struct TextureInputs {
    blend: FloatValue,
    scale: [FloatValue; 2],
    offset: [FloatValue; 2],
    rotation: FloatValue,
    zoom: FloatValue,
    distortion: FloatValue,
}

impl Look {
    /// `moves` for sprites, which pass motion vectors on.
    pub fn new(b: &mut Build<'_>, moves: bool) -> Result<Look, BuildError> {
        let color_blend = b.choice_or("m_nColorBlendType", 0)?;
        let overbright = b.float_input_or("m_flOverbrightFactor", 1.0)?;
        let settings = settings(b, &overbright)?;
        let strength = b.float_or("m_flBumpStrength", 1.0)?;
        // Times this the vectors count (`2CCF49`); they are 1 when the file says nothing (`2C6520`).
        let motion_scale = [b.float_input_or("m_flMotionVectorScaleU", 1.0)?, b.float_input_or("m_flMotionVectorScaleV", 1.0)?];
        let is_still = motion_scale.iter().all(|v| v.literal() == Some(0.0));
        // The engine's list of colour textures has nothing else (`2CD270`).
        let entries = b.objects("m_vecTexturesInput", |b| texture(b, moves || is_still))?;
        let (colors, others): (Vec<_>, Vec<_>) = entries.into_iter().flatten().partition(|(t, _)| t.kind < NORMAL_MAP);
        let (textures, texture_inputs): (Vec<SpriteTexture>, _) = colors.into_iter().unzip();
        // 2C8160
        let named = |t: &SpriteTexture| t.kind == MOTION && t.name.is_some();
        let motion = others.iter().map(|(t, _)| t).find(|t| named(t)).and_then(|t| t.name.clone()).filter(|_| moves && !is_still);
        // 2C88D0
        let normal_map = others.into_iter().filter(|(t, _)| t.kind == NORMAL_MAP).find_map(|(t, _)| {
            let texture = t.name.or_else(|| t.gradient.is_some().then(String::new))?;
            Some(NormalMap { texture, gradient: t.gradient, strength })
        });
        // 2CFA80
        let crops = match b.choice_or("m_nCropTextureOverride", -1)? {
            -1 => textures.iter().skip(1).all(|t| t.kind == 2),
            forced => forced == 1,
        };
        unsupported(b)?;
        Ok(Look {
            settings: SpriteSettings { textures, normal_map, motion: motion.map(|texture| MotionVectors { texture }), crops, ..settings },
            radius_scale: b.float_input_or("m_flRadiusScale", 1.0)?,
            alpha_scale: b.float_input_or("m_flAlphaScale", 1.0)?,
            roll_scale: b.float_input_or("m_flRollScale", 1.0)?,
            color_blend,
            color_scale: b.vector_input_or("m_vecColorScale", [1.0; 3])?,
            alpha2: b.attribute_or("m_nAlpha2Field", Attribute::ALPHA2)?,
            center: [b.float_input_or("m_flCenterXOffset", 0.0)?, b.float_input_or("m_flCenterYOffset", 0.0)?],
            self_illum: b.float_input_or("m_flSelfIllumAmount", 0.0)?,
            diffuse: b.float_input_or("m_flDiffuseAmount", 1.0)?,
            add_self: b.float_input_or("m_flAddSelfAmount", 0.0)?,
            desaturation: b.float_input_or("m_flDesaturation", 0.0)?,
            overbright,
            refract_amount: b.float_input_or("m_flRefractAmount", 1.0)?,
            alpha_to: [b.float_input_or("m_flSourceAlphaValueToMapToZero", 0.0)?, b.float_input_or("m_flSourceAlphaValueToMapToOne", 1.0)?],
            alpha_softness: b.float_input_or("m_flAlphaReferenceSoftness", 0.0)?,
            feather: [
                b.float_input_or("m_flFeatheringMinDist", 0.0)?,
                b.float_input_or("m_flFeatheringMaxDist", 15.0)?,
                b.float_input_or("m_flFeatheringFilter", 0.0)?,
            ],
            depth_bias: b.float_input_or("m_flDepthBias", 0.0)?,
            motion_scale,
            hsv_point: usize::try_from(b.int_or("m_nHSVShiftControlPoint", -1)?).ok().map(|p| p.min(63)),
            textures: texture_inputs,
        })
    }

    /// The fixed settings, those of a sprite renderer.
    pub fn settings(&self) -> &SpriteSettings {
        &self.settings
    }

    /// What every one of the classes reads.
    pub fn reads(&self) -> AttributeSet {
        [
            Attribute::POSITION,
            Attribute::LIFETIME,
            Attribute::RADIUS,
            Attribute::ROTATION,
            Attribute::TINT,
            Attribute::ALPHA,
            Attribute::CREATION_TIME,
            Attribute::SEQUENCE,
            Attribute::SEQUENCE1,
            Attribute::EXTRA_DATA1,
            Attribute::EXTRA_DATA2,
        ]
        .into_iter()
        .fold(self.alpha2.set(), |set, a| set.with(a))
    }

    /// This frame's values, without the four sizes, and one entry for each texture.
    pub fn params(&self, cx: &mut DrawCx<'_>, textures: &mut Vec<TextureParams>) -> SpriteParams {
        let hsv_shift = self.hsv_point.map_or([0.0; 3], |p| cx.points().get(p).position);
        let mut get = |f: &FloatValue| f.collection(cx);
        let params = SpriteParams {
            self_illum: get(&self.self_illum),
            diffuse: get(&self.diffuse),
            overbright: get(&self.overbright),
            add_self: get(&self.add_self),
            refract_amount: get(&self.refract_amount),
            desaturation: get(&self.desaturation),
            center_offset: self.center.each_ref().map(&mut get),
            depth_bias: get(&self.depth_bias),
            feather_min: get(&self.feather[0]),
            feather_max: get(&self.feather[1]),
            feather_filter: get(&self.feather[2]),
            alpha_to_zero: get(&self.alpha_to[0]),
            alpha_to_one: get(&self.alpha_to[1]),
            alpha_softness: get(&self.alpha_softness),
            motion_scale: self.motion_scale.each_ref().map(&mut get),
            hsv_shift,
            ..SpriteParams::default()
        };
        textures.extend(self.textures.iter().map(|t| TextureParams {
            blend: get(&t.blend),
            scale: t.scale.each_ref().map(&mut get),
            offset: t.offset.each_ref().map(&mut get),
            rotation: get(&t.rotation),
            zoom: get(&t.zoom),
            distortion: get(&t.distortion),
        }));
        params
    }

    /// Whether the light of the scene falls on it.
    pub fn is_lit(&self, params: &SpriteParams) -> bool {
        params.diffuse != 0.0 && self.settings.blend != BlendMode::Mod2x && self.settings.refraction.is_none()
    }

    /// What it multiplies into its records, with the sequences as they are and without normals.
    pub fn scales(&self, cx: &mut DrawCx<'_>) -> Scales {
        Scales {
            alpha: self.alpha_scale.collection(cx),
            radius: self.radius_scale.collection(cx),
            roll: self.roll_scale.collection(cx),
            color: self.color_scale.collection(cx),
            blend: self.color_blend,
            sequence: None,
            alpha2: self.alpha2,
            normal: false,
            yaw: true,
            seen: [1.0; 2],
        }
    }
}

fn orientation(b: &mut Build<'_>) -> Result<Orientation, BuildError> {
    Ok(match b.choice_or("m_nOrientationType", 0)? {
        1 => Orientation::ScreenZAligned,
        2 => Orientation::WorldZAligned,
        3 => Orientation::ParticleNormal,
        4 => Orientation::ScreenAlignToNormal,
        5.. => Orientation::Full3Axis,
        _ => Orientation::ScreenAligned,
    })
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
    let animation = match b.choice_or("m_nAnimationType", 0)? {
        // Older systems always play at a fixed rate.
        _ if b.definition().behavior_version < 10 => Animation::FixedRate,
        1 => Animation::FitLifetime,
        2 => Animation::ManualFrames,
        _ => Animation::FixedRate,
    };
    // `2D1AE0`: with that mode the test stays as it is.
    let tests = [b.bool_or("m_bDisableZBuffering", false)?, b.bool_or("m_bReverseZBuffering", false)?];
    let [off, reversed] = tests.map(|on| on && blend != BlendMode::Lighten);
    Ok(SpriteSettings {
        blend,
        orientation: orientation(b)?,
        sort: if b.choice_or("m_nSortMethod", 0)? == 1 { Sort::CreationTime } else { Sort::Nearest },
        textures: Vec::new(),
        normal_map: None,
        motion: None,
        refraction: refraction(b)?,
        crops: true,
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
        disable_depth_test: off,
        reverse_depth_test: reversed && !off,
        only_in_glow: b.bool_or("m_bOnlyRenderInEffectsBloomPass", false)?,
        alpha_reference: alpha_reference(b)?,
        outline: None,
        soft_edges: None,
        camera_bias: 0.0,
    })
}

fn refraction(b: &mut Build<'_>) -> Result<Option<Refraction>, BuildError> {
    let settings = Refraction {
        solid: b.bool_or("m_bRefractSolid", false)?,
        blur_radius: b.int_or("m_nRefractBlurRadius", 0)?,
        blur_box: b.choice_or("m_nRefractBlurType", 0)? != 0,
    };
    Ok(b.bool_or("m_bRefract", false)?.then_some(settings))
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

/// `None` for an entry that is off. `moves` when motion vectors are passed on or move nothing.
fn texture(b: &mut Build<'_>, moves: bool) -> Result<Option<(SpriteTexture, TextureInputs)>, BuildError> {
    let enabled = b.bool("m_bEnabled")?;
    if !enabled {
        let all: Vec<&str> = s2_particle::schema::schema().fields("TextureGroup_t").into_iter().map(|(_, f)| f.name).collect();
        b.ignore(&all);
        return Ok(None);
    }
    let gradient = b.gradient_texels("m_Gradient")?;
    let gradient = b.bool("m_bReplaceTextureWithGradient")?.then(|| Box::new(gradient));
    let kind = b.choice("m_nTextureType")?;
    // Beyond the vectors is light that was worked out before.
    b.expect("m_nTextureType", kind < MOTION || kind == MOTION && moves);
    b.expect("m_bReplaceTextureWithGradient", kind <= NORMAL_MAP || gradient.is_none());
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
    for off in ["m_bOnlyRenderInEffectsWaterPass", "m_bOnlyRenderInEffecsGameOverlay"] {
        b.expect_false(off)?;
    }
    let shader = b.choice_or("m_nShaderType", 0)?;
    b.expect("m_nShaderType", shader == 0);
    // Without a name nothing is asked of the stencil (`2CFA80`).
    for name in ["m_stencilTestID", "m_stencilWriteID"] {
        let id = b.text_or(name, String::new())?;
        b.expect(name, id.is_empty());
    }
    b.ignore(&["m_bStencilTestExclude", "m_bWriteStencilOnDepthPass", "m_bWriteStencilOnDepthFail"]);
    // Bits the shader is given (`2D1AE0`) and none of its programs tests.
    b.ignore(&["m_bTintByFOW", "m_bTintByGlobalLight", "m_bMaxLuminanceBlendingSequence0"]);
    // How much of the map's fog lies on it (`2CB730`), and nothing here has fog. An amount that is no number may draw one.
    b.ignore(&["m_nFogType"]);
    // It is read like any input, as the engine stores what each of them asks for: new ids for some random ones.
    let fog = b.float_input_or("m_flFogAmount", 1.0)?;
    b.expect("m_flFogAmount", fog.literal().is_some());
    let lighting = b.int_or("m_nLightingControlPoint", -1)?;
    b.expect("m_nLightingControlPoint", lighting == -1);
    // Fields of effects that are off, that no shader reads, or that only change the speed.
    b.ignore(&["m_bRefract2Passes", "m_flDiffuseClamp", "m_bSaturateColorPreAlphaBlend", "m_bUseMixedResolutionRendering", "m_bCannotBeRefracted"]);
    Ok(())
}
