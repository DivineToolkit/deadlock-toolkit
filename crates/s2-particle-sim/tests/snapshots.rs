//! Effects that start from particles stored in a file.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle::snapshot::Snapshot;
use s2_particle::ParticleFile;
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::{EffectLimits, Options, Sim, Tables};

/// The first `count` of five entries: places 10, 20, ... along x, radii 1, 2, ...
fn five(more: Vec<(&str, &str, Vec<f32>)>) -> Arc<Snapshot> {
    let places = (1..6u8).flat_map(|i| [f32::from(i) * 10.0, 0.0, 0.0]).collect();
    let mut columns = vec![("position", "float3", places), ("radius", "float", (1..6u8).map(f32::from).collect())];
    columns.extend(more);
    snapshot(5, columns)
}

fn values(sim: &Sim, a: Attribute) -> Vec<f32> {
    (0..sim.count())
        .map(|i| match sim.particles().get(a, i) {
            Cell::Vector([x, ..]) | Cell::Float(x) => x,
            Cell::Int(n) => n as f32,
            Cell::Bones([b, ..]) => f32::from(b),
            _ => f32::NAN,
        })
        .collect()
}

fn take(attribute: i64, more: Vec<(&str, Node)>) -> Node {
    class("C_INIT_InitFromCPSnapshot", [vec![("m_nControlPointNumber", int(2)), ("m_nAttributeToWrite", int(attribute))], more].concat())
}

/// An effect of `count` particles, started with the snapshot at point 2.
fn started(count: f64, inits: Vec<Node>, ops: Vec<Node>, snapshot: Option<Arc<Snapshot>>) -> Sim {
    let e = effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(inits)), ("m_Operators", arr(ops))]);
    let mut sim = sim(&e, 1);
    assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
    assert!(sim.set_snapshot(2, snapshot));
    sim.step(FRAME);
    sim
}

fn taken(attribute: Attribute, more: Vec<(&str, Node)>) -> Vec<f32> {
    let sim = started(7.0, vec![take(attribute.index() as i64, more)], vec![], Some(five(vec![])));
    values(&sim, attribute)
}

