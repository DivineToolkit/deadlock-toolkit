//! The four input classes a function reads values through: float, vector, transform and model.

use s2_kv3::{Node, NodeRef, Value as Kv, Version, WireType};

use super::defaults::default_value;
use super::kv::{self, boolean, build, integer, is_table, member, number, shape, text, Members};
use super::value::{set, vector, vector_kv};
use super::{Color, Curve, EnumValue, Gradient, Value, ValueError};
use crate::schema::schema;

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
    /// Any other type; its members are reached through the object view.
    Other(EnumValue),
}

/// How the source is mapped to the output (`m_nMapType`).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum FloatMap {
    Direct,
    Curve(Curve),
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
        let ty = enum_member(n, FLOAT, "m_nType")?;
        let source = match ty.value {
            0 => FloatSource::Literal(float_member(n, FLOAT, "m_flLiteralValue")?),
            2 => FloatSource::Random {
                min: float_member(n, FLOAT, "m_flRandomMin")?,
                max: float_member(n, FLOAT, "m_flRandomMax")?,
                mode: enum_member(n, FLOAT, "m_nRandomMode")?,
                seed: int_member(n, FLOAT, "m_nRandomSeed")?,
                sign_flip: bool_member(n, FLOAT, "m_bHasRandomSignFlip")?,
            },
            6 => FloatSource::ControlPoint { control_point: int_member(n, FLOAT, "m_nControlPoint")?, component: int_member(n, FLOAT, "m_nVectorComponent")? },
            _ => FloatSource::Other(ty),
        };
        let map_ty = enum_member(n, FLOAT, "m_nMapType")?;
        let map = match map_ty.value {
            0 => FloatMap::Direct,
            4 => match effective(n, FLOAT, "m_Curve")? {
                Value::Curve(c) => FloatMap::Curve(c),
                _ => return Err(shape("a curve", n)),
            },
            _ => FloatMap::Other(map_ty),
        };
        Ok(FloatInput { source, map })
    }

    fn type_name(&self) -> Result<EnumValue, ValueError> {
        match &self.source {
            FloatSource::Literal(_) => EnumValue::named("ParticleFloatType_t", "PF_TYPE_LITERAL"),
            FloatSource::Random { .. } => EnumValue::named("ParticleFloatType_t", "PF_TYPE_RANDOM_UNIFORM"),
            FloatSource::ControlPoint { .. } => EnumValue::named("ParticleFloatType_t", "PF_TYPE_CONTROL_POINT_COMPONENT"),
            FloatSource::Other(e) => Ok(*e),
        }
    }

    fn update(&self, m: &mut Members, version: Version) -> Result<(), ValueError> {
        set(m, FLOAT, "m_nType", &Value::Enum(self.type_name()?), version)?;
        match &self.source {
            FloatSource::Literal(v) => set(m, FLOAT, "m_flLiteralValue", &Value::Float(*v), version)?,
            FloatSource::Random { min, max, mode, seed, sign_flip } => {
                set(m, FLOAT, "m_flRandomMin", &Value::Float(*min), version)?;
                set(m, FLOAT, "m_flRandomMax", &Value::Float(*max), version)?;
                set(m, FLOAT, "m_nRandomMode", &Value::Enum(*mode), version)?;
                set(m, FLOAT, "m_nRandomSeed", &Value::Int(*seed), version)?;
                set(m, FLOAT, "m_bHasRandomSignFlip", &Value::Bool(*sign_flip), version)?;
            }
            FloatSource::ControlPoint { control_point, component } => {
                set(m, FLOAT, "m_nControlPoint", &Value::Int(*control_point), version)?;
                set(m, FLOAT, "m_nVectorComponent", &Value::Int(*component), version)?;
            }
            FloatSource::Other(_) => {}
        }
        let map = match &self.map {
            FloatMap::Direct => EnumValue::named("ParticleFloatMapType_t", "PF_MAP_TYPE_DIRECT")?,
            FloatMap::Curve(c) => {
                set(m, FLOAT, "m_Curve", &Value::Curve(c.clone()), version)?;
                EnumValue::named("ParticleFloatMapType_t", "PF_MAP_TYPE_CURVE")?
            }
            FloatMap::Other(e) => *e,
        };
        set(m, FLOAT, "m_nMapType", &Value::Enum(map), version)
    }

    pub(super) fn to_node(&self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        match (current, &self.source, &self.map) {
            (Some(Node { value: s2_kv3::Val::Object(m), .. }), _, _) => {
                let mut m = m.clone();
                self.update(&mut m, version)?;
                Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
            }
            (_, FloatSource::Literal(v), FloatMap::Direct) => build(&Kv::Double(*v), version),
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
    /// Any other type; its members are reached through the object view.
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
        let vec_member = |k: &'static str| match effective(n, VEC, k)? {
            Value::Vector(v) => Ok(v),
            _ => Err(shape("a vector", n)),
        };
        let float = |k: &'static str| match effective(n, VEC, k)? {
            Value::FloatInput(f) => Ok(f),
            _ => Err(shape("a float input", n)),
        };
        Ok(match ty.value {
            0 => VecInput::Literal(vec_member("m_vLiteralValue")?),
            1 => match effective(n, VEC, "m_LiteralColor")? {
                Value::Color(c) => VecInput::LiteralColor(c),
                _ => return Err(shape("a colour", n)),
            },
            7 => VecInput::ControlPoint { control_point: int_member(n, VEC, "m_nControlPoint")?, scale: vec_member("m_vCPValueScale")? },
            11 => VecInput::Components(Box::new([float("m_FloatComponentX")?, float("m_FloatComponentY")?, float("m_FloatComponentZ")?])),
            14 => VecInput::Gradient {
                input: Box::new(float("m_FloatInterp")?),
                range: [float_member(n, VEC, "m_flInterpInput0")?, float_member(n, VEC, "m_flInterpInput1")?],
                gradient: match effective(n, VEC, "m_Gradient")? {
                    Value::Gradient(g) => g,
                    _ => return Err(shape("a gradient", n)),
                },
            },
            15 => VecInput::Random { min: vec_member("m_vRandomMin")?, max: vec_member("m_vRandomMax")? },
            _ => VecInput::Other(ty),
        })
    }

    fn type_name(&self) -> Result<EnumValue, ValueError> {
        let name = match self {
            VecInput::Literal(_) => "PVEC_TYPE_LITERAL",
            VecInput::LiteralColor(_) => "PVEC_TYPE_LITERAL_COLOR",
            VecInput::ControlPoint { .. } => "PVEC_TYPE_CP_VALUE",
            VecInput::Random { .. } => "PVEC_TYPE_RANDOM_UNIFORM",
            VecInput::Components(_) => "PVEC_TYPE_FLOAT_COMPONENTS",
            VecInput::Gradient { .. } => "PVEC_TYPE_FLOAT_INTERP_GRADIENT",
            VecInput::Other(e) => return Ok(*e),
        };
        EnumValue::named("ParticleVecType_t", name)
    }

    fn update(&self, m: &mut Members, version: Version) -> Result<(), ValueError> {
        set(m, VEC, "m_nType", &Value::Enum(self.type_name()?), version)?;
        match self {
            VecInput::Literal(v) => set(m, VEC, "m_vLiteralValue", &Value::Vector(*v), version),
            VecInput::LiteralColor(c) => set(m, VEC, "m_LiteralColor", &Value::Color(*c), version),
            VecInput::ControlPoint { control_point, scale } => {
                set(m, VEC, "m_nControlPoint", &Value::Int(*control_point), version)?;
                set(m, VEC, "m_vCPValueScale", &Value::Vector(*scale), version)
            }
            VecInput::Random { min, max } => {
                set(m, VEC, "m_vRandomMin", &Value::Vector(*min), version)?;
                set(m, VEC, "m_vRandomMax", &Value::Vector(*max), version)
            }
            VecInput::Components(c) => {
                for (k, f) in ["m_FloatComponentX", "m_FloatComponentY", "m_FloatComponentZ"].into_iter().zip(c.iter()) {
                    set(m, VEC, k, &Value::FloatInput(f.clone()), version)?;
                }
                Ok(())
            }
            VecInput::Gradient { input, range, gradient } => {
                set(m, VEC, "m_FloatInterp", &Value::FloatInput((**input).clone()), version)?;
                set(m, VEC, "m_flInterpInput0", &Value::Float(range[0]), version)?;
                set(m, VEC, "m_flInterpInput1", &Value::Float(range[1]), version)?;
                set(m, VEC, "m_Gradient", &Value::Gradient(gradient.clone()), version)
            }
            VecInput::Other(_) => Ok(()),
        }
    }

    pub(super) fn to_node(&self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        match (current, self) {
            (Some(Node { value: s2_kv3::Val::Object(m), .. }), _) => {
                let mut m = m.clone();
                self.update(&mut m, version)?;
                Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
            }
            (_, VecInput::Literal(v)) => build(&vector_kv(v), version),
            _ => {
                let mut m = Members::new();
                self.update(&mut m, version)?;
                Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
            }
        }
    }
}

