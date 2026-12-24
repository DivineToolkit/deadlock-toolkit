//! Small hand-made effects.
#![allow(dead_code, reason = "each test file uses part of it")]
#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::sync::Arc;

use s2_kv3::{Compression, Document, Flag, Guid, Header, Node, Val, Version, WireType};
use s2_particle::snapshot::Snapshot;
use s2_particle::{Format, ParticleFile, LATEST};
use s2_particle_sim::op::ClassDef;
use s2_particle_sim::{Attribute, Effect, EffectLimits, Options, Program, Reason, Sim, SimError, State, Tables};
use s2_resource::{FourCC, ResourceBuf};

pub fn s(v: &str) -> Node {
    Node::new(WireType::String, Val::String(v.into()))
}

pub fn res(v: &str) -> Node {
    Node { ty: WireType::String, flag: Some(Flag::Resource), value: Val::String(v.into()) }
}

pub fn int(v: i64) -> Node {
    Node::new(WireType::Int32, Val::Int(v))
}

pub fn num(v: f64) -> Node {
    Node::new(WireType::Double, Val::Double(v))
}

pub fn yes() -> Node {
    Node::new(WireType::True, Val::None)
}

pub fn arr(items: Vec<Node>) -> Node {
    Node::new(WireType::Array, Val::Array(items))
}

pub fn nums(v: &[f64]) -> Node {
    arr(v.iter().map(|v| num(*v)).collect())
}

pub fn ints(v: &[i64]) -> Node {
    arr(v.iter().map(|v| int(*v)).collect())
}

pub fn obj(members: Vec<(&str, Node)>) -> Node {
    Node::new(WireType::Object, Val::Object(members.into_iter().map(|(k, n)| (k.to_owned(), n)).collect()))
}

pub fn class(name: &str, mut members: Vec<(&str, Node)>) -> Node {
    members.insert(0, ("_class", s(name)));
    obj(members)
}

/// An even draw, one per particle.
pub fn uniform(min: f64, max: f64) -> Node {
    obj(vec![
        ("m_nType", s("PF_TYPE_RANDOM_UNIFORM")),
        ("m_flRandomMin", num(min)),
        ("m_flRandomMax", num(max)),
        ("m_nRandomMode", s("PF_RANDOM_MODE_CONSTANT")),
    ])
}

pub fn varying(min: f64, max: f64) -> Node {
    obj(vec![
        ("m_nType", s("PF_TYPE_RANDOM_UNIFORM")),
        ("m_flRandomMin", num(min)),
        ("m_flRandomMax", num(max)),
        ("m_nRandomMode", s("PF_RANDOM_MODE_VARYING")),
    ])
}

pub fn burst(count: f64) -> Node {
    class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(count))])
}

pub fn init(field: Attribute, value: Node) -> Node {
    class("C_INIT_InitFloat", vec![("m_nOutputField", int(field.index() as i64)), ("m_InputValue", value)])
}

pub fn decay() -> Node {
    class("C_OP_Decay", vec![])
}

pub fn effect(members: Vec<(&str, Node)>) -> ParticleFile {
    let mut all = vec![("m_nBehaviorVersion", int(12))];
    all.extend(members);
    file(class("CParticleSystemDefinition", all))
}

pub fn file(root: Node) -> ParticleFile {
    let mut buf = ResourceBuf::new(1);
    let header = Header {
        version: Version::V5,
        format: Format::Vpcf(LATEST).guid().unwrap_or(Guid::GENERIC),
        compression: Compression::Lz4 { frame_size: 16384 },
        dict_id: 0,
    };
    buf.push(FourCC::DATA, Document::new(header, root).encode().unwrap()).unwrap();
    ParticleFile::read(&buf.encode()).unwrap()
}

pub fn program(file: &ParticleFile) -> Arc<Program> {
    Arc::new(Program::build(file).unwrap())
}

/// The program of a crate that does not have this class, whichever others come.
pub fn program_without(file: &ParticleFile, class: &str) -> Arc<Program> {
    let others: Vec<_> = s2_particle_sim::REGISTRY.iter().copied().filter(|d| d.name != class).collect();
    Arc::new(Program::build_with(file, &others).unwrap())
}

pub fn sim(file: &ParticleFile, seed: u32) -> Sim {
    Sim::new(program(file), Arc::new(Tables::substitute()), Options::seeded(seed)).unwrap()
}

/// As the game plays it, with this number for the address and the clock.
pub fn unseeded(file: &ParticleFile, number: u32) -> Sim {
    Sim::new(program(file), Arc::new(Tables::substitute()), Options::unseeded(number)).unwrap()
}

/// Files by the names children are given by; the one that plays is `root`.
pub type Files = Vec<(&'static str, ParticleFile)>;

fn find(files: &Files) -> impl FnMut(&str) -> Option<ParticleFile> + '_ {
    |name| files.iter().find(|(n, _)| *n == name).map(|(_, f)| f.clone())
}

