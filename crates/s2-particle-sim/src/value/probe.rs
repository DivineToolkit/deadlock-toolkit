use std::sync::Arc;

use s2_particle::typed::{ObjectRef, Value};
use s2_particle::{Entry, List, ParticleFile};

use super::kinds::{kinds, walk};
use super::still::Still;
use super::{AnyTransform, FloatValue, Kinds, Setup, VectorValue};
use crate::attribute::{Attribute, AttributeKind};
use crate::coverage::Probe;
use crate::error::SimError;
use crate::point::ControlPoint;
use crate::program::Definition;
use crate::step::Time;
use crate::store::Cell;
use crate::tables::Tables;

const PARTICLES: usize = 9;

/// Evaluates every input of a file of the latest version, whether or not its class runs, in a system `ages` old.
pub(crate) fn probe_values(file: &ParticleFile, tables: &Arc<Tables>, ages: &[f32], out: &mut Probe) -> Result<(), SimError> {
    let system = file.system();
    let version = Definition::read(system.typed()?)?.behavior_version;
    let stills: Vec<Still> = ages.iter().map(|age| still(tables, *age)).collect();
    for f in List::ALL.into_iter().flat_map(|l| system.functions(l)).filter_map(Entry::function) {
        if let Ok(object) = f.typed() {
            probe_object(object, Setup::new(f.list, version, 0), stills.as_slice(), out);
        }
    }
    Ok(())
}

fn probe_object(object: ObjectRef<'_>, mut setup: Setup, stills: &[Still], out: &mut Probe) {
    walk(object, &mut |v| {
        let evaluated = match v {
            Value::FloatInput(f) => FloatValue::new(f, &mut setup).map(|v| stills.iter().all(|s| float_is_finite(&v, s, &setup))),
            Value::VecInput(i) => VectorValue::new(i, &mut setup).map(|v| stills.iter().all(|s| vector_is_finite(&v, s, &setup))),
            Value::Transform(t) => AnyTransform::new(t).map(|t| {
                stills.iter().all(|s| {
                    let t = t.at(&mut s.ready(&setup), s.time.current - 0.01);
                    t.position.iter().chain(&t.rotation).all(|v| v.is_finite())
                })
            }),
            Value::Gradient(_) => {
                let mut named = Kinds::new();
                kinds(v, &mut named);
                return named.into_iter().for_each(|k| *out.kinds.entry(k).or_default() += 1);
            }
            _ => return,
        };
        out.inputs += 1;
        setup.unproven.drain(..).for_each(|why| *out.unproven.entry(why.to_owned()).or_default() += 1);
        match evaluated {
            Ok(finite) => {
                let mut named = Kinds::new();
                kinds(v, &mut named);
                named.into_iter().for_each(|k| *out.kinds.entry(k).or_default() += 1);
                out.not_finite += usize::from(!finite);
            }
            Err(kind) => *out.not_evaluated.entry(kind).or_default() += 1,
        }
    });
}

fn float_is_finite(v: &FloatValue, still: &Still, setup: &Setup) -> bool {
    let mut s = still.ready(setup);
    let reader = v.reader(&mut s);
    let each = (0..PARTICLES).all(|i| reader.at(&s, i).is_finite());
    each && v.collection(&mut s).is_finite()
}

fn vector_is_finite(v: &VectorValue, still: &Still, setup: &Setup) -> bool {
    let mut s = still.ready(setup);
    let mut reader = v.reader(&mut s);
    let each = (0..PARTICLES).all(|i| reader.at(&mut s, i).iter().all(|v| v.is_finite()));
    each && v.collection(&mut s).iter().all(|v| v.is_finite())
}

/// Particles born over the system's life, some past the end of theirs and some that never lived.
fn still(tables: &Arc<Tables>, age: f32) -> Still {
    let mut s = Still::with_tables(PARTICLES, tables.clone());
    s.time = Time { current: age, previous: age - 0.02, dt: if age > 0.0 { 0.02 } else { 0.0 }, ..Time::default() };
    let mut some = |span: f32| (s.random.query() - 0.5) * span;
    for i in 0..PARTICLES {
        for a in Attribute::all().filter(|a| *a != Attribute::ID) {
            let cell = match a.kind() {
                AttributeKind::Float => Cell::Float(some(4.0)),
                AttributeKind::Vector => Cell::Vector([some(500.0), some(500.0), some(500.0)]),
                AttributeKind::Bones | AttributeKind::Int | AttributeKind::Opaque => Cell::Int(some(100.0) as i32),
            };
            s.particles.set(a, i, cell);
        }
        s.particles.set_float(Attribute::CREATION_TIME, i, age * i as f32 / PARTICLES as f32);
        s.particles.set_float(Attribute::LIFETIME, i, i as f32 * 0.5);
    }
    for i in 0..4 {
        s.points.set(i, ControlPoint::at([some(1000.0), some(1000.0), some(1000.0)]), age * 0.5);
    }
    s.particles.keep_initial(0..PARTICLES);
    s
}
