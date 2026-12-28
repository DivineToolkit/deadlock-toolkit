//! `C_OP_LightningSnapshotGenerator` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Program, Reason, Sim};

/// Particles that take the points of a bolt from (0, 0, 0) to (8, 0, 0), or as many of them as there are.
fn bolt(more: Vec<(&str, Node)>) -> Sim {
    let sim = any_bolt(more);
    assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
    sim
}

fn any_bolt(more: Vec<(&str, Node)>) -> Sim {
    let ends = obj(vec![("m_nStartControlPointNumber", int(3)), ("m_nEndControlPointNumber", int(4))]);
    let mut fields = vec![("m_nCPSnapshot", int(2)), ("m_PathParams", ends)];
    let plain = [("m_flSegments", 2.0), ("m_flOffset", 0.0), ("m_flOffsetDecay", 0.5), ("m_flRecalcRate", 0.0), ("m_flUVScale", 1.0)];
    fields.extend(plain.map(|(name, v)| (name, num(v))));
    fields.extend([("m_flSplitRate", 0.0), ("m_flRadiusStart", 1.0), ("m_flRadiusEnd", 3.0)].map(|(name, v)| (name, num(v))));
    fields.retain(|(name, _)| more.iter().all(|(other, _)| other != name));
    fields.extend(more);
    let take =
        |a: i64| class("C_INIT_InitFromCPSnapshot", vec![("m_nControlPointNumber", int(2)), ("m_nAttributeToWrite", int(a)), ("m_nLocalSpaceCP", int(-1))]);
    let late = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(16.0)), ("m_flStartTime", num(0.05))]);
    let mut sim = sim(
        &effect(vec![
            ("m_nMaxParticles", int(200)),
            ("m_Emitters", arr(vec![late])),
            ("m_Initializers", arr([0, 3, 16, 15].map(take).to_vec())),
            ("m_PreEmissionOperators", arr(vec![class("C_OP_LightningSnapshotGenerator", fields)])),
        ]),
        1,
    );
    sim.set_point(4, ControlPoint { position: [8.0, 0.0, 0.0], ..ControlPoint::default() });
    (0..8).for_each(|_| _ = sim.step(FRAME));
    sim
}

fn along(sim: &Sim) -> Vec<f32> {
    (0..sim.count()).map(|i| sim.particles().vector(Attribute::POSITION, i)[0]).collect()
}

#[test]
fn a_bolt_from_no_point_is_named() {
    let of = |path| reasons(&effect(vec![("m_PreEmissionOperators", arr(vec![class("C_OP_LightningSnapshotGenerator", vec![("m_PathParams", obj(path))])]))]));
    for field in ["m_nStartControlPointNumber", "m_nEndControlPointNumber"] {
        assert_eq!(of(vec![(field, int(-1))]), [Reason::Field { field: format!("m_PathParams.{field} = -1") }]);
    }
    assert_eq!(of(vec![("m_nMidControlPointNumber", int(-1))]), []);
}

/// A bolt with three corners between its ends, on a path with these fields.
fn curved(path: Vec<(&str, Node)>, more: Vec<(&str, Node)>) -> Sim {
    let ends = vec![("m_nStartControlPointNumber", int(3)), ("m_nEndControlPointNumber", int(4))];
    bolt([vec![("m_PathParams", obj([ends, path].concat()))], more].concat())
}

fn vectors(sim: &Sim, a: Attribute, count: usize) -> Vec<[f32; 3]> {
    (0..count).map(|i| sim.particles().vector(a, i)).collect()
}

// 2925E0 of build 27678042
#[test]
fn a_bolt_is_bent_onto_its_path() {
    let sim = curved(vec![("m_vMidPointOffset", nums(&[0.0, 4.0, 0.0]))], vec![]);
    let end = [8.0, 0.0, 0.0];
    assert_eq!(vectors(&sim, Attribute::POSITION, 7), [[0.0; 3], [2.0, 1.5, 0.0], [4.0, 2.0, 0.0], [6.0, 1.5, 0.0], end, end, end]);
    // With its middle a quarter of the way the corners are closer to the start.
    assert_eq!(along(&curved(vec![("m_flMidPoint", num(0.25))], vec![]))[..5], [0.0, 1.25, 3.0, 5.25, 8.0]);
}

