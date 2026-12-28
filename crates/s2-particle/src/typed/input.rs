//! The four input classes a function reads values through: float, vector, transform and model.

use s2_kv3::{Node, NodeRef, Value as Kv, Version, WireType};

use super::defaults::default_value;
use super::kv::{self, boolean, build_after, integer, is_table, member, number, shape, text, Members};
use super::value::{set, vector, vector_kv};
use super::{Color, Curve, EnumValue, Gradient, Value, ValueError};
use crate::schema::schema;

/// A bias curve applied to a 0..1 value (`m_nBiasType`, `m_flBiasParameter`).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Bias {
    pub kind: EnumValue,
    pub parameter: f64,
}

impl Bias {
    pub fn new(kind: EnumValue, parameter: f64) -> Bias {
        Bias { kind, parameter }
    }
}

/// The fields of `PF_TYPE_PARTICLE_NOISE`. [`Noise::new`] makes one to change.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Noise {
    /// The per-particle vector the noise is sampled at.
    pub position_attribute: i64,
    /// Sampled at this control point's position when there is no particle.
    pub control_point: i64,
    /// `m_flNoiseOutputMin` and `m_flNoiseOutputMax`.
    pub output: [f64; 2],
    pub scale: f64,
    pub offset_rate: [f64; 3],
    pub offset: f64,
    pub octaves: i64,
    pub turbulence: EnumValue,
    pub turbulence_scale: f64,
    pub turbulence_mix: f64,
    pub noise_type: EnumValue,
    pub modifier: EnumValue,
}

impl Noise {
    /// What the engine reads when only the type is stored.
    pub fn new() -> Result<Noise, ValueError> {
        Noise::read(kv::node_ref(&Node::new(WireType::Object, s2_kv3::Val::Object(Members::new()))))
    }

    fn read(n: NodeRef<'_>) -> Result<Noise, ValueError> {
        let number = |k: &str| float_member(n, FLOAT, k);
        let int = |k: &str| int_member(n, FLOAT, k);
        let choice = |k: &str| enum_member(n, FLOAT, k);
        Ok(Noise {
            position_attribute: int("m_nNoiseInputVectorAttribute")?,
            control_point: int("m_nControlPoint")?,
            output: [number("m_flNoiseOutputMin")?, number("m_flNoiseOutputMax")?],
            scale: number("m_flNoiseScale")?,
            offset_rate: vector_member(n, FLOAT, "m_vecNoiseOffsetRate")?,
            offset: number("m_flNoiseOffset")?,
            octaves: int("m_nNoiseOctaves")?,
            turbulence: choice("m_nNoiseTurbulence")?,
            turbulence_scale: number("m_flNoiseTurbulenceScale")?,
            turbulence_mix: number("m_flNoiseTurbulenceMix")?,
            noise_type: choice("m_nNoiseType")?,
            modifier: choice("m_nNoiseModifier")?,
        })
    }
}

/// Where a float input's value comes from (`m_nType`).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum FloatSource {
    /// `PF_TYPE_LITERAL`, or a bare number.
    Literal(f64),
    /// `PF_TYPE_RANDOM_UNIFORM`.
    Random { min: f64, max: f64, mode: EnumValue, seed: i64, sign_flip: bool },
    /// `PF_TYPE_CONTROL_POINT_COMPONENT`: one component of a control point's value.
    ControlPoint { control_point: i64, component: i64 },
    /// `PF_TYPE_INVALID`: not set.
    Invalid,
    /// `PF_TYPE_RANDOM_BIASED`.
    RandomBiased { min: f64, max: f64, mode: EnumValue, seed: i64, sign_flip: bool, bias: Bias },
    /// `PF_TYPE_COLLECTION_AGE`.
    CollectionAge,
    /// `PF_TYPE_ENDCAP_AGE`.
    EndcapAge,
    /// `PF_TYPE_CONTROL_POINT_CHANGE_AGE`.
    ControlPointChangeAge { control_point: i64 },
    /// `PF_TYPE_CONTROL_POINT_SPEED`.
    ControlPointSpeed { control_point: i64 },
    /// `PF_TYPE_CONTROL_POINT_DISTANCE`.
    ControlPointDistance { control_point: i64 },
    /// `PF_TYPE_PARTICLE_NOISE`.
    Noise(Box<Noise>),
    /// `PF_TYPE_PARTICLE_AGE`.
    ParticleAge,
    /// `PF_TYPE_PARTICLE_AGE_NORMALIZED`.
    ParticleAgeNormalized,
    /// `PF_TYPE_PARTICLE_FLOAT`: a scalar attribute.
    ParticleFloat { attribute: i64 },
    /// `PF_TYPE_PARTICLE_INITIAL_FLOAT`: a scalar attribute as it was at birth.
    ParticleInitialFloat { attribute: i64 },
    /// `PF_TYPE_PARTICLE_VECTOR_COMPONENT`.
    ParticleVectorComponent { attribute: i64, component: i64 },
    /// `PF_TYPE_PARTICLE_SPEED`.
    ParticleSpeed,
    /// `PF_TYPE_PARTICLE_NUMBER`.
    ParticleNumber { reverse: bool },
    /// `PF_TYPE_PARTICLE_NUMBER_NORMALIZED`.
    ParticleNumberNormalized,
    /// `PF_TYPE_PARTICLE_ROPE_SEGMENT`: the place in its rope, from the last when reversed.
    RopeSegment { reverse: bool },
    /// `PF_TYPE_PARTICLE_ROPE_SEGMENT_NORMALIZED`.
    RopeSegmentNormalized,
    /// What reading gives for a type no game file uses; its members are reached through the object view. Not for
    /// building a type that has its own variant: only the type would be written.
    Other(EnumValue),
}

