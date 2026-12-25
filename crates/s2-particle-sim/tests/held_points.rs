//! Control points on the models a system draws (`2E95D0`): the systems below see them in the same frame.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::model::{Bone, HeldModel, HeldPoint, Hitbox, HitboxSet, HitboxShape};
use s2_particle_sim::{Attribute, ControlPoint, ModelShape, Pose, Reason, Sim, Transform};

fn at(position: [f32; 3]) -> Transform {
    Transform { position, ..Transform::IDENTITY }
}

/// A box of no size where the model is, and one 50 above it in another set.
fn shape() -> Arc<ModelShape> {
    let boxed = |z: f32| vec![Hitbox { bone: "root".into(), shape: HitboxShape::Box { mins: [0.0, 0.0, z], maxs: [0.0, 0.0, z] } }];
    let set = |name: &str, z| HitboxSet { name: name.into(), boxes: boxed(z) };
    let bones = vec![Bone { name: "root".into(), bind: Transform::IDENTITY }];
    Arc::new(ModelShape { bones, hitbox_sets: vec![set("default", 0.0), set("top", 50.0)] })
}

fn children(names: &[&str]) -> Node {
    arr(names.iter().map(|name| obj(vec![("m_ChildRef", res(name))])).collect())
}

/// Two particles with models, at (10, 0, 0) and falling up, and a child that makes a particle at point 6 or on the model there.
fn play_held(fields: Vec<(&str, Node)>, birth: Node) -> Sim {
    play_drawn(fields, vec![], [true; 2], birth)
}

/// The same with more fields of the renderer, and whether the system and its child take the box round a model that has no
/// hitboxes.
fn play_drawn(fields: Vec<(&str, Node)>, drawn: Vec<(&str, Node)>, bounds: [bool; 2], birth: Node) -> Sim {
    play_over(fields, drawn, bounds, &["a"], vec![("a", once(birth), &[])])
}

type Members = Vec<(&'static str, Node)>;

/// A system that makes one particle at its start.
fn once(birth: Node) -> Members {
    makes(vec![burst(1.0)], birth)
}

fn makes(emitters: Vec<Node>, birth: Node) -> Members {
    vec![("m_Emitters", arr(emitters)), ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(9.0)), birth]))]
}

/// The same with the systems below by name, each with what it is made of and its children.
fn play_over(
    mut fields: Vec<(&str, Node)>,
    drawn: Vec<(&str, Node)>,
    bounds: [bool; 2],
    names: &[&str],
    systems: Vec<(&'static str, Members, &[&str])>,
) -> Sim {
    fields.extend([("m_nFirstControlPoint", int(5)), ("m_nNumControlPoints", int(3))]);
    let place = class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", nums(&[10.0, 0.0, 0.0]))]);
    let keep = class("C_INIT_InitVec", vec![("m_nOutputField", int(2)), ("m_InputValue", nums(&[10.0, 0.0, 0.0]))]);
    let models = arr(vec![obj(vec![("m_model", res("models/a.vmdl")), ("m_flRelativeProbabilityOfSpawn", num(1.0))])]);
    let renderer = class("C_OP_RenderModels", [vec![("m_ModelList", models), ("m_bIgnoreNormal", yes())], drawn].concat());
    let [own, below] =
        bounds.map(|b| ("m_bShouldHitboxesFallbackToRenderBounds", if b { yes() } else { Node::new(s2_kv3::WireType::False, s2_kv3::Val::None) }));
    let root = effect(vec![
        own,
        ("m_Emitters", arr(vec![burst(2.0)])),
        ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(9.0)), place, keep])),
        (
            "m_Operators",
            arr(vec![class("C_OP_SetControlPointsToModelParticles", fields), class("C_OP_BasicMovement", vec![("m_Gravity", nums(&[0.0, 0.0, 256.0]))])]),
        ),
        ("m_Renderers", arr(vec![renderer])),
        ("m_Children", children(names)),
    ]);
    let child =
        |(name, members, names): (&'static str, Members, &[&str])| (name, effect([members, vec![below.clone(), ("m_Children", children(names))]].concat()));
    play(&std::iter::once(("root", root)).chain(systems.into_iter().map(child)).collect())
}

/// As the point is at that moment, whatever it was before.
fn at_point() -> Node {
    let point = obj(vec![("m_nType", s("PVEC_TYPE_CP_VALUE")), ("m_nControlPoint", int(6)), ("m_vCPValueScale", nums(&[1.0; 3]))]);
    class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", point)])
}

