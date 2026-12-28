//! What an absent field means: the engine reads it from a default-constructed instance, and the compiler leaves
//! fields at that value out.

use s2_kv3::{Flag, Node, Val, Value as Kv, Version, WireType};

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

const F: &str = "CParticleFunction";

/// Defaults of fields the dump gives none for, read in `particles.dll` constructors: the function base constructor
/// `sub_1800A04E0` that every function class calls first and none overwrites, and the list bases each class sets at
/// offset 480 (all emitters -1, all initializers -1, all pre-emission operators false).
const ENGINE: &[(&str, &str, DefaultValue)] = &[
    (F, "m_flOpStrength", DefaultValue::Members(&[("m_flLiteralValue", DefaultValue::Number(1.0))])),
    (F, "m_nOpEndCapState", DefaultValue::Str("PARTICLE_ENDCAP_ALWAYS_ON")),
    (F, "m_nToolsState", DefaultValue::Str("PARTICLE_TOOLS_STATE_ALWAYS_ON")),
    (F, "m_flOpStartFadeInTime", DefaultValue::Number(0.0)),
    (F, "m_flOpEndFadeInTime", DefaultValue::Number(0.0)),
    (F, "m_flOpStartFadeOutTime", DefaultValue::Number(0.0)),
    (F, "m_flOpEndFadeOutTime", DefaultValue::Number(0.0)),
    (F, "m_flOpFadeOscillatePeriod", DefaultValue::Number(0.0)),
    (F, "m_bNormalizeToStopTime", DefaultValue::Bool(false)),
    (F, "m_flOpTimeOffsetMin", DefaultValue::Number(0.0)),
    (F, "m_flOpTimeOffsetMax", DefaultValue::Number(0.0)),
    (F, "m_nOpTimeOffsetSeed", DefaultValue::Number(0.0)),
    (F, "m_nOpTimeScaleSeed", DefaultValue::Number(0.0)),
    (F, "m_flOpTimeScaleMin", DefaultValue::Number(1.0)),
    (F, "m_flOpTimeScaleMax", DefaultValue::Number(1.0)),
    (F, "m_bDisableOperator", DefaultValue::Bool(false)),
    (F, "m_Notes", DefaultValue::Str("")),
    ("CParticleFunctionEmitter", "m_nEmitterIndex", DefaultValue::Number(-1.0)),
    ("CParticleFunctionInitializer", "m_nAssociatedEmitterIndex", DefaultValue::Number(-1.0)),
    ("CParticleFunctionPreEmission", "m_bRunOnce", DefaultValue::Bool(false)),
];

/// Resource handles a constructor in `particles.dll` sets to a named resource. These six are every use of a resource
/// name the DLL holds (its other names are run-time fallbacks), so every other handle is constructed null.
const RESOURCES: &[(&str, &str, &str)] = &[
    // `sub_18035AB50`
    ("TextureGroup_t", "m_hTexture", "materials/particle/base_sprite.vtex"),
    // `sub_18031B8A0`, the element of `C_OP_RenderProjected.m_vecProjectedMaterials`
    ("RenderProjectedMaterial_t", "m_hMaterial", "materials/particle/base_projected.vmat"),
    // `sub_180314BD0`, `sub_180315B90`, `sub_18030FBB0`
    ("C_OP_RenderBlobs", "m_hMaterial", "materials/dev/roomwalls_white.vmat"),
    ("C_OP_RenderGpuImplicit", "m_hMaterial", "materials/dev/roomwalls_white.vmat"),
    ("C_OP_RenderPoints", "m_hMaterial", "materials/dev/roomwalls_white.vmat"),
    // `sub_1802C0DC0`
    ("C_OP_RenderCables", "m_hMaterial", "particles/dev/dev_cables_preview_material.vmat"),
];

/// The node a resource handle is: the name with the resource flag, or an empty string for a null handle.
pub(crate) fn resource_node(name: &str) -> Node {
    let flag = (!name.is_empty()).then_some(Flag::Resource);
    Node { ty: WireType::String, flag, value: Val::String(name.to_owned()) }
}