/// How the source is mapped to the output (`m_nMapType`). The engine ignores it for literal and random sources.
/// `mode` is `m_nInputMode`: whether the value wraps first.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum FloatMap {
    Direct,
    Mult {
        factor: f64,
    },
    /// `input` is `m_flInput0`/`m_flInput1`, `output` `m_flOutput0`/`m_flOutput1`.
    Remap {
        input: [f64; 2],
        output: [f64; 2],
        mode: EnumValue,
    },
    RemapBiased {
        input: [f64; 2],
        output: [f64; 2],
        mode: EnumValue,
        bias: Bias,
    },
    Curve {
        curve: Curve,
        mode: EnumValue,
    },
    Notched {
        range: [f64; 2],
        outside: f64,
        inside: f64,
    },
    Round {
        kind: EnumValue,
    },
    /// The divisor is `m_flCompareValue`.
    Mod {
        divisor: f64,
    },
    /// What reading gives for a map no game file uses. Not for building one that has its own variant.
    Other(EnumValue),
}

/// A float input (`CParticleFloatInput` and the classes derived from it).
#[derive(Debug, Clone, PartialEq)]
pub struct FloatInput {
    pub source: FloatSource,
    pub map: FloatMap,
}

const FLOAT: &str = "CParticleFloatInput";

impl FloatInput {
    pub fn literal(v: f64) -> FloatInput {
        FloatInput { source: FloatSource::Literal(v), map: FloatMap::Direct }
    }

    /// A bare bool, number or numeric string is a literal (`sub_18038CE70`); a table is read member by member.
    pub(super) fn read(n: NodeRef<'_>) -> Result<FloatInput, ValueError> {
        if !is_table(n) {
            let v = match (boolean(n), number(n), text(n)) {
                (Some(b), _, _) => f64::from(u8::from(b)),
                (_, Some(v), _) => v,
                (_, _, Some(s)) => kv::parse_float(s),
                _ => return Err(shape("a float input", n)),
            };
            return Ok(FloatInput::literal(v));
        }
        let number = |k: &'static str| float_member(n, FLOAT, k);
        let int = |k: &'static str| int_member(n, FLOAT, k);
        let flag = |k: &'static str| bool_member(n, FLOAT, k);
        let choice = |k: &'static str| enum_member(n, FLOAT, k);
        let pair = |a: &'static str, b: &'static str| Ok::<_, ValueError>([number(a)?, number(b)?]);
        let bias = || Ok::<_, ValueError>(Bias { kind: choice("m_nBiasType")?, parameter: number("m_flBiasParameter")? });
        let ty = choice("m_nType")?;
        let source = match ty.value {
            -1 => FloatSource::Invalid,
            0 => FloatSource::Literal(number("m_flLiteralValue")?),
            2 => FloatSource::Random {
                min: number("m_flRandomMin")?,
                max: number("m_flRandomMax")?,
                mode: choice("m_nRandomMode")?,
                seed: int("m_nRandomSeed")?,
                sign_flip: flag("m_bHasRandomSignFlip")?,
            },
            3 => FloatSource::RandomBiased {
                min: number("m_flRandomMin")?,
                max: number("m_flRandomMax")?,
                mode: choice("m_nRandomMode")?,
                seed: int("m_nRandomSeed")?,
                sign_flip: flag("m_bHasRandomSignFlip")?,
                bias: bias()?,
            },
            4 => FloatSource::CollectionAge,
            5 => FloatSource::EndcapAge,
            6 => FloatSource::ControlPoint { control_point: int("m_nControlPoint")?, component: int("m_nVectorComponent")? },
            7 => FloatSource::ControlPointChangeAge { control_point: int("m_nControlPoint")? },
            8 => FloatSource::ControlPointSpeed { control_point: int("m_nControlPoint")? },
            9 => FloatSource::ControlPointDistance { control_point: int("m_nControlPoint")? },
            18 => FloatSource::Noise(Box::new(Noise::read(n)?)),
            19 => FloatSource::ParticleAge,
            20 => FloatSource::ParticleAgeNormalized,
            21 => FloatSource::ParticleFloat { attribute: int("m_nScalarAttribute")? },
            22 => FloatSource::ParticleInitialFloat { attribute: int("m_nScalarAttribute")? },
            23 => FloatSource::ParticleVectorComponent { attribute: int("m_nVectorAttribute")?, component: int("m_nVectorComponent")? },
            25 => FloatSource::ParticleSpeed,
            26 => FloatSource::ParticleNumber { reverse: flag("m_bReverseOrder")? },
            27 => FloatSource::ParticleNumberNormalized,
            28 => FloatSource::RopeSegment { reverse: flag("m_bReverseOrder")? },
            29 => FloatSource::RopeSegmentNormalized,
            _ => FloatSource::Other(ty),
        };
        let map_ty = choice("m_nMapType")?;
        let remap = || Ok::<_, ValueError>((pair("m_flInput0", "m_flInput1")?, pair("m_flOutput0", "m_flOutput1")?, choice("m_nInputMode")?));
        let map = match map_ty.value {
            0 => FloatMap::Direct,
            1 => FloatMap::Mult { factor: number("m_flMultFactor")? },
            2 => {
                let (input, output, mode) = remap()?;
                FloatMap::Remap { input, output, mode }
            }
            3 => {
                let (input, output, mode) = remap()?;
                FloatMap::RemapBiased { input, output, mode, bias: bias()? }
            }
            4 => match effective(n, FLOAT, "m_Curve")? {
                Value::Curve(curve) => FloatMap::Curve { curve, mode: choice("m_nInputMode")? },
                _ => return Err(shape("a curve", n)),
            },
            5 => FloatMap::Notched {
                range: pair("m_flNotchedRangeMin", "m_flNotchedRangeMax")?,
                outside: number("m_flNotchedOutputOutside")?,
                inside: number("m_flNotchedOutputInside")?,
            },
            6 => FloatMap::Round { kind: choice("m_nRoundType")? },
            9 => FloatMap::Mod { divisor: number("m_flCompareValue")? },
            _ => FloatMap::Other(map_ty),
        };
        Ok(FloatInput { source, map })
    }