#[test]
fn what_is_aside_turns_with_the_path() {
    let of = |path| vectors(&curved(path, vec![("m_flOffset", num(1.0))]), Attribute::POSITION, 5);
    let (flat, bent) = (of(vec![]), of(vec![("m_vMidPointOffset", nums(&[0.0, 0.0, 8.0]))]));
    assert_eq!((bent[0], bent[4]), (flat[0], flat[4]));
    for (flat, bent) in flat.iter().zip(&bent) {
        // The place on the path, and which way it goes there.
        let t = flat[0] / 8.0;
        let (on, way) = ([8.0 * t, 0.0, 16.0 * t * (1.0 - t)], [8.0, 0.0, 16.0 - 32.0 * t]);
        let off: [f32; 3] = std::array::from_fn(|k| bent[k] - on[k]);
        assert!((off[0] * way[0] + off[2] * way[2]).abs() < 1e-4 && (off[1] - flat[1]).abs() < 1e-5, "{off:?}");
        assert!((off[0].hypot(off[2]) - flat[2].abs()).abs() < 1e-5, "{off:?} {flat:?}");
    }
}

#[test]
fn a_bolt_saves_where_its_corners_lie() {
    let sim = any_bolt(vec![("m_bSaveOffset", yes()), ("m_flDedicatedPool", num(9.0))]);
    let mut all = [0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0].map(|t| [t, 3.0, 4.0]).to_vec();
    all.extend([[0.0; 3]; 2]);
    assert_eq!(vectors(&sim, Attribute::HITBOX_RELATIVE, 9), all);
}

// 291C80: the game writes no place past the last corner.
#[test]
fn a_saved_bolt_that_is_filled_up_is_named() {
    let named = |more: Vec<(&str, Node)>| {
        let bolt = class("C_OP_LightningSnapshotGenerator", [vec![("m_bSaveOffset", yes())], more].concat());
        match &reasons(&effect(vec![("m_PreEmissionOperators", arr(vec![bolt]))]))[..] {
            [] => false,
            [Reason::Unproven(_)] => true,
            other => panic!("{other:?}"),
        }
    };
    let whole = || vec![("m_flSegments", num(3.0)), ("m_flSplitRate", num(0.0)), ("m_flRecalcRate", num(0.1))];
    assert!(!named(whole()));
    assert!(!named(vec![("m_flDedicatedPool", num(4.0))]));
    assert!(!named(vec![("m_flSplitRate", num(0.5)), ("m_flRecalcRate", num(-1.0))]));
    assert!(named(vec![("m_flDedicatedPool", num(5.0))]));
    assert!(named(vec![("m_flSplitRate", num(0.5)), ("m_flRecalcRate", num(0.1))]));
    assert!(named([whole(), vec![("m_flDedicatedPool", uniform(1.0, 9.0))]].concat()));
}

/// The control points it asks for and the one it sets.
#[test]
fn the_points_of_a_bolt_are_found() {
    let points = |fields| {
        let mut file = effect(vec![("m_PreEmissionOperators", arr(vec![class("C_OP_LightningSnapshotGenerator", fields)]))]);
        file.upgrade().unwrap();
        assert_eq!(reasons(&file), []);
        let program = Program::build(&file).unwrap();
        let mut points: Vec<usize> = program.report().functions.iter().flat_map(|f| f.points.iter().map(|u| u.point)).collect();
        points.sort_unstable();
        points
    };
    let path = |fields| ("m_PathParams", obj(fields));
    assert_eq!(points(vec![("m_nCPSnapshot", int(2)), path(vec![("m_nStartControlPointNumber", int(3)), ("m_nEndControlPointNumber", int(4))])]), [2, 3, 4]);
    assert_eq!(points(vec![("m_nCPSnapshot", int(2)), path(vec![("m_nMidControlPointNumber", int(7))])]), [0, 0, 2, 7]);
    // Only without a path in the file does it end at 1.
    assert_eq!(points(vec![("m_nCPSnapshot", int(2))]), [0, 1, 2]);
    assert_eq!(points(vec![("m_nCPSnapshot", int(2)), path(vec![("m_nStartControlPointNumber", int(3))])]), [0, 2, 3]);
}

// 291C80
#[test]
fn a_bolt_is_halved_again_and_again() {
    let sim = bolt(vec![]);
    // Seven points, taken in turn: five of the bolt and two that end it.
    assert_eq!(along(&sim)[..12], [0.0, 2.0, 4.0, 6.0, 8.0, 8.0, 8.0, 0.0, 2.0, 4.0, 6.0, 8.0]);
    assert_eq!(sim.floats(Attribute::RADIUS)[..7], [1.0, 1.5, 2.0, 2.5, 3.0, 0.0, 0.0]);
    assert_eq!(sim.floats(Attribute::ALPHA2)[..7], [1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0]);
}

