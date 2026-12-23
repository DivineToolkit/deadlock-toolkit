//! Typed values of fields, read as the engine reads them and written back in the form already stored.

use s2_kv3::{Flag, Node, NodeRef, Value as Kv, Version, WireType};

use super::defaults::default_value;
use super::kv::{self, boolean, build, integer, is_table, member, node_ref, number, numbers, shape, text, Members};
use super::{nested, FloatInput, ModelInput, ObjectValue, TransformInput, ValueError, VecInput};
use crate::schema::{schema, Enum, Type};

/// A field's value. Embedded classes, lists and pointers can be read whole or through the object view.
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
    /// The items of a list field.
    List(Vec<Value>),
    /// An embedded class, or what a pointer points at.
    Object(ObjectValue),
    /// A null pointer.
    Null,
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

pub(super) fn vector(n: NodeRef<'_>) -> Result<[f64; 3], ValueError> {
    match numbers(n).as_deref() {
        Some(&[x, y, z]) => Ok([x, y, z]),
        _ => Err(shape("a vector", n)),
    }
}

pub(super) fn vector_kv(v: &[f64; 3]) -> Kv {
    Kv::Array(v.iter().map(|x| Kv::Double(*x)).collect())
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
            Type::Vec(item) => Value::List(nested::read_list(*item, n)?),
            Type::Pointer(_) if n.ty == WireType::Null => Value::Null,
            Type::Class(c) | Type::Pointer(c) => Value::Object(ObjectValue::read(c, n)?),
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
            | (Type::Gradient, Value::Gradient(_))
            | (Type::Pointer(_), Value::Null) => Ok(()),
            (Type::Vec(item), Value::List(items)) => items.iter().try_for_each(|v| v.check(*item, field)),
            (Type::Class(c) | Type::Pointer(c), Value::Object(o)) => o.check(c, ty, field),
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
        let kept = |kv: &Kv| kv::build_after(kv, current, version, |n| Value::read(ty, n).as_ref() == Ok(self));
        match self {
            Value::Bool(b) => build(&Kv::Bool(*b), version),
            Value::Int(i) => kept(&Kv::Int(*i)),
            Value::Float(v) => kept(&Kv::Double(*v)),
            Value::Enum(e) => build(&e.kv(), version),
            Value::Vector(v) => kept(&vector_kv(v)),
            Value::Color(c) => kept(&c.kv()),
            Value::String(s) => build(&Kv::String(s.clone()), version),
            Value::Resource(s) => {
                let flag = (!s.is_empty()).then_some(Flag::Resource);
                Ok(Node { ty: WireType::String, flag, value: s2_kv3::Val::String(s.clone()) })
            }
            Value::FloatInput(f) => f.to_node(current, version),
            Value::VecInput(v) => v.to_node(current, version),
            Value::Transform(t) => t.to_node(current, version),
            Value::Model(m) => m.to_node(current, version),
            Value::Curve(c) => kept(&c.kv()),
            Value::Gradient(g) => kept(&g.kv()),
            Value::List(items) => match ty {
                Type::Vec(item) => nested::list_node(items, *item, current, version),
                _ => Err(ValueError::WrongType { field: "value", ty, wanted: self.kind() }),
            },
            Value::Object(o) => match ty {
                Type::Class(c) | Type::Pointer(c) => o.to_node(c, current, version),
                _ => Err(ValueError::WrongType { field: "value", ty, wanted: self.kind() }),
            },
            Value::Null => build(&Kv::Null, version),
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
            Value::List(_) => "list",
            Value::Object(o) => o.class(),
            Value::Null => "null pointer",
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