    fn type_name(&self) -> Result<EnumValue, ValueError> {
        use FloatSource as S;
        let name = match &self.source {
            S::Invalid => "PF_TYPE_INVALID",
            S::Literal(_) => "PF_TYPE_LITERAL",
            S::Random { .. } => "PF_TYPE_RANDOM_UNIFORM",
            S::RandomBiased { .. } => "PF_TYPE_RANDOM_BIASED",
            S::CollectionAge => "PF_TYPE_COLLECTION_AGE",
            S::EndcapAge => "PF_TYPE_ENDCAP_AGE",
            S::ControlPoint { .. } => "PF_TYPE_CONTROL_POINT_COMPONENT",
            S::ControlPointChangeAge { .. } => "PF_TYPE_CONTROL_POINT_CHANGE_AGE",
            S::ControlPointSpeed { .. } => "PF_TYPE_CONTROL_POINT_SPEED",
            S::ControlPointDistance { .. } => "PF_TYPE_CONTROL_POINT_DISTANCE",
            S::Noise(_) => "PF_TYPE_PARTICLE_NOISE",
            S::ParticleAge => "PF_TYPE_PARTICLE_AGE",
            S::ParticleAgeNormalized => "PF_TYPE_PARTICLE_AGE_NORMALIZED",
            S::ParticleFloat { .. } => "PF_TYPE_PARTICLE_FLOAT",
            S::ParticleInitialFloat { .. } => "PF_TYPE_PARTICLE_INITIAL_FLOAT",
            S::ParticleVectorComponent { .. } => "PF_TYPE_PARTICLE_VECTOR_COMPONENT",
            S::ParticleSpeed => "PF_TYPE_PARTICLE_SPEED",
            S::ParticleNumber { .. } => "PF_TYPE_PARTICLE_NUMBER",
            S::ParticleNumberNormalized => "PF_TYPE_PARTICLE_NUMBER_NORMALIZED",
            S::RopeSegment { .. } => "PF_TYPE_PARTICLE_ROPE_SEGMENT",
            S::RopeSegmentNormalized => "PF_TYPE_PARTICLE_ROPE_SEGMENT_NORMALIZED",
            S::Other(e) => return Ok(*e),
        };
        EnumValue::named("ParticleFloatType_t", name)
    }

