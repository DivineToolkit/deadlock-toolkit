//! Typed values of fields, read as the engine reads them and written back in the form already stored.

use s2_kv3::{Flag, Node, NodeRef, Value as Kv, Version, WireType};

use super::defaults::default_value;
use super::kv::{self, boolean, build, integer, is_table, member, node_ref, number, numbers, shape, text, Members};
use super::ValueError;
use crate::schema::{schema, Enum, Type};

/// A field's value. Embedded classes, lists and pointers are not values: reach them through the object view.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Enum(EnumValue),
    Vector([f64; 3]),
    Color(Color),
    String(String),
    /// A resource name; empty is a null handle.
    Resource(String),
    FloatInput(FloatInput),
    VecInput(VecInput),
    Transform(TransformInput),
    Model(ModelInput),
    Curve(Curve),
    Gradient(Gradient),
}

/// An enum value as the engine reads it: a name, a decimal string or a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnumValue {
    pub value: i64,
    /// The name stored, or the first name with this value; `None` when no name has it.
    pub name: Option<&'static str>,
}

impl EnumValue {
    /// The value of a name of an enum.
    pub fn named(enum_name: &str, name: &str) -> Result<EnumValue, ValueError> {
        let e = enum_of(enum_name)?;
        let found = e.values.iter().find(|(n, _)| *n == name).ok_or(ValueError::UnknownEnumName { enum_name: e.name, name: name.to_owned() })?;
        Ok(EnumValue { value: found.1, name: Some(found.0) })
    }

    pub(crate) fn of(e: &'static Enum, value: i64) -> EnumValue {
        EnumValue { value, name: e.name_of(value) }
    }

    fn read(e: &'static Enum, n: NodeRef<'_>) -> Result<EnumValue, ValueError> {
        if let Some(s) = text(n) {
            if let Some((name, value)) = e.values.iter().find(|(name, _)| *name == s) {
                return Ok(EnumValue { value: *value, name: Some(name) });
            }
            let value = kv::parse_int(s).ok_or_else(|| ValueError::UnknownEnumName { enum_name: e.name, name: s.to_owned() })?;
            return Ok(EnumValue::of(e, value));
        }
        let value = match (boolean(n), integer(n), number(n)) {
            (Some(b), _, _) => i64::from(b),
            (_, Some(i), _) => i,
            (_, _, Some(d)) if d.fract() == 0.0 && d.abs() < 9.0e15 => d as i64,
            _ => return Err(shape("an enum value", n)),
        };
        Ok(EnumValue::of(e, value))
    }

    fn kv(&self) -> Kv {
        Kv::String(self.name.map_or_else(|| self.value.to_string(), str::to_owned))
    }
}

fn enum_of(name: &str) -> Result<&'static Enum, ValueError> {
    schema().enum_named(name).ok_or_else(|| ValueError::UnknownEnumName { enum_name: "an enum the schema has", name: name.to_owned() })
}

/// Red, green, blue and, when stored, alpha; a colour of three is stored with alpha 255 left out. Colours compare
/// as the engine reads them (`sub_180421800`): three components equal the same colour with alpha 255.
#[derive(Debug, Clone, Copy)]
pub struct Color {
    pub rgb: [u8; 3],
    pub alpha: Option<u8>,
}

impl PartialEq for Color {
    fn eq(&self, other: &Self) -> bool {
        self.rgb == other.rgb && self.a() == other.a()
    }
}

impl Eq for Color {}

impl Color {
    /// The alpha the engine reads: 255 when not stored.
    pub fn a(&self) -> u8 {
        self.alpha.unwrap_or(255)
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { rgb: [r, g, b], alpha: None }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { rgb: [r, g, b], alpha: Some(a) }
    }

    fn read(n: NodeRef<'_>) -> Result<Color, ValueError> {
        let v = kv::items(n).ok_or_else(|| shape("a colour", n))?;
        let c: Vec<u8> = v.iter().map(|c| integer(*c).and_then(|i| u8::try_from(i).ok())).collect::<Option<_>>().ok_or_else(|| shape("a colour", n))?;
        match c.as_slice() {
            [r, g, b] => Ok(Color::rgb(*r, *g, *b)),
            [r, g, b, a] => Ok(Color::rgba(*r, *g, *b, *a)),
            _ => Err(shape("a colour", n)),
        }
    }

    fn kv(&self) -> Kv {
        Kv::Array(self.rgb.iter().chain(self.alpha.as_ref()).map(|c| Kv::Int(i64::from(*c))).collect())
    }
}