// 15D350
#[test]
fn particles_take_entry_after_entry() {
    let world = || ("m_nLocalSpaceCP", int(-1));
    let radii = |more: Vec<(&'static str, Node)>| taken(Attribute::RADIUS, [vec![world()], more].concat());
    assert_eq!(radii(vec![]), [1.0, 2.0, 3.0, 4.0, 5.0, 1.0, 2.0]);
    assert_eq!(radii(vec![("m_bReverse", yes())]), [5.0, 4.0, 3.0, 2.0, 1.0, 5.0, 4.0]);
    assert_eq!(radii(vec![("m_nSnapShotIncrement", num(2.0))]), [1.0, 3.0, 5.0, 2.0, 4.0, 1.0, 3.0]);
    assert_eq!(radii(vec![("m_nManualSnapshotIndex", num(7.9))]), [3.0; 7]);
    assert_eq!(radii(vec![("m_nManualSnapshotIndex", num(-3.0))]), [1.0; 7]);
    // Nothing is taken for a part of the snapshot, or when it has no such column.
    assert_eq!(radii(vec![("m_strSnapshotSubset", s("head"))]), [5.0; 7]);
    assert_eq!(radii(vec![("m_nAttributeToRead", int(7))]), [5.0; 7]);
    // Vectors go on by twice the increment less one.
    let places = |more: Vec<(&'static str, Node)>| taken(Attribute::POSITION, more);
    assert_eq!(places(vec![("m_nSnapShotIncrement", num(2.0))]), [10.0, 40.0, 20.0, 50.0, 30.0, 10.0, 40.0]);
    assert_eq!(places(vec![("m_nSnapShotIncrement", num(3.0))]), [10.0; 7]);
    // By the seed of its own a second run gives the same, whatever else draws.
    let seeded = radii(vec![("m_bRandom", yes()), ("m_nRandomSeed", int(5))]);
    assert_eq!(seeded, radii(vec![("m_bRandom", yes()), ("m_nRandomSeed", int(5))]));
    assert!(seeded.iter().all(|r| (1.0..=5.0).contains(r)) && seeded.iter().any(|r| *r != seeded[0]));
}

// 15D350, 498A0
#[test]
fn places_velocities_and_angles_are_in_the_space_of_a_point() {
    let velocities = ("velocity", "float3", vec![64.0; 15]);
    let yaws = ("yaw", "float", vec![0.5; 5]);
    let e = effect(vec![
        ("m_Emitters", arr(vec![burst(1.0)])),
        ("m_Initializers", arr(vec![take(0, vec![]), take(12, vec![("m_bLocalSpaceAngles", yes())]), take(2, vec![])])),
    ]);
    let mut sim = sim(&e, 1);
    // Turned by a quarter about z.
    let point = ControlPoint { position: [0.0, 0.0, 100.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
    sim.set_point(0, point);
    sim.set_snapshot(2, Some(five(vec![velocities, yaws])));
    sim.step(FRAME);
    sim.step(FRAME);
    let p = sim.particles();
    assert_eq!(p.vector(Attribute::POSITION, 0), [0.0, 10.0, 100.0]);
    let moved = math::sub(p.vector(Attribute::POSITION, 0), p.vector(Attribute::PREVIOUS_POSITION, 0));
    assert!(moved[0] < 0.0 && (moved[1] + moved[0]).abs() < 1e-5 && (moved[1] - moved[2]).abs() < 1e-5, "{moved:?}");
    assert!((p.float(Attribute::YAW, 0) - 2.0708).abs() < 1e-4);
}

fn follow(more: Vec<(&'static str, Node)>) -> Vec<f32> {
    let op = class("C_OP_SetFromCPSnapshot", [vec![("m_nControlPointNumber", int(2)), ("m_nLocalSpaceCP", int(-1))], more].concat());
    let mut sim = started(7.0, vec![], vec![op], Some(five(vec![])));
    sim.step(FRAME);
    values(&sim, Attribute::POSITION)
}

// 2047F0
#[test]
fn an_operator_puts_particles_at_the_entries() {
    assert_eq!(follow(vec![]), [10.0, 20.0, 30.0, 40.0, 50.0, 10.0, 20.0]);
    // It starts again at the start, not at the first entry.
    assert_eq!(follow(vec![("m_nSnapShotStartPoint", num(3.0))]), [40.0, 50.0, 40.0, 50.0, 40.0, 50.0, 40.0]);
    let between = follow(vec![("m_nSnapShotStartPoint", num(2.25)), ("m_bSubSample", yes())]);
    assert_eq!(between, [32.5, 42.5, 32.5, 42.5, 32.5, 42.5, 32.5]);
    // Once before the first frame shows and once in it.
    let half = follow(vec![("m_flInterpolation", num(0.5))]);
    assert_eq!(half[..2], [half[0], half[0] * 2.0]);
    assert!(half[0] > 0.0 && half[0] < 10.0);
}

fn from_point(name: &str, more: Vec<(&'static str, Node)>) -> ParticleFile {
    let emitter = class(name, [vec![("m_nSnapshotControlPoint", int(2))], more].concat());
    effect(vec![("m_Emitters", arr(vec![emitter]))])
}

fn counts(e: &ParticleFile, snapshot: Option<Arc<Snapshot>>, frames: usize) -> Vec<usize> {
    let mut sim = sim(e, 1);
    sim.set_snapshot(2, snapshot);
    (0..frames).map(|_| (sim.step(FRAME), sim.count()).1).collect()
}

// 1043A0, 1052E0, 107890, 10A900
#[test]
fn emitters_go_by_the_entries() {
    let burst = |more| from_point("C_OP_InstantaneousEmitter", more);
    assert_eq!(counts(&burst(vec![]), Some(five(vec![])), 2), [5, 5]);
    assert_eq!(counts(&burst(vec![]), None, 2), [0, 0]);
    assert_eq!(counts(&burst(vec![("m_strSnapshotSubset", s("head"))]), Some(five(vec![])), 2), [0, 0]);
    // Each entry at its own time.
    let times = || five(vec![("creation_time", "float", [0.0, 0.0, 1.5, 2.5, 90.0].map(|f| f * FRAME).to_vec())]);
    let mut sim = sim(&burst(vec![]), 1);
    sim.set_snapshot(2, Some(times()));
    let seen: Vec<_> = (0..4).map(|_| (sim.step(FRAME), sim.count()).1).collect();
    assert_eq!(seen, [2, 3, 4, 4]);
    assert_eq!(values(&sim, Attribute::CREATION_TIME), [0.0, 0.0, 1.5 * FRAME, 2.5 * FRAME]);

    let stream = from_point("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(12.0))]);
    assert_eq!(counts(&stream, Some(five(vec![])), 3), [1, 2, 3]);
    assert_eq!(counts(&stream, None, 3), [0; 3]);
    let kept = from_point("C_OP_MaintainEmitter", vec![("m_nParticlesToMaintain", num(3.0)), ("m_bEmitInstantaneously", yes())]);
    assert_eq!(counts(&kept, Some(five(vec![])), 2), [5, 5]);
    assert_eq!(counts(&kept, None, 2), [3, 3]);
}

// 38B80, 36370
#[test]
fn an_effect_comes_with_its_snapshot() {
    let emitter = || class("C_OP_InstantaneousEmitter", vec![("m_nSnapshotControlPoint", int(2))]);
    let system = |name: &str, more: Vec<(&str, Node)>| {
        effect([vec![("m_hSnapshot", res(name)), ("m_nSnapshotControlPoint", int(2)), ("m_Emitters", arr(vec![emitter()]))], more].concat())
    };
    let child = obj(vec![("m_ChildRef", res("child"))]);
    let files = vec![("root", system("five", vec![("m_Children", arr(vec![child]))])), ("child", system("two", vec![]))];
    let two = snapshot(2, vec![("radius", "float", vec![1.0, 2.0])]);
    let effect = load_effect(&files, EffectLimits::default()).unwrap();
    assert!(!effect.is_exact());
    let mut asked = Vec::new();
    let whole = effect.clone().with_snapshots(|name| {
        asked.push(name.to_owned());
        Some(if name == "five" { five(vec![]) } else { Arc::clone(&two) })
    });
    assert_eq!(asked, ["five", "two"]);
    assert!(whole.is_exact());
    let play = |e: &s2_particle_sim::Effect| {
        let mut sim = e.play(Arc::new(Tables::substitute()), Options::seeded(1)).unwrap();
        sim.step(FRAME);
        sim.systems().into_iter().map(Sim::count).collect::<Vec<_>>()
    };
    // The parent's takes the place of the child's own at the same point.
    assert_eq!(play(&whole), [5, 5]);
    let lost = effect.with_snapshots(|name| (name == "two").then(|| Arc::clone(&two)));
    assert_eq!((lost.missing(), play(&lost)), (&["five".to_owned()][..], vec![0, 2]));
}

/// As the engine does with a snapshot whose contents are replaced before the sixth step; all start at 0.0625.
#[test]
fn new_contents_start_the_emitter_anew() {
    let times = |count: u64, times: Option<&[f32]>| match times {
        Some(t) => snapshot(count, vec![("creation_time", "float", t.to_vec())]),
        None => snapshot(count, vec![("radius", "float", vec![0.0; count as usize])]),
    };
    let play = |start: f64, first: Arc<Snapshot>, then: Arc<Snapshot>, changed: bool| {
        let e = from_point("C_OP_InstantaneousEmitter", vec![("m_bResetSnapshotIndexOnChanges", yes()), ("m_flStartTime", num(start))]);
        let mut sim = sim(&e, 1);
        assert!(!sim.change_snapshot(2, Arc::clone(&first)));
        sim.set_snapshot(2, Some(first));
        for k in 0..10 {
            if k == 5 && changed {
                assert!(sim.change_snapshot(2, Arc::clone(&then)));
            } else if k == 5 {
                sim.set_snapshot(2, Some(Arc::clone(&then)));
            }
            sim.step(0.0625);
        }
        values(&sim, Attribute::CREATION_TIME)
    };
    let of = |first: usize, then: &[f32]| [vec![0.0625; first], then.to_vec()].concat();
    let plain = || (times(5, None), times(3, None));
    assert_eq!(play(0.0, plain().0, plain().1, true), of(5, &[0.375; 3]));
    let timed = (times(5, Some(&[0.0, 0.0, 0.1, 0.2, 0.3])), times(3, Some(&[0.0, 0.1, 0.2])));
    assert_eq!(play(0.0, timed.0, timed.1, true), of(2, &[0.375, 0.375 + 0.1, 0.375 + 0.2]));
    // The start time is left out.
    assert_eq!(play(0.1, times(4, None), times(6, None), true), of(4, &[0.375; 6]));
    // Another one from a file is no change.
    assert_eq!(play(0.0, plain().0, plain().1, false), of(5, &[]));
}

#[test]
fn a_snapshot_from_a_file_after_a_change_is_a_change() {
    let radii = |n: u64| snapshot(n, vec![("radius", "float", vec![0.0; n as usize])]);
    let mut sim = sim(&from_point("C_OP_InstantaneousEmitter", vec![("m_bResetSnapshotIndexOnChanges", yes())]), 1);
    sim.set_snapshot(2, Some(radii(5)));
    sim.step(0.0625);
    let mut counts = vec![sim.count()];
    for (change, n) in [(true, 3), (false, 4), (false, 2)] {
        if change {
            assert!(sim.change_snapshot(2, radii(n)));
        } else {
            assert!(sim.set_snapshot(2, Some(radii(n))));
        }
        sim.step(0.0625);
        counts.push(sim.count());
    }
    assert_eq!(counts, [5, 8, 12, 12]);
}