    fn update(&self, m: &mut Members, version: Version) -> Result<(), ValueError> {
        use FloatSource as S;
        let mut put = |k: &str, v: Value| set(m, FLOAT, k, &v, version);
        put("m_nType", Value::Enum(self.type_name()?))?;
        match &self.source {
            S::Literal(v) => put("m_flLiteralValue", Value::Float(*v))?,
            S::Random { min, max, mode, seed, sign_flip } | S::RandomBiased { min, max, mode, seed, sign_flip, .. } => {
                put("m_flRandomMin", Value::Float(*min))?;
                put("m_flRandomMax", Value::Float(*max))?;
                put("m_nRandomMode", Value::Enum(*mode))?;
                put("m_nRandomSeed", Value::Int(*seed))?;
                put("m_bHasRandomSignFlip", Value::Bool(*sign_flip))?;
                if let S::RandomBiased { bias, .. } = &self.source {
                    put("m_nBiasType", Value::Enum(bias.kind))?;
                    put("m_flBiasParameter", Value::Float(bias.parameter))?;
                }
            }
            S::ControlPoint { control_point, component } => {
                put("m_nControlPoint", Value::Int(*control_point))?;
                put("m_nVectorComponent", Value::Int(*component))?;
            }
            S::ControlPointChangeAge { control_point } | S::ControlPointSpeed { control_point } | S::ControlPointDistance { control_point } => {
                put("m_nControlPoint", Value::Int(*control_point))?;
            }
            S::Noise(x) => {
                put("m_nNoiseInputVectorAttribute", Value::Int(x.position_attribute))?;
                put("m_nControlPoint", Value::Int(x.control_point))?;
                put("m_flNoiseOutputMin", Value::Float(x.output[0]))?;
                put("m_flNoiseOutputMax", Value::Float(x.output[1]))?;
                put("m_flNoiseScale", Value::Float(x.scale))?;
                put("m_vecNoiseOffsetRate", Value::Vector(x.offset_rate))?;
                put("m_flNoiseOffset", Value::Float(x.offset))?;
                put("m_nNoiseOctaves", Value::Int(x.octaves))?;
                put("m_nNoiseTurbulence", Value::Enum(x.turbulence))?;
                put("m_flNoiseTurbulenceScale", Value::Float(x.turbulence_scale))?;
                put("m_flNoiseTurbulenceMix", Value::Float(x.turbulence_mix))?;
                put("m_nNoiseType", Value::Enum(x.noise_type))?;
                put("m_nNoiseModifier", Value::Enum(x.modifier))?;
            }
            S::ParticleFloat { attribute } | S::ParticleInitialFloat { attribute } => put("m_nScalarAttribute", Value::Int(*attribute))?,
            S::ParticleVectorComponent { attribute, component } => {
                put("m_nVectorAttribute", Value::Int(*attribute))?;
                put("m_nVectorComponent", Value::Int(*component))?;
            }
            S::ParticleNumber { reverse } | S::RopeSegment { reverse } => put("m_bReverseOrder", Value::Bool(*reverse))?,
            S::Invalid
            | S::CollectionAge
            | S::EndcapAge
            | S::ParticleAge
            | S::ParticleAgeNormalized
            | S::ParticleSpeed
            | S::ParticleNumberNormalized
            | S::RopeSegmentNormalized
            | S::Other(_) => {}
        }
        let map = match &self.map {
            FloatMap::Direct => "PF_MAP_TYPE_DIRECT",
            FloatMap::Mult { factor } => {
                put("m_flMultFactor", Value::Float(*factor))?;
                "PF_MAP_TYPE_MULT"
            }
            FloatMap::Remap { input, output, mode } | FloatMap::RemapBiased { input, output, mode, .. } => {
                put("m_flInput0", Value::Float(input[0]))?;
                put("m_flInput1", Value::Float(input[1]))?;
                put("m_flOutput0", Value::Float(output[0]))?;
                put("m_flOutput1", Value::Float(output[1]))?;
                put("m_nInputMode", Value::Enum(*mode))?;
                if let FloatMap::RemapBiased { bias, .. } = &self.map {
                    put("m_nBiasType", Value::Enum(bias.kind))?;
                    put("m_flBiasParameter", Value::Float(bias.parameter))?;
                    "PF_MAP_TYPE_REMAP_BIASED"
                } else {
                    "PF_MAP_TYPE_REMAP"
                }
            }
            FloatMap::Curve { curve, mode } => {
                put("m_Curve", Value::Curve(curve.clone()))?;
                put("m_nInputMode", Value::Enum(*mode))?;
                "PF_MAP_TYPE_CURVE"
            }
            FloatMap::Notched { range, outside, inside } => {
                put("m_flNotchedRangeMin", Value::Float(range[0]))?;
                put("m_flNotchedRangeMax", Value::Float(range[1]))?;
                put("m_flNotchedOutputOutside", Value::Float(*outside))?;
                put("m_flNotchedOutputInside", Value::Float(*inside))?;
                "PF_MAP_TYPE_NOTCHED"
            }
            FloatMap::Round { kind } => {
                put("m_nRoundType", Value::Enum(*kind))?;
                "PF_MAP_TYPE_ROUND"
            }
            FloatMap::Mod { divisor } => {
                put("m_flCompareValue", Value::Float(*divisor))?;
                "PF_MAP_TYPE_MOD"
            }
            FloatMap::Other(e) => return put("m_nMapType", Value::Enum(*e)),
        };
        put("m_nMapType", Value::Enum(EnumValue::named("ParticleFloatMapType_t", map)?))
    }

    pub(super) fn to_node(&self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        match (current, &self.source, &self.map) {
            (Some(Node { value: s2_kv3::Val::Object(m), .. }), _, _) => {
                let mut m = m.clone();
                self.update(&mut m, version)?;
                Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
            }
            (_, FloatSource::Literal(v), FloatMap::Direct) => build_after(&Kv::Double(*v), current, version, |n| FloatInput::read(n).as_ref() == Ok(self)),
            _ => {
                let mut m = Members::new();
                self.update(&mut m, version)?;
                Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
            }
        }
    }
}

