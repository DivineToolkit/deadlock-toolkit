//! The kinds of value a function's stored fields hold, by the engine's names.

use std::collections::BTreeSet;

use s2_particle::schema::Type;
use s2_particle::typed::{FloatInput, FloatMap, FloatSource, ObjectRef, Value, VecInput};

use super::{FloatValue, Setup, VectorValue};
use crate::attribute::AttributeSet;

/// Kinds other than plain stored values.
pub(crate) type Kinds = BTreeSet<String>;

pub(crate) fn float_source_name(s: &FloatSource) -> &'static str {
    match s {
        FloatSource::Literal(_) => "PF_TYPE_LITERAL",
        FloatSource::Random { .. } => "PF_TYPE_RANDOM_UNIFORM",
        FloatSource::ControlPoint { .. } => "PF_TYPE_CONTROL_POINT_COMPONENT",
        FloatSource::Invalid => "PF_TYPE_INVALID",
        FloatSource::RandomBiased { .. } => "PF_TYPE_RANDOM_BIASED",
        FloatSource::CollectionAge => "PF_TYPE_COLLECTION_AGE",
        FloatSource::EndcapAge => "PF_TYPE_ENDCAP_AGE",
        FloatSource::ControlPointChangeAge { .. } => "PF_TYPE_CONTROL_POINT_CHANGE_AGE",
        FloatSource::ControlPointSpeed { .. } => "PF_TYPE_CONTROL_POINT_SPEED",
        FloatSource::ControlPointDistance { .. } => "PF_TYPE_CONTROL_POINT_DISTANCE",
        FloatSource::Noise(_) => "PF_TYPE_PARTICLE_NOISE",
        FloatSource::ParticleAge => "PF_TYPE_PARTICLE_AGE",
        FloatSource::ParticleAgeNormalized => "PF_TYPE_PARTICLE_AGE_NORMALIZED",
        FloatSource::ParticleFloat { .. } => "PF_TYPE_PARTICLE_FLOAT",
        FloatSource::ParticleInitialFloat { .. } => "PF_TYPE_PARTICLE_INITIAL_FLOAT",
        FloatSource::ParticleVectorComponent { .. } => "PF_TYPE_PARTICLE_VECTOR_COMPONENT",
        FloatSource::ParticleSpeed => "PF_TYPE_PARTICLE_SPEED",
        FloatSource::ParticleNumber { .. } => "PF_TYPE_PARTICLE_NUMBER",
        FloatSource::ParticleNumberNormalized => "PF_TYPE_PARTICLE_NUMBER_NORMALIZED",
        FloatSource::RopeSegment { .. } => "PF_TYPE_PARTICLE_ROPE_SEGMENT",
        FloatSource::RopeSegmentNormalized => "PF_TYPE_PARTICLE_ROPE_SEGMENT_NORMALIZED",
        FloatSource::Other(e) => e.name.unwrap_or("unnamed float type"),
        _ => "unnamed float type",
    }
}

pub(super) fn map_name(m: &FloatMap) -> &'static str {
    match m {
        FloatMap::Direct => "PF_MAP_TYPE_DIRECT",
        FloatMap::Mult { .. } => "PF_MAP_TYPE_MULT",
        FloatMap::Remap { .. } => "PF_MAP_TYPE_REMAP",
        FloatMap::RemapBiased { .. } => "PF_MAP_TYPE_REMAP_BIASED",
        FloatMap::Curve { .. } => "PF_MAP_TYPE_CURVE",
        FloatMap::Notched { .. } => "PF_MAP_TYPE_NOTCHED",
        FloatMap::Round { .. } => "PF_MAP_TYPE_ROUND",
        FloatMap::Mod { .. } => "PF_MAP_TYPE_MOD",
        FloatMap::Other(e) => e.name.unwrap_or("unnamed map type"),
        _ => "unnamed map type",
    }
}

pub(crate) fn vector_kind_name(v: &VecInput) -> &'static str {
    match v {
        VecInput::Literal(_) => "PVEC_TYPE_LITERAL",
        VecInput::LiteralColor(_) => "PVEC_TYPE_LITERAL_COLOR",
        VecInput::ControlPoint { .. } => "PVEC_TYPE_CP_VALUE",
        VecInput::Random { .. } => "PVEC_TYPE_RANDOM_UNIFORM",
        VecInput::Components(_) => "PVEC_TYPE_FLOAT_COMPONENTS",
        VecInput::Gradient { .. } => "PVEC_TYPE_FLOAT_INTERP_GRADIENT",
        VecInput::Invalid => "PVEC_TYPE_INVALID",
        VecInput::ParticleVector { .. } => "PVEC_TYPE_PARTICLE_VECTOR",
        VecInput::ParticleInitialVector { .. } => "PVEC_TYPE_PARTICLE_INITIAL_VECTOR",
        VecInput::ParticleVelocity { .. } => "PVEC_TYPE_PARTICLE_VELOCITY",
        VecInput::ControlPointRelativePosition { .. } => "PVEC_TYPE_CP_RELATIVE_POSITION",
        VecInput::ControlPointRelativeDir { .. } => "PVEC_TYPE_CP_RELATIVE_DIR",
        VecInput::InterpClamped { .. } => "PVEC_TYPE_FLOAT_INTERP_CLAMPED",
        VecInput::InterpOpen { .. } => "PVEC_TYPE_FLOAT_INTERP_OPEN",
        VecInput::RandomOffset { .. } => "PVEC_TYPE_RANDOM_UNIFORM_OFFSET",
        VecInput::ControlPointDelta { .. } => "PVEC_TYPE_CP_DELTA",
        VecInput::Other(e) => e.name.unwrap_or("unnamed vector type"),
        _ => "unnamed vector type",
    }
}