/// One key of a piecewise curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveKey {
    pub x: f64,
    pub y: f64,
    pub slope_in: f64,
    pub slope_out: f64,
}

/// `CPiecewiseCurve`: keys, the tangent mode of each key, and the domain.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Curve {
    pub keys: Vec<CurveKey>,
    /// Incoming and outgoing tangent names (`CURVE_TANGENT_SPLINE` and others) per key.
    pub tangents: Vec<(String, String)>,
    pub domain_min: [f64; 2],
    pub domain_max: [f64; 2],
}

impl Curve {
    fn read(n: NodeRef<'_>) -> Result<Curve, ValueError> {
        if !is_table(n) {
            return Err(shape("a curve", n));
        }
        let bad = || shape("a curve", n);
        let num = |o: NodeRef<'_>, k: &str| member(o, k).map_or(Some(0.0), number).ok_or_else(bad);
        let list = |k: &str| member(n, k).map_or(Some(Vec::new()), kv::items).ok_or_else(bad);
        let keys = list("m_spline")?
            .into_iter()
            .map(|k| Ok(CurveKey { x: num(k, "x")?, y: num(k, "y")?, slope_in: num(k, "m_flSlopeIncoming")?, slope_out: num(k, "m_flSlopeOutgoing")? }))
            .collect::<Result<_, ValueError>>()?;
        let name = |o: NodeRef<'_>, k: &str| member(o, k).map_or(Some(""), text).map(str::to_owned).ok_or_else(bad);
        let tangents =
            list("m_tangents")?.into_iter().map(|t| Ok((name(t, "m_nIncomingTangent")?, name(t, "m_nOutgoingTangent")?))).collect::<Result<_, ValueError>>()?;
        let pair = |k: &str| match member(n, k).map(numbers) {
            None => Ok([0.0; 2]),
            Some(Some(v)) if v.len() == 2 => Ok([v[0], v[1]]),
            _ => Err(bad()),
        };
        Ok(Curve { keys, tangents, domain_min: pair("m_vDomainMins")?, domain_max: pair("m_vDomainMaxs")? })
    }

    fn kv(&self) -> Kv {
        let d = |v: f64| Kv::Double(v);
        let keys = self.keys.iter().map(|k| {
            Kv::Object(vec![
                ("x".into(), d(k.x)),
                ("y".into(), d(k.y)),
                ("m_flSlopeIncoming".into(), d(k.slope_in)),
                ("m_flSlopeOutgoing".into(), d(k.slope_out)),
            ])
        });
        let tangents = self
            .tangents
            .iter()
            .map(|(i, o)| Kv::Object(vec![("m_nIncomingTangent".into(), Kv::String(i.clone())), ("m_nOutgoingTangent".into(), Kv::String(o.clone()))]));
        Kv::Object(vec![
            ("m_spline".into(), Kv::Array(keys.collect())),
            ("m_tangents".into(), Kv::Array(tangents.collect())),
            ("m_vDomainMins".into(), Kv::Array(self.domain_min.iter().copied().map(d).collect())),
            ("m_vDomainMaxs".into(), Kv::Array(self.domain_max.iter().copied().map(d).collect())),
        ])
    }
}

/// One stop of a colour gradient.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub position: f64,
    pub color: Color,
}

/// `CColorGradient`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Gradient {
    pub stops: Vec<GradientStop>,
}

impl Gradient {
    fn read(n: NodeRef<'_>) -> Result<Gradient, ValueError> {
        if !is_table(n) {
            return Err(shape("a gradient", n));
        }
        let bad = || shape("a gradient", n);
        let stops = member(n, "m_Stops").map_or(Some(Vec::new()), kv::items).ok_or_else(bad)?;
        let stops = stops
            .into_iter()
            .map(|s| {
                let position = member(s, "m_flPosition").map_or(Some(0.0), number).ok_or_else(bad)?;
                let color = member(s, "m_Color").map(Color::read).ok_or_else(bad)??;
                Ok(GradientStop { position, color })
            })
            .collect::<Result<_, ValueError>>()?;
        Ok(Gradient { stops })
    }