/// A vector input (`CParticleVecInput` and the classes derived from it).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum VecInput {
    /// `PVEC_TYPE_LITERAL`, or a bare `[x, y, z]`.
    Literal([f64; 3]),
    /// `PVEC_TYPE_LITERAL_COLOR`, or the bare strings `pvec_color_white` and `pvec_color_black`.
    LiteralColor(Color),
    /// `PVEC_TYPE_CP_VALUE`: a control point's value times a scale.
    ControlPoint { control_point: i64, scale: [f64; 3] },
    /// `PVEC_TYPE_RANDOM_UNIFORM`.
    Random { min: [f64; 3], max: [f64; 3] },
    /// `PVEC_TYPE_FLOAT_COMPONENTS`: one float input per component.
    Components(Box<[FloatInput; 3]>),
    /// `PVEC_TYPE_FLOAT_INTERP_GRADIENT`: a float input mapped from `range` onto a gradient.
    Gradient { input: Box<FloatInput>, range: [f64; 2], gradient: Gradient },
    /// `PVEC_TYPE_INVALID`: not set.
    Invalid,
    /// `PVEC_TYPE_PARTICLE_VECTOR`: a vector attribute times a scale.
    ParticleVector { attribute: i64, scale: [f64; 3] },
    /// `PVEC_TYPE_PARTICLE_INITIAL_VECTOR`.
    ParticleInitialVector { attribute: i64, scale: [f64; 3] },
    /// `PVEC_TYPE_PARTICLE_VELOCITY`.
    ParticleVelocity { scale: [f64; 3] },
    /// `PVEC_TYPE_CP_RELATIVE_POSITION`: a point in a control point's space.
    ControlPointRelativePosition { control_point: i64, position: [f64; 3] },
    /// `PVEC_TYPE_CP_RELATIVE_DIR`: a direction turned by a control point.
    ControlPointRelativeDir { control_point: i64, direction: [f64; 3] },
    /// `PVEC_TYPE_FLOAT_INTERP_CLAMPED`: a float input mapped from `range` to between the two outputs.
    InterpClamped { input: Box<FloatInput>, range: [f64; 2], output: [[f64; 3]; 2] },
    /// `PVEC_TYPE_FLOAT_INTERP_OPEN`: the same without the clamp.
    InterpOpen { input: Box<FloatInput>, range: [f64; 2], output: [[f64; 3]; 2] },
    /// `PVEC_TYPE_RANDOM_UNIFORM_OFFSET`: a random vector added to a scaled attribute.
    RandomOffset { min: [f64; 3], max: [f64; 3], attribute: i64, scale: [f64; 3] },
    /// `PVEC_TYPE_CP_DELTA`: from one control point to another.
    ControlPointDelta { control_point: i64, delta_control_point: i64 },
    /// What reading gives for a type no game file uses; its members are reached through the object view. Not for
    /// building a type that has its own variant: only the type would be written.
    Other(EnumValue),
}

const VEC: &str = "CParticleVecInput";

