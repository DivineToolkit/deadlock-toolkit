//! The control points put at the middle of the particles, at the player and at a remapped place.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::model::ModelSequence;
use s2_particle_sim::{Attribute, ControlPoint, ModelShape, Reason, Sim};

fn before_emission(class: Node, mut members: Vec<(&str, Node)>) -> s2_particle::ParticleFile {
    members.push(("m_PreEmissionOperators", arr(vec![class])));
    let e = effect(members);
    assert_eq!(reasons(&e), []);
    e
}

/// Two particles of radius 1 and 3, 10 apart along x.
fn pair() -> Vec<(&'static str, Node)> {
    vec![
        ("m_Emitters", arr(vec![burst(2.0)])),
        (
            "m_Initializers",
            arr(vec![
                class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", by_number([10.0, 0.0, 0.0]))]),
                init(Attribute::RADIUS, number(2.0, 1.0)),
            ]),
        ),
    ]
}

/// `step` times the particle's number, plus `from`.
fn number(step: f64, from: f64) -> Node {
    obj(vec![
        ("m_nType", s("PF_TYPE_PARTICLE_NUMBER")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(32.0)),
        ("m_flOutput0", num(from)),
        ("m_flOutput1", num(from + 32.0 * step)),
    ])
}

fn by_number(step: [f64; 3]) -> Node {
    obj(vec![
        ("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")),
        ("m_FloatComponentX", number(step[0], 0.0)),
        ("m_FloatComponentY", num(step[1])),
        ("m_FloatComponentZ", num(step[2])),
    ])
}

fn after(sim: &mut Sim, frames: usize) -> [f32; 3] {
    (0..frames).for_each(|_| _ = sim.step(FRAME));
    sim.points().get(3).position
}

#[test]
fn the_middle_is_of_the_box_a_frame_ago() {
    let to = |mut fields: Vec<(&str, Node)>| {
        fields.extend([("m_nCP1", int(3)), ("m_vecCP1Pos", nums(&[0.0, 0.0, 5.0]))]);
        class("C_OP_SetControlPointToCenter", fields)
    };
    let mut sim = sim(&before_emission(to(vec![]), pair()), 1);
    let at = |sim: &Sim, i| sim.particles().vector(Attribute::POSITION, i)[0];
    // Nothing had a box before the first frame.
    assert_eq!(after(&mut sim, 1), [0.0, 0.0, 5.0]);
    let [a, b] = [at(&sim, 0), at(&sim, 1)];
    let radius = |i| sim.particles().float(Attribute::RADIUS, i);
    let middle = ((b + radius(1)).max(a + radius(0)) + (a - radius(0)).min(b - radius(1))) * 0.5;
    assert!(middle > (a + b) * 0.5, "{middle}");
    assert_eq!(after(&mut sim, 1), [middle, 0.0, 5.0]);

    let mut mean = common::sim(&before_emission(to(vec![("m_bUseAvgParticlePos", yes())]), pair()), 1);
    assert_eq!(after(&mut mean, 2), [(a + b) * 0.5, 0.0, 5.0]);
}

#[test]
fn a_box_grows_by_trails_and_by_the_file() {
    let center = || class("C_OP_SetControlPointToCenter", vec![("m_nCP1", int(3))]);
    let moving = |mut more: Vec<(&'static str, Node)>| {
        let fast = class(
            "C_INIT_CreateWithinSphereTransform",
            vec![("m_LocalCoordinateSystemSpeedMin", nums(&[60.0, 0.0, 0.0])), ("m_LocalCoordinateSystemSpeedMax", nums(&[60.0, 0.0, 0.0]))],
        );
        more.extend([
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![fast, init(Attribute::TRAIL_LENGTH, num(0.5))])),
            ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![])])),
        ]);
        before_emission(center(), more)
    };
    let place = |file| {
        let mut sim = sim(&file, 1);
        after(&mut sim, 2);
        let x = sim.particles().vector(Attribute::POSITION, 0)[0];
        after(&mut sim, 1)[0] - x
    };
    assert!(place(moving(vec![])).abs() < 1e-4);
    // Half a second at 60 units a second behind it, half of that to its middle.
    let trails = || arr(vec![class("C_OP_RenderTrails", vec![])]);
    let behind = place(moving(vec![("m_Renderers", trails())]));
    assert!((behind + 15.0).abs() < 1e-2, "{behind}");
    let margin = place(moving(vec![("m_BoundingBoxMax", nums(&[30.0, 10.0, 10.0]))]));
    assert!((margin - 10.0).abs() < 1e-3, "{margin}");
    let none = before_emission(center(), vec![("m_bInfiniteBounds", yes()), ("m_Emitters", arr(vec![burst(1.0)]))]);
    let mut none = sim(&none, 1);
    none.set_point(0, ControlPoint::at([5.0; 3]));
    assert_eq!(after(&mut none, 3), [0.0; 3]);
}