pub fn load_effect(files: &Files, limits: EffectLimits) -> Result<Effect, SimError> {
    Effect::load("root", find(files), limits)
}

pub fn play_with(files: &Files, options: Options) -> Sim {
    load_effect(files, EffectLimits::default()).unwrap().play(Arc::new(Tables::substitute()), options).unwrap()
}

pub fn play(files: &Files) -> Sim {
    play_with(files, Options::seeded(100))
}

/// The same with this class in place of the crate's own.
pub fn play_class(files: &Files, class: &'static ClassDef, options: Options) -> Sim {
    let registry: Vec<_> = s2_particle_sim::REGISTRY.iter().copied().filter(|d| d.name != class.name).chain([class]).collect();
    let effect = Effect::load_with("root", find(files), EffectLimits::default(), &registry).unwrap();
    effect.play(Arc::new(Tables::substitute()), options).unwrap()
}

/// The reasons of the first function that has some.
pub fn reasons(file: &ParticleFile) -> Vec<Reason> {
    let p = program(file);
    let found = p.report().functions.iter().find_map(|f| match &f.state {
        State::Implemented => None,
        State::Approximate(r) => Some(r.clone()),
        State::Missing(r) => Some(vec![r.clone()]),
        _ => None,
    });
    found.unwrap_or_default()
}

pub fn ids(sim: &Sim) -> Vec<i32> {
    (0..sim.count()).map(|i| sim.particles().int(Attribute::ID, i)).collect()
}

pub const FRAME: f32 = 1.0 / 60.0;

/// `astro_marksman_projectile_impact_flash`, with its values.
pub fn impact_flash() -> ParticleFile {
    let flip = |mut n: Node| {
        if let Val::Object(m) = &mut n.value {
            m.push(("m_bHasRandomSignFlip".to_owned(), yes()));
        }
        n
    };
    effect(vec![
        ("m_nMaxParticles", int(8)),
        ("m_Emitters", arr(vec![burst(1.0)])),
        (
            "m_Initializers",
            arr(vec![
                init(Attribute::LIFETIME, uniform(0.1, 0.2)),
                class("C_INIT_InitFloat", vec![("m_InputValue", uniform(30.0, 50.0))]),
                init(Attribute::ALPHA, num(1.0)),
                class("C_INIT_CreateWithinSphereTransform", vec![("m_fRadiusMax", num(3.0))]),
                init(Attribute::ROTATION, flip(uniform(0.0, 360.0))),
                class("C_INIT_RandomColor", vec![("m_ColorMin", ints(&[228, 101, 38])), ("m_ColorMax", ints(&[226, 137, 74]))]),
            ]),
        ),
        (
            "m_Operators",
            arr(vec![
                class("C_OP_InterpolateRadius", vec![("m_flStartScale", num(0.0)), ("m_flEndScale", num(1.5)), ("m_flBias", num(0.75))]),
                decay(),
                class("C_OP_FadeOutSimple", vec![("m_flFadeOutTime", num(0.5))]),
            ]),
        ),
        (
            "m_Renderers",
            arr(vec![class(
                "C_OP_RenderSprites",
                vec![
                    ("m_nOutputBlendMode", s("PARTICLE_OUTPUT_BLEND_MODE_ADD")),
                    ("m_flSelfIllumAmount", num(1.0)),
                    ("m_flDiffuseAmount", num(0.0)),
                    ("m_flOverbrightFactor", num(20.0)),
                    ("m_flAddSelfAmount", num(1.0)),
                    ("m_flMaxSize", num(0.35)),
                    ("m_flStartFadeSize", num(0.1)),
                    ("m_flEndFadeSize", num(0.35)),
                    ("m_vecTexturesInput", arr(vec![obj(vec![("m_hTexture", res("materials/particle/flare.vtex"))])])),
                ],
            )]),
        ),
    ])
}

/// A snapshot of these columns: names, types and numbers one after the other.
pub fn snapshot(count: u64, columns: Vec<(&str, &str, Vec<f32>)>) -> Arc<Snapshot> {
    let (mut data, mut list) = (Vec::new(), Vec::new());
    for (name, kind, numbers) in columns {
        let member = |v: usize| int(i64::try_from(v).unwrap());
        list.push(obj(vec![("name", s(name)), ("type", s(kind)), ("data_offset", member(data.len())), ("data_size", member(numbers.len() * 4))]));
        data.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
    }
    let root = obj(vec![("num_particles", int(i64::try_from(count).unwrap())), ("attributes", arr(list))]);
    let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    let mut buf = ResourceBuf::new(1);
    buf.push(FourCC::DATA, Document::new(header, root).encode().unwrap()).unwrap();
    // The top bit says that the bytes are stored as they are.
    let size = u32::try_from(data.len()).unwrap() | 0x8000_0000;
    buf.push(FourCC::SNAP, [&size.to_le_bytes()[..], &data].concat()).unwrap();
    Arc::new(Snapshot::read(&buf.encode()).unwrap())
}