fn on_model(set: &str) -> Node {
    let model = obj(vec![("m_nType", s("PM_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(6))]);
    class("C_INIT_CreateOnModel", vec![("m_modelInput", model), ("m_HitboxSetName", s(set))])
}

fn born(sim: &Sim) -> [f32; 3] {
    sim.systems()[1].particles().vector(Attribute::POSITION, 0)
}

/// Where the record says; the attachment is 3 beside it.
fn answer(held: &HeldPoint<'_>) -> Option<HeldModel> {
    let place = held.record.transform.map(|r| r[3]);
    let pose = Pose::rest(&shape(), at(place));
    Some(HeldModel::new(shape(), Arc::new(pose)).with_attachment(ControlPoint::at([place[0] + 3.0, place[1], place[2]])))
}

#[test]
fn children_see_an_attachment_in_the_same_frame() {
    let fields = || vec![("m_bAttachment", yes()), ("m_AttachmentName", s("tip"))];
    let mut sim = play_held(fields(), at_point());
    let mut asked = Vec::new();
    // The child makes its particle in the second frame.
    sim.step_with(FRAME, &mut answer);
    sim.step_with(FRAME, &mut |held| {
        asked.push((held.system, held.renderer, held.point, held.record.model, held.attachment.map(str::to_owned)));
        assert_eq!(held.settings.models, [Some("models/a.vmdl".to_owned())]);
        answer(held)
    });
    let tip = Some("tip".to_owned());
    // The third point has no particle.
    assert_eq!(asked, [(0, 0, 5, 0, tip.clone()), (0, 0, 6, 0, tip)]);
    let height = sim.particles().vector(Attribute::POSITION, 1)[2];
    assert!(height > 0.0);
    assert_eq!((born(&sim), sim.remarks()), ([13.0, 0.0, height], vec![]));
    let mut alone = play_held(fields(), at_point());
    (0..2).for_each(|_| _ = alone.step(FRAME));
    assert_eq!((born(&alone), alone.remarks()), ([0.0; 3], vec![Reason::DrawnModel]));
    alone.restart();
    alone.step_with(FRAME, &mut answer);
    assert_eq!(alone.remarks(), []);
}

#[test]
fn children_get_the_hitboxes_the_operator_named() {
    let birth = |fields, wanted| {
        let mut sim = play_held(fields, on_model(wanted));
        (0..2).for_each(|_| _ = sim.step_with(FRAME, &mut answer));
        let height = sim.particles().vector(Attribute::POSITION, 1)[2];
        let [x, y, z] = born(&sim);
        assert_eq!([x, y], [10.0, 0.0]);
        (z - height).round()
    };
    assert_eq!(birth(vec![], "top"), 0.0);
    assert_eq!(birth(vec![("m_HitboxSetName", s("top"))], "default"), 50.0);
}

#[test]
fn a_point_stays_on_its_model_while_the_operator_is_off() {
    let mut sim = play_held(vec![("m_flOpEndFadeOutTime", num(0.02)), ("m_flOpStartFadeOutTime", num(0.02))], at_point());
    let mut count = 0;
    for _ in 0..5 {
        sim.step_with(FRAME, &mut |held| {
            count += 1;
            answer(held)
        });
    }
    assert_eq!(count, 10);
}

// 4EB80: the child takes what the system above finds, by that system's settings.
#[test]
fn the_system_above_says_what_a_point_without_a_model_has() {
    let drawn = |bounds| {
        let mut sim = play_drawn(vec![], vec![], bounds, on_model("default"));
        (0..2).for_each(|_| _ = sim.step(FRAME));
        sim.systems()[1].random().queries()
    };
    let [none, one] = [[false; 2], [true; 2]].map(drawn);
    assert!(none != one);
    assert_eq!([[false, true], [true, false]].map(drawn), [none, one]);
}

// 4F400: such a point has no model but the drawn one for the systems below, and 4EB80: the hitboxes are those the system above has.
#[test]
fn a_model_put_there_before_is_the_drawing_systems_alone() {
    let play = |birth| {
        let mut sim = play_held(vec![], birth);
        let skinning = [f32::from_bits(0xFFFF_0000), f32::from_bits(u32::MAX), 1.0, 0.0, 0.0, 0.0].to_vec();
        sim.set_snapshot(1, Some(snapshot(1, vec![("position", "float3", vec![1.0, 2.0, 3.0]), ("skinning", "skinning", skinning)])));
        assert!(sim.set_model(6, Some(shape())));
        (0..2).for_each(|_| _ = sim.step(FRAME));
        assert_eq!(sim.remarks(), [Reason::DrawnModel]);
        born(&sim)
    };
    let skinned = class("C_INIT_InitSkinnedPositionFromCPSnapshot", vec![("m_nSnapshotControlPointNumber", int(1)), ("m_nControlPointNumber", int(6))]);
    assert_eq!(play(skinned), [1.0, 2.0, 3.0]);
    assert_eq!(play(on_model("default"))[0], 10.0);
}

// 4EB80: they all ask the system that draws, and it answers once at a time.
#[test]
fn the_first_system_to_ask_decides_for_all_below() {
    let heights = |sets: [&str; 3]| {
        let [a, under, b] = sets.map(|set| once(on_model(set)));
        let mut sim = play_over(vec![], vec![], [true; 2], &["a", "b"], vec![("a", a, &["under"]), ("under", under, &[]), ("b", b, &[])]);
        sim.set_model(6, Some(shape()));
        // Nobody answers, so the point has the model it had before.
        (0..2).for_each(|_| _ = sim.step(FRAME));
        let place = sim.points().get(6).position[2];
        sim.systems()[1..].iter().map(|s| (s.particles().vector(Attribute::POSITION, 0)[2] - place).round()).collect::<Vec<_>>()
    };
    assert_eq!(heights(["default", "top", "top"]), [0.0; 3]);
    assert_eq!(heights(["top", "default", "default"]), [50.0; 3]);
}

// 4EB80 goes up to the system that draws and leaves those between alone, with what they saw when they asked last.
#[test]
fn a_system_between_keeps_its_own_time_before() {
    let previous = |under: &[&str]| {
        let model = obj(vec![("m_nType", s("PM_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(6))]);
        let moving = class("C_INIT_CreateOnModel", vec![("m_modelInput", model), ("m_flBoneVelocity", num(1.0))]);
        let late = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(0.1))]);
        let always = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(120.0))]);
        let systems = vec![("a", makes(vec![burst(1.0), late], moving), under), ("under", makes(vec![always], on_model("default")), &[])];
        let mut sim = play_over(vec![], vec![], [true; 2], &["a"], systems);
        (0..12).for_each(|_| _ = sim.step_with(FRAME, &mut answer));
        let systems = sim.systems();
        assert!(systems.len() == 1 + 1 + under.len() && systems[1..].iter().all(|s| s.count() > 1));
        let [now, before] = [Attribute::POSITION, Attribute::PREVIOUS_POSITION].map(|a| systems[1].particles().vector(a, 1)[2]);
        assert!(now > before);
        before
    };
    assert_eq!(previous(&["under"]), previous(&[]));
}

#[test]
fn hitboxes_from_above_have_a_number() {
    let model = || ("m_modelInput", obj(vec![("m_nType", s("PM_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(6))]));
    let mut follows = once(on_model("default"));
    follows.push(("m_Operators", arr(vec![class("C_OP_LockToBone", vec![model()])])));
    let mut sim = play_over(vec![], vec![], [true; 2], &["a"], vec![("a", follows, &[])]);
    let told = |sim: &Sim| sim.systems()[1].unnumbered_points();
    assert_eq!(told(&sim), [6]);
    // Nobody answers, and the system above has no model either.
    (0..2).for_each(|_| _ = sim.step(FRAME));
    let child = sim.systems()[1];
    assert_eq!((child.count(), child.remarks(), told(&sim)), (1, vec![], vec![]));
}

#[test]
fn a_renderer_that_is_off_is_not_asked() {
    let fade = vec![("m_flOpEndFadeOutTime", num(0.02)), ("m_flOpStartFadeOutTime", num(0.02))];
    let mut sim = play_drawn(vec![], fade, [true; 2], at_point());
    let counts: Vec<_> = (0..4)
        .map(|_| {
            let mut count = 0;
            sim.step_with(FRAME, &mut |held| {
                count += 1;
                answer(held)
            });
            count
        })
        .collect();
    assert_eq!((counts, sim.remarks()), (vec![2, 0, 0, 0], vec![]));
}

#[test]
fn old_hitboxes_go_when_nobody_answers() {
    let mut sim = play_held(vec![("m_HitboxSetName", s("top"))], on_model("default"));
    sim.step_with(FRAME, &mut answer);
    let height = sim.particles().vector(Attribute::POSITION, 1)[2];
    sim.step(FRAME);
    // The last model is still there, with the boxes the child asks for.
    assert_eq!(born(&sim), [10.0, 0.0, height]);
}