#[test]
fn a_pool_is_filled_up_with_its_end() {
    let sim = bolt(vec![("m_flDedicatedPool", num(10.0))]);
    assert_eq!(along(&sim)[..11], [0.0, 2.0, 4.0, 6.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 0.0]);
}

// 291350
#[test]
fn a_fork_begins_at_its_corner() {
    let sim = bolt(vec![("m_flSegments", num(1.0)), ("m_flSplitRate", num(0.25)), ("m_flRecursionSplitScale", num(10.0))]);
    // All the depth there is is used up, so nothing forks.
    assert_eq!(along(&sim)[..6], [0.0, 4.0, 8.0, 8.0, 8.0, 0.0]);
    let sim = bolt(vec![("m_flSplitRate", num(0.25)), ("m_flRecursionSplitScale", num(10.0))]);
    assert_eq!(along(&sim)[..10], [0.0, 2.0, 4.0, 6.0, 8.0, 8.0, 8.0, 4.0, 4.0, 4.0]);
    assert_eq!(sim.floats(Attribute::ALPHA2)[4..10], [1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn an_offset_moves_all_but_the_ends() {
    let sim = bolt(vec![("m_flOffset", num(1.0))]);
    let x = along(&sim);
    assert_eq!((x[0], x[4], x[5]), (0.0, 8.0, 8.0));
    assert!((1..4).all(|k| x[k] != 2.0 * k as f32 && (x[k] - 2.0 * k as f32).abs() < 3.0), "{x:?}");
}

#[test]
fn the_offset_decays_with_every_pass() {
    let x = along(&bolt(vec![("m_flOffset", num(1.0)), ("m_flOffsetDecay", num(0.0))]));
    assert!(x[2] != 4.0, "{x:?}");
    // What the second pass adds is in the middle.
    assert_eq!((x[1], x[3]), (x[2] / 2.0, (x[2] + 8.0) / 2.0));
}

#[test]
fn a_fork_is_as_long_as_the_first_segment_and_the_way_left() {
    let x = along(&bolt(vec![("m_flSplitRate", num(0.25)), ("m_flRecursionSplitScale", num(10.0))]));
    // At 4, with a first segment of 4 and a quarter of 4 left: 3/8 of 5 on, halved by the pass that made it and the next.
    assert_eq!(x[9..14], [4.0, 4.46875, 4.9375, 5.40625, 5.875]);
}

#[test]
fn a_bolt_is_drawn_anew_at_its_rate() {
    // Three corners a time, with five numbers each; 8 frames.
    let times = |rate: f64| bolt(vec![("m_flRecalcRate", num(rate))]).random().queries() / 15;
    assert_eq!([0.0, 0.04, 9.0, -1.0].map(times), [8, 3, 1, 1]);
}

#[test]
fn depth_scales_a_fork_and_what_lies_on_it() {
    let forked = |more: Vec<(&str, Node)>| {
        let fork = vec![("m_flSplitRate", num(0.25)), ("m_flRecursionSplitScale", num(10.0)), ("m_flBranchTwist", num(1.0))];
        along(&bolt([fork, more].concat()))
    };
    // How far the middle of the fork is off.
    let off = |x: &[f32]| x[11] - (x[9] + x[13]) / 2.0;
    let plain = forked(vec![("m_flOffset", num(1.0))]);
    let halved = forked(vec![("m_flOffset", num(2.0)), ("m_bScaleBranchDistance", yes()), ("m_flBranchDistanceScale", num(2.0))]);
    assert_eq!(plain[..10], halved[..10]);
    assert!(off(&plain) != 0.0 && (off(&plain) - 2.0 * off(&halved)).abs() < 1e-5, "{plain:?} {halved:?}");
    // How far its tip goes aside: twice at the depth of 2, and twice that.
    let tip = |scale: f64| forked(vec![("m_flOffset", num(1.0)), ("m_bScaleBranchOffset", yes()), ("m_flBranchOffsetScale", num(scale))])[13];
    let [once, twice] = [1.0, 2.0].map(tip).map(|x| x - tip(0.0));
    assert!(once != 0.0 && (once - 2.0 * (plain[13] - tip(0.0))).abs() < 1e-5 && (twice - 2.0 * once).abs() < 1e-5, "{once} {twice}");
}