// 49F60
#[test]
fn a_drawn_model_counts() {
    let list = arr(vec![obj(vec![("m_model", res("models/a.vmdl")), ("m_flRelativeProbabilityOfSpawn", num(1.0))])]);
    let draws = |more: Vec<(&'static str, Node)>| {
        let mut fields = vec![("m_ModelList", list.clone()), ("m_bIgnoreNormal", yes())];
        fields.extend(more);
        let members = vec![
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![init(Attribute::RADIUS, num(2.0))])),
            ("m_Renderers", arr(vec![class("C_OP_RenderModels", fields)])),
        ];
        sim(&before_emission(class("C_OP_SetControlPointToCenter", vec![("m_nCP1", int(3))]), members), 1)
    };
    let mut plain = draws(vec![]);
    assert_eq!((after(&mut plain, 4), plain.remarks()), ([0.0; 3], vec![Reason::ModelBox]));
    let mut known = draws(vec![]);
    known.set_model_box("models/a.vmdl", [[-6.6, 0.0, 0.0], [0.0, 7.0, 10.1]]);
    assert_eq!(known.remarks(), []);
    assert_eq!(after(&mut known, 1), [0.0; 3]);
    // Twice the size, in whole units, against the particle's own 2 units and the margin of 10 each way.
    assert_eq!(after(&mut known, 1), [-1.0, 1.0, 4.5]);
    let mut given = draws(vec![("m_modelInput", obj(vec![("m_nType", s("PM_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(2))]))]);
    given.set_model_box("models/a.vmdl", [[0.0; 3], [1.0; 3]]);
    assert_eq!(given.remarks(), []);
    given.set_model(2, Some(Arc::new(ModelShape::default())));
    assert_eq!(given.remarks(), [Reason::ModelBox]);
    let mut middle = draws(vec![("m_bCenterOffset", yes())]);
    middle.set_model_box("models/a.vmdl", [[0.0, 0.0, 0.0], [20.0, 40.0, 100.0]]);
    assert_eq!(after(&mut middle, 3), [0.0; 3]);
}

// 180352 of the scene system: only animated, by the number the first model has for the name, else by the attribute.
#[test]
fn an_animated_model_is_as_large_as_its_sequence() {
    let height_of = |more: Vec<(&'static str, Node)>, number: f64, translucent: bool| {
        let list = arr(vec![obj(vec![("m_model", res("models/a.vmdl")), ("m_flRelativeProbabilityOfSpawn", num(1.0))])]);
        let mut fields = vec![("m_ModelList", list), ("m_bIgnoreNormal", yes()), ("m_nAnimationField", int(Attribute::EXTRA_DATA1.index() as i64))];
        fields.extend(more);
        let members = vec![
            ("m_BoundingBoxMin", nums(&[0.0; 3])),
            ("m_BoundingBoxMax", nums(&[0.0; 3])),
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![init(Attribute::RADIUS, num(1.0)), init(Attribute::EXTRA_DATA1, num(number))])),
            ("m_Renderers", arr(vec![class("C_OP_RenderModels", fields)])),
        ];
        let mut sim = sim(&before_emission(class("C_OP_SetControlPointToCenter", vec![("m_nCP1", int(3))]), members), 1);
        let up = |z: f32| [[0.0; 3], [0.0, 0.0, z]];
        sim.set_model_box("models/a.vmdl", up(9.0));
        let sequences = [("idle", 21.0), ("Open", 41.0), ("shut", 61.0)].map(|(name, z)| ModelSequence::new(name, up(z)));
        let [idle, open, shut] = sequences;
        sim.set_model_sequences("models/a.vmdl", vec![idle, open, shut.with_activity("ACT_SHUT")]);
        sim.set_model_translucent("models/a.vmdl", translucent);
        // From the particle's own radius below 0.
        after(&mut sim, 3)[2] * 2.0 + 1.0
    };
    let height = |more, number| height_of(more, number, false);
    let animated = |name: &'static str, value: &str| vec![("m_bAnimated", yes()), (name, s(value))];
    assert_eq!(height(vec![], 1.0), 9.0);
    assert_eq!([0.0, 2.0, 7.0].map(|n| height(vec![("m_bAnimated", yes())], n)), [21.0, 61.0, 21.0]);
    assert_eq!(height(animated("m_SequenceName", "open"), 2.0), 41.0);
    assert_eq!(height(animated("m_ActivityName", "ACT_SHUT"), 1.0), 61.0);
    assert_eq!(height(animated("m_SequenceName", "none"), 2.0), 61.0);
    // What has a turn among the renderers plays too, but not what only fades.
    assert_eq!(height_of(vec![], 1.0, true), 41.0);
    assert_eq!(height(vec![("m_flAlphaScale", num(0.5))], 1.0), 9.0);
}

// 49F60: a renderer that is off keeps its boxes, but only for the particles they were made for.
#[test]
fn a_new_particle_does_not_take_over_a_box() {
    let on = obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(1)), ("m_nVectorComponent", int(0))]);
    let list = arr(vec![obj(vec![("m_model", res("models/a.vmdl")), ("m_flRelativeProbabilityOfSpawn", num(1.0))])]);
    let model = class("C_OP_RenderModels", vec![("m_ModelList", list), ("m_bIgnoreNormal", yes()), ("m_flOpStrength", on)]);
    let later = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(8.0 * f64::from(FRAME)))]);
    let file = before_emission(
        class("C_OP_SetControlPointToCenter", vec![("m_nCP1", int(3))]),
        vec![
            ("m_Emitters", arr(vec![burst(1.0), later])),
            ("m_Initializers", arr(vec![init(Attribute::RADIUS, num(2.0)), init(Attribute::LIFETIME, num(4.5 * f64::from(FRAME)))])),
            ("m_Operators", arr(vec![decay()])),
            ("m_Renderers", arr(vec![model])),
        ],
    );
    let switched_off = || {
        let mut sim = sim(&file, 1);
        sim.set_model_box("models/a.vmdl", [[-6.6, 0.0, 0.0], [0.0, 7.0, 10.1]]);
        sim.set_point(1, ControlPoint::at([1.0, 0.0, 0.0]));
        sim.step(FRAME);
        sim.set_point(1, ControlPoint::default());
        assert_eq!(after(&mut sim, 2), [-1.0, 1.0, 4.5]);
        sim
    };
    let mut reused = switched_off();
    after(&mut reused, 4);
    assert_eq!(reused.count(), 0);
    assert_eq!((after(&mut reused, 4), reused.count()), ([0.0; 3], 1));
    let mut again = switched_off();
    again.restart();
    assert_eq!((after(&mut again, 3), again.count()), ([0.0; 3], 1));
}

