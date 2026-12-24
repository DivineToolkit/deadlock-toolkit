//! Values no sane file has: no panic, no endless loop, no memory without bound.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::DrawList;
use s2_particle_sim::{Attribute, ControlPoint, MAX_PARTICLES};

const ODD: [f64; 9] = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300, 0.0, -1.0, 1e-45, 3e9];

fn all(max: i64, v: f64) -> Vec<(&'static str, Node)> {
    let sphere = class(
        "C_INIT_CreateWithinSphereTransform",
        vec![
            ("m_fRadiusMax", num(v)),
            ("m_fSpeedMax", num(v)),
            ("m_fSpeedRandExp", num(v)),
            ("m_vecDistanceBias", nums(&[v, v, v])),
            ("m_TransformInput", obj(vec![("m_nControlPoint", int(i64::from(i32::MAX)))])),
        ],
    );
    vec![
        ("m_nMaxParticles", int(max)),
        ("m_Emitters", arr(vec![burst(40.0)])),
        ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(v)), init(Attribute::RADIUS, uniform(v, -v)), sphere])),
        (
            "m_Operators",
            arr(vec![
                class("C_OP_InterpolateRadius", vec![("m_flStartTime", num(v)), ("m_flEndScale", num(v)), ("m_flBias", num(v))]),
                class("C_OP_FadeOutSimple", vec![("m_flFadeOutTime", num(v))]),
                class("C_OP_BasicMovement", vec![("m_fDrag", num(v)), ("m_Gravity", nums(&[v, v, v]))]),
                decay(),
            ]),
        ),
        (
            "m_Renderers",
            arr(vec![class("C_OP_RenderSprites", vec![("m_flRadiusScale", num(v)), ("m_nSequenceOverride", num(v)), ("m_vecColorScale", nums(&[v, v, v]))])]),
        ),
    ]
}

#[test]
fn odd_values_everywhere() {
    for v in ODD {
        let mut sim = sim(&effect(all(64, v)), 3);
        let mut list = DrawList::default();
        for dt in [FRAME, 0.0, 5.0, FRAME, f32::MAX] {
            sim.step(dt);
            sim.draw(&mut list);
        }
        assert!(sim.count() <= 64);
    }
}

#[test]
fn points_that_are_no_numbers() {
    let point =
        |kind: &str| obj(vec![("m_nType", s(kind)), ("m_nControlPoint", int(1)), ("m_nDeltaControlPoint", int(2)), ("m_vCPValueScale", nums(&[1.0; 3]))]);
    let input = |a: Attribute, kind: &str| class("C_INIT_InitVec", vec![("m_nOutputField", int(a.index() as i64)), ("m_InputValue", point(kind))]);
    let mut fields = all(64, 1.0);
    fields.push(("m_PreEmissionOperators", arr(vec![class("C_OP_SetControlPointPositions", vec![("m_nCP1", int(3))])])));
    fields[2].1 =
        arr(vec![input(Attribute::POSITION, "PVEC_TYPE_CP_VALUE"), input(Attribute::TINT, "PVEC_TYPE_CP_DELTA"), init(Attribute::LIFETIME, num(3.0))]);
    let effect = effect(fields);
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
        let mut sim = sim(&effect, 3);
        for i in 0..4 {
            sim.set_point(i, ControlPoint { forward: [v; 3], ..ControlPoint::at([v, 0.0, v]) });
        }
        let mut list = DrawList::default();
        for _ in 0..8 {
            sim.step(FRAME);
            sim.draw(&mut list);
        }
        let at = sim.particles().vector(Attribute::POSITION, 0);
        assert!(at[0] == v || at[0].is_nan());
    }
}

#[test]
fn odd_step_settings_end() {
    for field in ["m_flMaximumTimeStep", "m_flMinimumTimeStep", "m_flMaximumSimTime", "m_flMinimumSimTime", "m_flStopSimulationAfterTime"] {
        for v in ODD {
            let mut sim = sim(&effect(vec![(field, num(v)), ("m_nMinimumFrames", int(i64::from(i32::MAX)))]), 1);
            for dt in [FRAME, f32::MAX, f32::MIN_POSITIVE] {
                assert!(sim.step(dt) <= 12, "{field} {v}");
            }
        }
    }
}

#[test]
fn huge_counts_stay_within_the_engine_s_limit() {
    let counts = |max: i64, n: f64| {
        let mut sim = sim(&effect(vec![("m_nMaxParticles", int(max)), ("m_nInitialParticles", int(5)), ("m_Emitters", arr(vec![burst(n)]))]), 1);
        sim.step(FRAME);
        sim.count()
    };
    assert_eq!(counts(i64::from(i32::MAX), 1e8), MAX_PARTICLES);
    // Past the range of an int the engine's conversion gives a negative count.
    assert_eq!(counts(100, 1e30), 5);
    assert_eq!(counts(100, -4.0), 5);
    assert_eq!([counts(0, 3.0), counts(-9, 3.0)], [1, 1]);
}

#[test]
fn a_hollow_grid_with_a_huge_side_ends() {
    for side in [1e7, 16_777_217.0, 1e30, 1e300, f64::INFINITY] {
        for axis in ["m_nXCount", "m_nYCount", "m_nZCount"] {
            let count = |k: &'static str| (k, num(if k == axis { side } else { 1.0 }));
            let grid = class("C_INIT_CreateOnGrid", vec![count("m_nXCount"), count("m_nYCount"), count("m_nZCount"), ("m_bHollow", yes())]);
            let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(30.0)])), ("m_Initializers", arr(vec![grid]))]), 1);
            sim.step(FRAME);
            assert_eq!(sim.count(), 30);
        }
    }
}

#[test]
fn constraints_that_never_settle_end() {
    let rope = || class("C_OP_RopeSpringConstraint", vec![]);
    let movement = class("C_OP_BasicMovement", vec![("m_nMaxConstraintPasses", int(i64::from(i32::MAX)))]);
    let mut sim =
        sim(&effect(vec![("m_Emitters", arr(vec![burst(3.0)])), ("m_Operators", arr(vec![movement])), ("m_Constraints", arr(vec![rope(), rope()]))]), 1);
    assert!(!sim.is_exact());
    for _ in 0..4 {
        sim.step(FRAME);
    }
    assert_eq!(sim.count(), 3);
}

#[test]
fn a_lifetime_that_is_no_number_never_ends() {
    let p = |v: f64| {
        let mut sim = sim(&effect(vec![("m_flConstantLifespan", num(v)), ("m_Emitters", arr(vec![burst(1.0)])), ("m_Operators", arr(vec![decay()]))]), 1);
        sim.step(FRAME);
        sim.count()
    };
    assert_eq!([p(-5.0), p(1e300)], [0, 1]);
    // Read from a file it counts as 0.
    assert_eq!(p(f64::NAN), 0);
}