impl VecInput {
    pub(super) fn read(n: NodeRef<'_>) -> Result<VecInput, ValueError> {
        if !is_table(n) {
            // `sub_1803964B0`: two colour names, else a vector.
            if let Some(s) = text(n) {
                if s.eq_ignore_ascii_case("pvec_color_white") {
                    return Ok(VecInput::LiteralColor(Color::rgba(255, 255, 255, 255)));
                }
                if s.eq_ignore_ascii_case("pvec_color_black") {
                    return Ok(VecInput::LiteralColor(Color::rgba(0, 0, 0, 255)));
                }
            }
            return vector(n).map(VecInput::Literal);
        }
        let ty = enum_member(n, VEC, "m_nType")?;
        let vec_member = |k: &'static str| vector_member(n, VEC, k);
        let int = |k: &'static str| int_member(n, VEC, k);
        let number = |k: &'static str| float_member(n, VEC, k);
        let float = |k: &'static str| match effective(n, VEC, k)? {
            Value::FloatInput(f) => Ok(Box::new(f)),
            _ => Err(shape("a float input", n)),
        };
        let attribute = || Ok::<_, ValueError>((int("m_nVectorAttribute")?, vec_member("m_vVectorAttributeScale")?));
        let range = || Ok::<_, ValueError>([number("m_flInterpInput0")?, number("m_flInterpInput1")?]);
        let output = || Ok::<_, ValueError>([vec_member("m_vInterpOutput0")?, vec_member("m_vInterpOutput1")?]);
        Ok(match ty.value {
            -1 => VecInput::Invalid,
            0 => VecInput::Literal(vec_member("m_vLiteralValue")?),
            1 => match effective(n, VEC, "m_LiteralColor")? {
                Value::Color(c) => VecInput::LiteralColor(c),
                _ => return Err(shape("a colour", n)),
            },
            3 => {
                let (attribute, scale) = attribute()?;
                VecInput::ParticleVector { attribute, scale }
            }
            4 => {
                let (attribute, scale) = attribute()?;
                VecInput::ParticleInitialVector { attribute, scale }
            }
            5 => VecInput::ParticleVelocity { scale: vec_member("m_vVectorAttributeScale")? },
            7 => VecInput::ControlPoint { control_point: int("m_nControlPoint")?, scale: vec_member("m_vCPValueScale")? },
            8 => VecInput::ControlPointRelativePosition { control_point: int("m_nControlPoint")?, position: vec_member("m_vCPRelativePosition")? },
            9 => VecInput::ControlPointRelativeDir { control_point: int("m_nControlPoint")?, direction: vec_member("m_vCPRelativeDir")? },
            11 => VecInput::Components(Box::new([*float("m_FloatComponentX")?, *float("m_FloatComponentY")?, *float("m_FloatComponentZ")?])),
            12 => VecInput::InterpClamped { input: float("m_FloatInterp")?, range: range()?, output: output()? },
            13 => VecInput::InterpOpen { input: float("m_FloatInterp")?, range: range()?, output: output()? },
            14 => VecInput::Gradient {
                input: float("m_FloatInterp")?,
                range: range()?,
                gradient: match effective(n, VEC, "m_Gradient")? {
                    Value::Gradient(g) => g,
                    _ => return Err(shape("a gradient", n)),
                },
            },
            15 => VecInput::Random { min: vec_member("m_vRandomMin")?, max: vec_member("m_vRandomMax")? },
            16 => {
                let (attribute, scale) = attribute()?;
                VecInput::RandomOffset { min: vec_member("m_vRandomMin")?, max: vec_member("m_vRandomMax")?, attribute, scale }
            }
            17 => VecInput::ControlPointDelta { control_point: int("m_nControlPoint")?, delta_control_point: int("m_nDeltaControlPoint")? },
            _ => VecInput::Other(ty),
        })
    }

    fn type_name(&self) -> Result<EnumValue, ValueError> {
        use VecInput as V;
        let name = match self {
            V::Invalid => "PVEC_TYPE_INVALID",
            V::Literal(_) => "PVEC_TYPE_LITERAL",
            V::LiteralColor(_) => "PVEC_TYPE_LITERAL_COLOR",
            V::ParticleVector { .. } => "PVEC_TYPE_PARTICLE_VECTOR",
            V::ParticleInitialVector { .. } => "PVEC_TYPE_PARTICLE_INITIAL_VECTOR",
            V::ParticleVelocity { .. } => "PVEC_TYPE_PARTICLE_VELOCITY",
            V::ControlPoint { .. } => "PVEC_TYPE_CP_VALUE",
            V::ControlPointRelativePosition { .. } => "PVEC_TYPE_CP_RELATIVE_POSITION",
            V::ControlPointRelativeDir { .. } => "PVEC_TYPE_CP_RELATIVE_DIR",
            V::Components(_) => "PVEC_TYPE_FLOAT_COMPONENTS",
            V::InterpClamped { .. } => "PVEC_TYPE_FLOAT_INTERP_CLAMPED",
            V::InterpOpen { .. } => "PVEC_TYPE_FLOAT_INTERP_OPEN",
            V::Gradient { .. } => "PVEC_TYPE_FLOAT_INTERP_GRADIENT",
            V::Random { .. } => "PVEC_TYPE_RANDOM_UNIFORM",
            V::RandomOffset { .. } => "PVEC_TYPE_RANDOM_UNIFORM_OFFSET",
            V::ControlPointDelta { .. } => "PVEC_TYPE_CP_DELTA",
            V::Other(e) => return Ok(*e),
        };
        EnumValue::named("ParticleVecType_t", name)
    }

    fn update(&self, m: &mut Members, version: Version) -> Result<(), ValueError> {
        use VecInput as V;
        let mut put = |k: &str, v: Value| set(m, VEC, k, &v, version);
        put("m_nType", Value::Enum(self.type_name()?))?;
        match self {
            V::Literal(v) => put("m_vLiteralValue", Value::Vector(*v))?,
            V::LiteralColor(c) => put("m_LiteralColor", Value::Color(*c))?,
            V::ParticleVector { attribute, scale } | V::ParticleInitialVector { attribute, scale } => {
                put("m_nVectorAttribute", Value::Int(*attribute))?;
                put("m_vVectorAttributeScale", Value::Vector(*scale))?;
            }
            V::ParticleVelocity { scale } => put("m_vVectorAttributeScale", Value::Vector(*scale))?,
            V::ControlPoint { control_point, scale } => {
                put("m_nControlPoint", Value::Int(*control_point))?;
                put("m_vCPValueScale", Value::Vector(*scale))?;
            }
            V::ControlPointRelativePosition { control_point, position } => {
                put("m_nControlPoint", Value::Int(*control_point))?;
                put("m_vCPRelativePosition", Value::Vector(*position))?;
            }
            V::ControlPointRelativeDir { control_point, direction } => {
                put("m_nControlPoint", Value::Int(*control_point))?;
                put("m_vCPRelativeDir", Value::Vector(*direction))?;
            }
            V::Components(c) => {
                for (k, f) in ["m_FloatComponentX", "m_FloatComponentY", "m_FloatComponentZ"].into_iter().zip(c.iter()) {
                    put(k, Value::FloatInput(f.clone()))?;
                }
            }
            V::InterpClamped { input, range, output } | V::InterpOpen { input, range, output } => {
                put("m_FloatInterp", Value::FloatInput((**input).clone()))?;
                put("m_flInterpInput0", Value::Float(range[0]))?;
                put("m_flInterpInput1", Value::Float(range[1]))?;
                put("m_vInterpOutput0", Value::Vector(output[0]))?;
                put("m_vInterpOutput1", Value::Vector(output[1]))?;
            }
            V::Gradient { input, range, gradient } => {
                put("m_FloatInterp", Value::FloatInput((**input).clone()))?;
                put("m_flInterpInput0", Value::Float(range[0]))?;
                put("m_flInterpInput1", Value::Float(range[1]))?;
                put("m_Gradient", Value::Gradient(gradient.clone()))?;
            }
            V::Random { min, max } => {
                put("m_vRandomMin", Value::Vector(*min))?;
                put("m_vRandomMax", Value::Vector(*max))?;
            }
            V::RandomOffset { min, max, attribute, scale } => {
                put("m_vRandomMin", Value::Vector(*min))?;
                put("m_vRandomMax", Value::Vector(*max))?;
                put("m_nVectorAttribute", Value::Int(*attribute))?;
                put("m_vVectorAttributeScale", Value::Vector(*scale))?;
            }
            V::ControlPointDelta { control_point, delta_control_point } => {
                put("m_nControlPoint", Value::Int(*control_point))?;
                put("m_nDeltaControlPoint", Value::Int(*delta_control_point))?;
            }
            V::Invalid | V::Other(_) => {}
        }
        Ok(())
    }

    pub(super) fn to_node(&self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        match (current, self) {
            (Some(Node { value: s2_kv3::Val::Object(m), .. }), _) => {
                let mut m = m.clone();
                self.update(&mut m, version)?;
                Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
            }
            (_, VecInput::Literal(v)) => build_after(&vector_kv(v), current, version, |n| VecInput::read(n).as_ref() == Ok(self)),
            _ => {
                let mut m = Members::new();
                self.update(&mut m, version)?;
                Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
            }
        }
    }
}

