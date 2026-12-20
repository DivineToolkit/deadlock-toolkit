//! What an absent field means: the engine reads it from a default-constructed instance, and the compiler leaves
//! fields at that value out.

use s2_kv3::{Node, Value as Kv, Version};

use super::kv::{build, node_ref};
use super::{Value, ValueError};
use crate::schema::{schema, Class, DefaultValue, Field, Type};

/// Where a field's default comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DefaultSource {
    /// The dump's `// = x`.
    Dump,
    /// The type's own default in a class the dump made an instance of (zero, false, empty, the input's defaults).
    TypeDefault,
    /// Read in the engine's constructor.
    Engine,
}

/// Defaults of fields the dump gives none for, read in `particles.dll` constructors.
const ENGINE: &[(&str, &str, DefaultValue)] = &[];

/// The node an absent field reads as, with where that comes from; `None` when it is not known.
pub fn default_node(owner: &'static Class, field: &'static Field) -> Option<(Node, DefaultSource)> {
    if let Some((_, _, d)) = ENGINE.iter().find(|(c, f, _)| *c == owner.name && *f == field.name) {
        return from_default(field.ty, d).map(|n| (n, DefaultSource::Engine));
    }
    match &field.default {
        Some(d) => from_default(field.ty, d).map(|n| (n, DefaultSource::Dump)),
        None if owner.dump_defaults => zero(field.ty).map(|n| (n, DefaultSource::TypeDefault)),
        None => None,
    }
}

/// The value an absent field reads as, or why it is not known.
pub(crate) fn default_value(owner: &'static Class, field: &'static Field) -> Result<Value, ValueError> {
    let (node, _) = default_node(owner, field).ok_or(ValueError::UnknownDefault { class: owner.name, field: field.name })?;
    Value::read(field.ty, node_ref(&node))
}

fn kv(ty: Type, d: &DefaultValue) -> Option<Kv> {
    Some(match (ty, d) {
        (Type::Bool | Type::Bitfield, DefaultValue::Bool(b)) => Kv::Bool(*b),
        (Type::Bool | Type::Bitfield, DefaultValue::Number(x)) => Kv::Bool(*x != 0.0),
        (Type::Int32 | Type::UInt32 | Type::UInt16 | Type::AttributeIndex, DefaultValue::Number(x)) if x.fract() == 0.0 => Kv::Int(*x as i64),
        (Type::Float32, DefaultValue::Number(x)) => Kv::Double(*x),
        (Type::Enum(_) | Type::String | Type::FixedString(_) | Type::NamedValueRef, DefaultValue::Str(s)) => Kv::String((*s).to_owned()),
        (Type::Vector | Type::QAngle, DefaultValue::Numbers(v)) if v.len() == 3 => Kv::Array(v.iter().map(|x| Kv::Double(*x)).collect()),
        (Type::Color, DefaultValue::Numbers(v)) if (3..=4).contains(&v.len()) && v.iter().all(|x| x.fract() == 0.0) => {
            Kv::Array(v.iter().map(|x| Kv::Int(*x as i64)).collect())
        }
        (_, DefaultValue::Members(ms)) => {
            let class = class_of(ty)?;
            let s = schema();
            let members = ms.iter().map(|(k, d)| Some(((*k).to_owned(), kv(s.field(class, k)?.1.ty, d)?))).collect::<Option<Vec<_>>>()?;
            Kv::Object(members)
        }
        _ => return None,
    })
}

fn from_default(ty: Type, d: &DefaultValue) -> Option<Node> {
    build(&kv(ty, d)?, Version::V5).ok()
}

/// The class a table-shaped type reads its members against.
pub(crate) fn class_of(ty: Type) -> Option<&'static str> {
    match ty {
        Type::FloatInput(c) | Type::VecInput(c) | Type::Class(c) => Some(c),
        Type::TransformInput => Some("CParticleTransformInput"),
        Type::ModelInput => Some("CParticleModelInput"),
        _ => None,
    }
}

fn zero(ty: Type) -> Option<Node> {
    let v = match ty {
        Type::Bool | Type::Bitfield => Kv::Bool(false),
        Type::Int32 | Type::UInt32 | Type::UInt16 | Type::AttributeIndex => Kv::Int(0),
        Type::Float32 => Kv::Double(0.0),
        Type::Vector | Type::QAngle => Kv::Array(vec![Kv::Double(0.0); 3]),
        Type::String | Type::FixedString(_) | Type::NamedValueRef | Type::Resource(_) => Kv::String(String::new()),
        Type::FloatInput(_) | Type::VecInput(_) | Type::TransformInput | Type::ModelInput | Type::Class(_) | Type::Curve | Type::Gradient => {
            Kv::Object(Vec::new())
        }
        Type::Vec(_) => Kv::Array(Vec::new()),
        Type::Pointer(_) => Kv::Null,
        // The dumper prints every enum of an instance; a missing one, a colour's alpha and unmodelled types are not known.
        _ => return None,
    };
    build(&v, Version::V5).ok()
}