#[test]
fn a_pin_breaks_by_the_way_to_the_middle() {
    let held = |limit: f64| {
        let pin = class(
            "C_OP_PinParticleToCP",
            vec![("m_nControlPointNumber", int(1)), ("m_nPinBreakType", s("PARTICLE_PIN_DISTANCE_CENTER")), ("m_flBreakDistance", num(limit))],
        );
        let mut members = pair();
        members[1].1 = arr(vec![class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", nums(&[10.0, 0.0, 0.0]))])]);
        members.push(("m_Operators", arr(vec![pin])));
        let e = effect(members);
        assert_eq!(reasons(&e), []);
        let mut sim = sim(&e, 1);
        sim.set_point(1, ControlPoint::at([10.0, 0.0, 0.0]));
        sim.step(FRAME);
        // Now one is 40 from the other, so 20 from their middle; at first it was 10 from nothing.
        sim.set_point(1, ControlPoint::at([50.0, 0.0, 0.0]));
        (0..2).for_each(|_| _ = sim.step(FRAME));
        sim.set_point(1, ControlPoint::at([60.0, 0.0, 0.0]));
        sim.step(FRAME);
        sim.particles().vector(Attribute::POSITION, 0)[0]
    };
    assert_eq!([held(1.5), held(9.0)], [50.0, 60.0]);
}

#[test]
fn without_a_player_the_point_is_at_the_offset() {
    let fields =
        vec![("m_nCP1", int(3)), ("m_vecCP1Pos", nums(&[1.0, 2.0, 3.0])), ("m_nPosition", int(3)), ("m_nRadiusCP", int(4)), ("m_nRadiusCPField", int(1))];
    let mut sim = sim(&before_emission(class("C_OP_SetControlPointToPlayer", fields), vec![]), 1);
    sim.set_point(4, ControlPoint::at([7.0, 8.0, 9.0]));
    assert_eq!(after(&mut sim, 1), [1.0, 2.0, 3.0]);
    assert_eq!(sim.points().get(3).forward, [1.0, 0.0, 0.0]);
    assert_eq!(sim.points().get(4).position, [7.0, 0.0, 9.0]);
}

#[test]
fn a_part_of_a_point_is_remapped() {
    let play = |more: Vec<(&str, Node)>| {
        let mut fields = vec![
            ("m_nInputControlPoint", int(1)),
            ("m_nOutputControlPoint", int(3)),
            ("m_nInputField", int(2)),
            ("m_nOutputField", int(0)),
            ("m_flInputMin", num(0.0)),
            ("m_flInputMax", num(10.0)),
            ("m_flOutputMin", num(100.0)),
            ("m_flOutputMax", num(200.0)),
        ];
        fields.extend(more);
        let mut sim = sim(&before_emission(class("C_OP_RemapCPtoCP", fields), vec![]), 1);
        sim.set_point(1, ControlPoint::at([0.0, 0.0, 2.5]));
        sim.set_point(3, ControlPoint::at([1.0, 2.0, 25.0]));
        sim
    };
    assert_eq!(after(&mut play(vec![]), 1), [125.0, 2.0, 25.0]);
    // Half way from the height, the part the input is read from.
    assert_eq!(after(&mut play(vec![("m_flInterpRate", num(0.5))]), 1), [75.0, 2.0, 25.0]);
    let mut speed = play(vec![("m_bDerivative", yes())]);
    after(&mut speed, 2);
    speed.set_point(1, ControlPoint::at([0.0, 0.0, 2.5 + 4.0 * FRAME]));
    assert!((after(&mut speed, 1)[0] - 140.0).abs() < 1e-2);
}