/// A transform input: nearly always a control point's position and orientation. [`TransformInput::control_point`] makes
/// one to change.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TransformInput {
    /// `m_nType`; `PT_TYPE_CONTROL_POINT` when absent.
    pub kind: EnumValue,
    pub control_point: i64,
    /// `m_bUseOrientation`; true when absent.
    pub use_orientation: bool,
    /// `m_nControlPointRangeMax`: the last control point `PT_TYPE_CONTROL_POINT_RANGE` picks from.
    pub range_max: i64,
    /// `m_flEndCPGrowthTime`: how long that range keeps growing.
    pub growth_time: f64,
    /// `m_NamedValue`, for `PT_TYPE_NAMED_VALUE`.
    pub name: String,
}

const TRANSFORM: &str = "CParticleTransformInput";

impl TransformInput {
    /// The control point form: what a bare number means.
    pub fn control_point(control_point: i64) -> Result<TransformInput, ValueError> {
        let kind = EnumValue::named("ParticleTransformType_t", "PT_TYPE_CONTROL_POINT")?;
        Ok(TransformInput { kind, control_point, use_orientation: true, range_max: 0, growth_time: 0.0, name: String::new() })
    }

    /// `sub_1803970B0`: a bare bool, number or numeric string is a control point clamped to 0..=63, with defaults for
    /// the rest; any other non-table is control point 0.
    pub(super) fn read(n: NodeRef<'_>) -> Result<TransformInput, ValueError> {
        if !is_table(n) {
            // Into an `int` first: integers keep their low 32 bits, a double goes through `(int)`.
            let cp: i32 = match (boolean(n), integer(n), number(n), text(n)) {
                (Some(b), ..) => i32::from(b),
                (_, Some(i), ..) => i as i32,
                (_, _, Some(d), _) => crate::convert::cvttsd2si(d),
                (.., Some(s)) => kv::parse_int(s).map_or(0, |v| v as i32),
                _ => 0,
            };
            return TransformInput::control_point(i64::from(cp.clamp(0, 63)));
        }
        let mut t = TransformInput {
            kind: enum_member(n, TRANSFORM, "m_nType")?,
            use_orientation: bool_member(n, TRANSFORM, "m_bUseOrientation")?,
            ..TransformInput::control_point(int_member(n, TRANSFORM, "m_nControlPoint")?)?
        };
        // A field the type does not use may hold anything; what does not read counts as the default.
        match int_member(n, TRANSFORM, "m_nControlPointRangeMax") {
            Err(e) if t.is_range() => return Err(e),
            v => t.range_max = v.unwrap_or_default(),
        }
        match float_member(n, TRANSFORM, "m_flEndCPGrowthTime") {
            Err(e) if t.is_range() => return Err(e),
            v => t.growth_time = v.unwrap_or_default(),
        }
        match effective(n, TRANSFORM, "m_NamedValue") {
            Ok(Value::String(s)) => t.name = s,
            Err(e) if t.is_named() => return Err(e),
            _ => {}
        }
        Ok(t)
    }