    fn kv(&self) -> Kv {
        let stops = self.stops.iter().map(|s| Kv::Object(vec![("m_flPosition".into(), Kv::Double(s.position)), ("m_Color".into(), s.color.kv())]));
        Kv::Object(vec![("m_Stops".into(), Kv::Array(stops.collect()))])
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
    fn read(n: NodeRef<'_>) -> Result<FloatInput, ValueError> {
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

    fn to_node(&self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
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
    fn read(n: NodeRef<'_>) -> Result<VecInput, ValueError> {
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

    fn to_node(&self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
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
    fn read(n: NodeRef<'_>) -> Result<TransformInput, ValueError> {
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

    fn to_node(self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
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
    fn read(n: NodeRef<'_>) -> Result<ModelInput, ValueError> {
        if !is_table(n) {
            return Err(shape("a model input", n));
        }
        Ok(ModelInput { kind: enum_member(n, MODEL, "m_nType")?, control_point: int_member(n, MODEL, "m_nControlPoint")? })
    }

    fn to_node(self, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        let mut m = match current {
            Some(Node { value: s2_kv3::Val::Object(m), .. }) => m.clone(),
            _ => Members::new(),
        };
        set(&mut m, MODEL, "m_nType", &Value::Enum(self.kind), version)?;
        set(&mut m, MODEL, "m_nControlPoint", &Value::Int(self.control_point), version)?;
        Ok(Node::new(WireType::Object, s2_kv3::Val::Object(m)))
    }
}

fn vector(n: NodeRef<'_>) -> Result<[f64; 3], ValueError> {
    match numbers(n).as_deref() {
        Some(&[x, y, z]) => Ok([x, y, z]),
        _ => Err(shape("a vector", n)),
    }
}

fn vector_kv(v: &[f64; 3]) -> Kv {
    Kv::Array(v.iter().map(|x| Kv::Double(*x)).collect())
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

/// Sets a member of a table to a value: nothing changes when it already reads as that value, stored or by default.
pub(crate) fn set(m: &mut Members, class: &str, field: &str, value: &Value, version: Version) -> Result<(), ValueError> {
    let s = schema();
    let (owner, f) = s.field(class, field).ok_or_else(|| ValueError::UnknownField { class: "an input class", field: field.to_owned() })?;
    value.check(f.ty, f.name)?;
    let current = m.iter().find(|(k, _)| k == field).map(|(_, n)| n);
    let now = match current {
        Some(n) => Value::read(f.ty, node_ref(n)).ok(),
        None => default_value(owner, f).ok(),
    };
    if now.as_ref() == Some(value) {
        return Ok(());
    }
    let node = value.to_node(f.ty, current, version)?;
    kv::put(m, field, node);
    Ok(())
}

fn int_range(ty: Type) -> (i64, i64) {
    match ty {
        Type::UInt32 => (0, i64::from(u32::MAX)),
        Type::UInt16 => (0, i64::from(u16::MAX)),
        _ => (i64::from(i32::MIN), i64::from(i32::MAX)),
    }
}

impl Value {
    /// Reads a node as the schema type, as the engine would.
    pub fn read(ty: Type, n: NodeRef<'_>) -> Result<Value, ValueError> {
        Ok(match ty {
            Type::Bool | Type::Bitfield => Value::Bool(boolean(n).ok_or_else(|| shape("a bool", n))?),
            Type::Int32 | Type::UInt32 | Type::UInt16 | Type::AttributeIndex => Value::Int(integer(n).ok_or_else(|| shape("an integer", n))?),
            Type::Float32 => Value::Float(number(n).ok_or_else(|| shape("a number", n))?),
            Type::Vector | Type::QAngle => Value::Vector(vector(n)?),
            Type::Color => Value::Color(Color::read(n)?),
            Type::String | Type::FixedString(_) | Type::NamedValueRef => Value::String(text(n).ok_or_else(|| shape("a string", n))?.to_owned()),
            Type::Resource(_) => {
                let s = text(n).ok_or_else(|| shape("a resource name", n))?;
                // `sub_1800BC130`: empty is a null handle; anything else needs the resource flag.
                if !s.is_empty() && n.flag != Some(Flag::Resource) {
                    return Err(ValueError::Unflagged(s.to_owned()));
                }
                Value::Resource(s.to_owned())
            }
            Type::Enum(e) => Value::Enum(EnumValue::read(enum_of(e)?, n)?),
            Type::FloatInput(_) => Value::FloatInput(FloatInput::read(n)?),
            Type::VecInput(_) => Value::VecInput(VecInput::read(n)?),
            Type::TransformInput => Value::Transform(TransformInput::read(n)?),
            Type::ModelInput => Value::Model(ModelInput::read(n)?),
            Type::Curve => Value::Curve(Curve::read(n)?),
            Type::Gradient => Value::Gradient(Gradient::read(n)?),
            _ => return Err(ValueError::WrongType { field: "value", ty, wanted: "value type" }),
        })
    }

    /// Whether a value can be stored in a field of this type, as the engine would read it back.
    pub fn check(&self, ty: Type, field: &'static str) -> Result<(), ValueError> {
        let wrong = |wanted| Err(ValueError::WrongType { field, ty, wanted });
        match (ty, self) {
            (Type::Bool | Type::Bitfield, Value::Bool(_)) | (Type::Float32, Value::Float(_)) => Ok(()),
            (Type::Int32 | Type::UInt32 | Type::UInt16 | Type::AttributeIndex, Value::Int(i)) => {
                let (lo, hi) = int_range(ty);
                if (lo..=hi).contains(i) {
                    Ok(())
                } else {
                    Err(ValueError::OutOfRange { what: field, value: i.to_string() })
                }
            }
            (Type::Vector | Type::QAngle, Value::Vector(_)) | (Type::Color, Value::Color(_)) => Ok(()),
            (Type::String | Type::NamedValueRef, Value::String(s)) => no_nul(s, field),
            (Type::FixedString(n), Value::String(s)) if s.len() < usize::from(n) => no_nul(s, field),
            (Type::FixedString(_), Value::String(s)) => Err(ValueError::OutOfRange { what: field, value: s.clone() }),
            (Type::Resource(_), Value::Resource(s)) => no_nul(s, field),
            (Type::Enum(e), Value::Enum(v)) => {
                let e = enum_of(e)?;
                match v.name {
                    Some(name) if e.value(name) != Some(v.value) => Err(ValueError::UnknownEnumName { enum_name: e.name, name: name.to_owned() }),
                    None if e.name_of(v.value).is_none() => Err(ValueError::UnknownEnumValue { enum_name: e.name, value: v.value }),
                    _ => Ok(()),
                }
            }
            (Type::FloatInput(_), Value::FloatInput(_))
            | (Type::VecInput(_), Value::VecInput(_))
            | (Type::TransformInput, Value::Transform(_))
            | (Type::ModelInput, Value::Model(_))
            | (Type::Curve, Value::Curve(_))
            | (Type::Gradient, Value::Gradient(_)) => Ok(()),
            _ => wrong(self.kind()),
        }
    }

    /// The node a field of this type holds after being set to the value; `current` keeps its stored form.
    pub fn to_node(&self, ty: Type, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        self.check(ty, "value")?;
        if let Some(c) = current {
            if Value::read(ty, node_ref(c)).as_ref() == Ok(self) {
                return Ok(c.clone());
            }
        }
        match self {
            Value::Bool(b) => build(&Kv::Bool(*b), version),
            Value::Int(i) => build(&Kv::Int(*i), version),
            Value::Float(v) => build(&Kv::Double(*v), version),
            Value::Enum(e) => build(&e.kv(), version),
            Value::Vector(v) => build(&vector_kv(v), version),
            Value::Color(c) => build(&c.kv(), version),
            Value::String(s) => build(&Kv::String(s.clone()), version),
            Value::Resource(s) => {
                let flag = (!s.is_empty()).then_some(Flag::Resource);
                Ok(Node { ty: WireType::String, flag, value: s2_kv3::Val::String(s.clone()) })
            }
            Value::FloatInput(f) => f.to_node(current, version),
            Value::VecInput(v) => v.to_node(current, version),
            Value::Transform(t) => t.to_node(current, version),
            Value::Model(m) => m.to_node(current, version),
            Value::Curve(c) => build(&c.kv(), version),
            Value::Gradient(g) => build(&g.kv(), version),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Value::Bool(_) => "bool",
            Value::Int(_) => "integer",
            Value::Float(_) => "float",
            Value::Enum(_) => "enum value",
            Value::Vector(_) => "vector",
            Value::Color(_) => "colour",
            Value::String(_) => "string",
            Value::Resource(_) => "resource",
            Value::FloatInput(_) => "float input",
            Value::VecInput(_) => "vector input",
            Value::Transform(_) => "transform input",
            Value::Model(_) => "model input",
            Value::Curve(_) => "curve",
            Value::Gradient(_) => "gradient",
        }
    }
}

fn no_nul(s: &str, field: &'static str) -> Result<(), ValueError> {
    if s.contains('\0') {
        Err(ValueError::OutOfRange { what: field, value: s.escape_debug().to_string() })
    } else {
        Ok(())
    }
}