/// The node an absent field reads as, with where that comes from; `None` when it is not known.
pub fn default_node(owner: &'static Class, field: &'static Field) -> Option<(Node, DefaultSource)> {
    if let Some((_, _, d)) = ENGINE.iter().find(|(c, f, _)| *c == owner.name && *f == field.name) {
        return from_default(field.ty, d).map(|n| (n, DefaultSource::Engine));
    }
    if let Type::Resource(_) = field.ty {
        let name = RESOURCES.iter().find(|(c, f, _)| *c == owner.name && *f == field.name).map_or("", |(_, _, n)| n);
        return Some((resource_node(name), DefaultSource::Engine));
    }
    match &field.default {
        Some(d) => from_default(field.ty, d).map(|n| (n, DefaultSource::Dump)),
        None if owner.dump_defaults => zero(field.ty).map(|n| (n, DefaultSource::TypeDefault)),
        None => None,
    }
}

/// Defaults an owner gives fields of an object inside it that is not stored, over those of the object's class.
pub(super) type Given = &'static [(&'static str, DefaultValue)];

fn given(own: Given, field: &Field) -> Option<&'static DefaultValue> {
    own.iter().find(|(k, _)| *k == field.name).map(|(_, d)| d)
}

/// [`default_node`] for a field of an object whose owner gives it `own`.
pub(super) fn default_in(own: Given, owner: &'static Class, field: &'static Field) -> Option<(Node, DefaultSource)> {
    match given(own, field) {
        Some(d) => from_default(field.ty, d).map(|n| (n, DefaultSource::Dump)),
        None => default_node(owner, field),
    }
}

/// What the field gives the object it embeds when none is stored. Inputs have their own reading of absent members.
pub(super) fn given_inside(own: Given, field: &'static Field) -> Given {
    match (field.ty, given(own, field).or(field.default.as_ref())) {
        (Type::Class(_), Some(DefaultValue::Members(m))) => m,
        _ => &[],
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
        // `Color()` is opaque black; the saver writes alpha 255 as three components.
        Type::Color => Kv::Array(vec![Kv::Int(0); 3]),
        Type::String | Type::FixedString(_) | Type::NamedValueRef => Kv::String(String::new()),
        Type::FloatInput(_) | Type::VecInput(_) | Type::TransformInput | Type::ModelInput | Type::Class(_) | Type::Curve | Type::Gradient => {
            Kv::Object(Vec::new())
        }
        Type::Vec(_) => Kv::Array(Vec::new()),
        Type::Pointer(_) => Kv::Null,
        // The dumper prints every enum of an instance; a missing one and unmodelled types are not known. Resources
        // never reach here: `default_node` answers them.
        _ => return None,
    };
    build(&v, Version::V5).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_defaults_name_real_fields_and_build() {
        let s = schema();
        for (class, field, d) in ENGINE {
            let (owner, f) = s.field(class, field).unwrap();
            assert_eq!(owner.name, *class, "{field}");
            assert!(from_default(f.ty, d).is_some(), "{class}.{field}");
            assert_eq!(default_node(owner, f).map(|(_, s)| s), Some(DefaultSource::Engine));
        }
    }

    #[test]
    fn resource_defaults_name_real_handles() {
        let s = schema();
        for (class, field, name) in RESOURCES {
            let (owner, f) = s.field(class, field).unwrap();
            assert_eq!(owner.name, *class);
            assert!(matches!(f.ty, Type::Resource(_)), "{class}.{field}");
            assert_eq!(Value::read(f.ty, node_ref(&default_node(owner, f).unwrap().0)), Ok(Value::Resource((*name).to_owned())));
        }
        // Every other handle is null, from the engine's constructors.
        let (owner, f) = s.field("CParticleSystemDefinition", "m_hFallback").unwrap();
        let (n, source) = default_node(owner, f).unwrap();
        assert_eq!((Value::read(f.ty, node_ref(&n)), source), (Ok(Value::Resource(String::new())), DefaultSource::Engine));
    }

    #[test]
    fn every_dump_default_builds() {
        let s = schema();
        for c in s.classes {
            for f in c.fields {
                if let (Some(d), false) = (&f.default, matches!(f.ty, Type::Other(_))) {
                    let n = from_default(f.ty, d);
                    let n = n.unwrap_or_else(|| panic!("{}.{}: {d:?}", c.name, f.name));
                    // Value types read back; embedded classes are views, not values.
                    if !matches!(f.ty, Type::Class(_) | Type::Vec(_) | Type::Pointer(_) | Type::Other(_)) {
                        Value::read(f.ty, node_ref(&n)).unwrap_or_else(|e| panic!("{}.{}: {e}", c.name, f.name));
                    }
                }
            }
        }
    }
}