    fn is_range(&self) -> bool {
        self.kind.name == Some("PT_TYPE_CONTROL_POINT_RANGE")
    }

    fn is_named(&self) -> bool {
        self.kind.name == Some("PT_TYPE_NAMED_VALUE")
    }

    fn update(&self, m: &mut Members, version: Version) -> Result<(), ValueError> {
        set(m, TRANSFORM, "m_nType", &Value::Enum(self.kind), version)?;
        set(m, TRANSFORM, "m_nControlPoint", &Value::Int(self.control_point), version)?;
        set(m, TRANSFORM, "m_bUseOrientation", &Value::Bool(self.use_orientation), version)?;
        let put = |m: &mut Members, used: bool, field: &str, value: &Value| match used {
            true => set(m, TRANSFORM, field, value, version),
            false => set_unused(m, TRANSFORM, field, value, version),
        };
        put(m, self.is_range(), "m_nControlPointRangeMax", &Value::Int(self.range_max))?;
        put(m, self.is_range(), "m_flEndCPGrowthTime", &Value::Float(self.growth_time))?;
        put(m, self.is_named(), "m_NamedValue", &Value::String(self.name.clone()))
    }

    pub(super) fn to_node(&self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        let mut m = match current {
            Some(Node { value: s2_kv3::Val::Object(m), .. }) => m.clone(),
            // A control point with nothing else stays the bare number it was.
            Some(_) if TransformInput::control_point(self.control_point).as_ref() == Ok(self) => {
                return build_after(&Kv::Int(self.control_point), current, version, |n| TransformInput::read(n).as_ref() == Ok(self));
            }
            _ => Members::new(),
        };
        self.update(&mut m, version)?;
        Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
    }
}

/// A model input: which model a function reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelInput {
    /// `m_nType`; `PM_TYPE_INVALID` when absent.
    pub kind: EnumValue,
    /// -1 when absent.
    pub control_point: i64,
}

const MODEL: &str = "CParticleModelInput";

impl ModelInput {
    pub(super) fn read(n: NodeRef<'_>) -> Result<ModelInput, ValueError> {
        if !is_table(n) {
            return Err(shape("a model input", n));
        }
        Ok(ModelInput { kind: enum_member(n, MODEL, "m_nType")?, control_point: int_member(n, MODEL, "m_nControlPoint")? })
    }

    pub(super) fn to_node(self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        let mut m = match current {
            Some(Node { value: s2_kv3::Val::Object(m), .. }) => m.clone(),
            _ => Members::new(),
        };
        set(&mut m, MODEL, "m_nType", &Value::Enum(self.kind), version)?;
        set(&mut m, MODEL, "m_nControlPoint", &Value::Int(self.control_point), version)?;
        Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
    }
}

/// Sets a field the input's type does not use: a stored value that does not read stays, unless there is one to replace it.
fn set_unused(m: &mut Members, class: &str, field: &str, value: &Value, version: Version) -> Result<(), ValueError> {
    if let Some((owner, f)) = schema().field(class, field) {
        let unread = m.iter().any(|(k, n)| k == field && Value::read(f.ty, kv::node_ref(n)).is_err());
        if unread && default_value(owner, f).as_ref() == Ok(value) {
            return Ok(());
        }
    }
    set(m, class, field, value, version)
}

/// A member of a table-shaped input: as stored, else its class default.
fn effective(n: NodeRef<'_>, class: &str, field: &str) -> Result<Value, ValueError> {
    let s = schema();
    let (owner, f) = s.field(class, field).ok_or_else(|| ValueError::UnknownField { class: "an input class", field: field.to_owned() })?;
    match member(n, field) {
        Some(m) => Value::read(f.ty, m),
        None => default_value(owner, f),
    }
}

fn float_member(n: NodeRef<'_>, class: &str, field: &str) -> Result<f64, ValueError> {
    match effective(n, class, field)? {
        Value::Float(v) => Ok(v),
        _ => Err(shape("a number", n)),
    }
}

fn vector_member(n: NodeRef<'_>, class: &str, field: &str) -> Result<[f64; 3], ValueError> {
    match effective(n, class, field)? {
        Value::Vector(v) => Ok(v),
        _ => Err(shape("a vector", n)),
    }
}

fn int_member(n: NodeRef<'_>, class: &str, field: &str) -> Result<i64, ValueError> {
    match effective(n, class, field)? {
        Value::Int(v) => Ok(v),
        _ => Err(shape("an integer", n)),
    }
}

fn bool_member(n: NodeRef<'_>, class: &str, field: &str) -> Result<bool, ValueError> {
    match effective(n, class, field)? {
        Value::Bool(v) => Ok(v),
        _ => Err(shape("a bool", n)),
    }
}

fn enum_member(n: NodeRef<'_>, class: &str, field: &str) -> Result<EnumValue, ValueError> {
    match effective(n, class, field)? {
        Value::Enum(v) => Ok(v),
        _ => Err(shape("an enum value", n)),
    }
}