fn float_kinds(f: &FloatInput, out: &mut Kinds) {
    match f.source {
        FloatSource::Literal(_) | FloatSource::Invalid => {}
        FloatSource::Random { .. } | FloatSource::RandomBiased { .. } => {
            out.insert(float_source_name(&f.source).to_owned());
        }
        _ => {
            out.insert(float_source_name(&f.source).to_owned());
            if f.map != FloatMap::Direct {
                out.insert(map_name(&f.map).to_owned());
            }
        }
    }
}

/// The float inputs inside a value.
fn floats(v: &Value) -> Vec<&FloatInput> {
    match v {
        Value::FloatInput(f) => vec![f],
        Value::VecInput(VecInput::Components(c)) => c.iter().collect(),
        Value::VecInput(VecInput::Gradient { input, .. } | VecInput::InterpClamped { input, .. } | VecInput::InterpOpen { input, .. }) => {
            vec![input]
        }
        _ => Vec::new(),
    }
}

/// Adds the kinds a value needs beyond stored literals.
pub(super) fn kinds(v: &Value, out: &mut Kinds) {
    floats(v).into_iter().for_each(|f| float_kinds(f, out));
    match v {
        Value::VecInput(VecInput::Literal(_) | VecInput::LiteralColor(_)) => {}
        Value::VecInput(i) => {
            out.insert(vector_kind_name(i).to_owned());
        }
        // The empty name is no transform (`38B240`).
        Value::Transform(t) if !matches!(t.kind.value, 0 | 2) && !(t.kind.value == 1 && t.name.is_empty()) => {
            out.insert(t.kind.name.unwrap_or("unnamed transform type").to_owned());
        }
        Value::Model(m) if m.kind.value != 0 => {
            out.insert(m.kind.name.unwrap_or("unnamed model type").to_owned());
        }
        Value::Curve(c) if !c.keys.is_empty() => {
            out.insert("curve field".to_owned());
        }
        Value::Gradient(g) if !g.stops.is_empty() => {
            out.insert("gradient field".to_owned());
        }
        _ => {}
    }
}

/// Every stored value of an object and of the objects inside it, a repeated key once.
pub(super) fn walk(object: ObjectRef<'_>, visit: &mut dyn FnMut(&Value)) {
    let mut seen = BTreeSet::new();
    for (name, _) in object.stored() {
        if !seen.insert(name) {
            continue;
        }
        let Ok(f) = object.field(name) else { continue };
        match f.field.ty {
            Type::Class(_) => {
                if let Ok(o) = object.object(name) {
                    walk(o, visit);
                }
            }
            Type::Vec(_) => object.objects(name).into_iter().flatten().for_each(|o| walk(o, visit)),
            _ => {
                if let Ok(Some(v)) = object.get(name) {
                    visit(&v);
                }
            }
        }
    }
}

/// Adds the kinds of every stored value of an object.
pub(crate) fn walk_kinds(object: ObjectRef<'_>, out: &mut Kinds) {
    walk(object, &mut |v| kinds(v, out));
}

/// How many integers the engine draws for an input at creation: one per random number in constant mode.
pub(crate) fn constant_draws(v: &Value) -> usize {
    let constant = |f: &&&FloatInput| matches!(f.source, FloatSource::Random { mode, .. } | FloatSource::RandomBiased { mode, .. } if mode.value == 0);
    floats(v).iter().filter(constant).count()
}

/// The attributes a function's inputs read now and as created (`38CC90`, `3962C0`).
pub(crate) fn input_reads(object: ObjectRef<'_>, mut setup: Setup) -> (AttributeSet, AttributeSet) {
    walk(object, &mut |v| match v {
        // What a kind not evaluated reads is not known.
        Value::FloatInput(f) => drop(FloatValue::new(f, &mut setup)),
        Value::VecInput(i) => drop(VectorValue::new(i, &mut setup)),
        _ => {}
    });
    (setup.reads, setup.initial)
}