/// A transform input: in the game always a control point's position and orientation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformInput {
    /// `m_nType`; `PT_TYPE_CONTROL_POINT` when absent.
    pub kind: EnumValue,
    pub control_point: i64,
    /// `m_bUseOrientation`; true when absent.
    pub use_orientation: bool,
}

const TRANSFORM: &str = "CParticleTransformInput";

impl TransformInput {
    /// The control point form: what a bare number means.
    pub fn control_point(control_point: i64) -> Result<TransformInput, ValueError> {
        Ok(TransformInput { kind: EnumValue::named("ParticleTransformType_t", "PT_TYPE_CONTROL_POINT")?, control_point, use_orientation: true })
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
        Ok(TransformInput {
            kind: enum_member(n, TRANSFORM, "m_nType")?,
            control_point: int_member(n, TRANSFORM, "m_nControlPoint")?,
            use_orientation: bool_member(n, TRANSFORM, "m_bUseOrientation")?,
        })
    }

    fn update(self, m: &mut Members, version: Version) -> Result<(), ValueError> {
        set(m, TRANSFORM, "m_nType", &Value::Enum(self.kind), version)?;
        set(m, TRANSFORM, "m_nControlPoint", &Value::Int(self.control_point), version)?;
        set(m, TRANSFORM, "m_bUseOrientation", &Value::Bool(self.use_orientation), version)
    }

    pub(super) fn to_node(self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        let mut m = match current {
            Some(Node { value: s2_kv3::Val::Object(m), .. }) => m.clone(),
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
