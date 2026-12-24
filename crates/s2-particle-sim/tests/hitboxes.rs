//! The classes that ask a model for its hitboxes, beyond those of `on_model.rs`.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::model::{Bone, Hitbox, HitboxSet, HitboxShape};
use s2_particle_sim::world::{Hit, Ray, World};
use s2_particle_sim::{Attribute, ModelShape, Pose, Reason, Sim, State, Transform};

fn at(position: [f32; 3]) -> Transform {
    Transform { position, ..Transform::IDENTITY }
}

/// A head of 8 at (0, 0, 60) and a hand of 4 at (10, 0, 0).
fn model() -> Arc<ModelShape> {
    let bone = |name: &str, position| Bone { name: name.into(), bind: at(position) };
    let hitbox = |bone: &str, half: f32| Hitbox { bone: bone.into(), shape: HitboxShape::Box { mins: [-half; 3], maxs: [half; 3] } };
    Arc::new(ModelShape {
        bones: vec![bone("head", [0.0, 0.0, 60.0]), bone("hand", [10.0, 0.0, 0.0])],
        hitbox_sets: vec![HitboxSet { name: "default".into(), boxes: vec![hitbox("head", 4.0), hitbox("hand", 2.0)] }],
    })
}

fn stand(sim: &mut Sim, position: [f32; 3]) {
    assert!(sim.set_pose(0, Arc::new(Pose::rest(&model(), at(position)))));
}

fn play(emitter: Node, inits: Vec<Node>, operators: Vec<Node>) -> Sim {
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Initializers", arr(inits)), ("m_Operators", arr(operators))]), 1);
    assert!(sim.set_model(0, Some(model())));
    sim
}

fn start(position: [f64; 3]) -> Node {
    class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", nums(&position))])
}

fn alive() -> Node {
    init(Attribute::LIFETIME, num(9.0))
}

fn position(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::POSITION, i)
}

const MIDDLE: (&str, [f64; 3]) = ("m_vecHitBoxScale", [0.0; 3]);

/// The middle of a hitbox.
fn belongs_to(hitbox: i64) -> Node {
    class("C_INIT_SetHitboxToModel", vec![("m_nDesiredHitbox", int(hitbox)), (MIDDLE.0, nums(&MIDDLE.1))])
}

fn hitboxes(inits: Vec<Node>) -> Vec<i32> {
    let mut sim = play(burst(2.0), [vec![alive(), start([1.0, 2.0, 3.0])], inits].concat(), vec![]);
    sim.step(FRAME);
    assert_eq!(position(&sim, 1), [1.0, 2.0, 3.0]);
    assert_eq!(sim.particles().vector(Attribute::HITBOX_RELATIVE, 1), [0.5; 3]);
    (0..sim.count()).map(|i| sim.particles().int(Attribute::HITBOX, i)).collect()
}

#[test]
fn particles_get_a_hitbox_and_stay_where_they_are() {
    assert_eq!(hitboxes(vec![belongs_to(1)]), [1, 1]);
    // The last one, when there are fewer.
    assert_eq!(hitboxes(vec![belongs_to(9)]), [1, 1]);
}

#[test]
fn only_so_many_tries_as_the_games_files_ask_for() {
    let refused = |name: &str, tries: i64| {
        let found = reasons(&effect(vec![("m_Initializers", arr(vec![class(name, vec![("m_nForceInModel", int(tries))])]))]));
        found.contains(&Reason::Field { field: format!("m_nForceInModel = {tries}") })
    };
    for name in ["C_INIT_CreateOnModel", "C_INIT_SetHitboxToModel"] {
        assert_eq!([-1, 0, 10, 11].map(|n| refused(name, n)), [true, false, false, true], "{name}");
    }
}

#[test]
fn the_first_to_give_a_hitbox_counts() {
    assert_eq!(hitboxes(vec![belongs_to(1), belongs_to(0)]), [1, 1]);
    assert_eq!(hitboxes(vec![belongs_to(0), belongs_to(1)]), [0, 0]);
    // One that keeps the hitbox does not look at the wanted one.
    let keeps = class("C_INIT_SetHitboxToModel", vec![("m_nDesiredHitbox", int(1)), ("m_bMaintainHitbox", yes()), (MIDDLE.0, nums(&MIDDLE.1))]);
    assert_eq!(hitboxes(vec![keeps]), [0, 0]);
}

fn pull(mut fields: Vec<(&'static str, Node)>) -> Node {
    fields.push(("m_nLerpType", s("HITBOX_LERP_CONSTANT")));
    class("C_OP_MoveToHitbox", fields)
}

#[test]
fn particles_go_part_of_the_way_to_their_hitbox_in_each_step() {
    let mut sim = play(burst(1.0), vec![alive(), start([0.0; 3]), belongs_to(1)], vec![pull(vec![("m_flInterpolation", num(0.5))])]);
    // The hitboxes of before are not known at first.
    for x in [0.0, 5.0, 7.5] {
        sim.step(FRAME);
        assert_eq!(position(&sim, 0), [x, 0.0, 0.0]);
    }
}

#[test]
fn an_age_past_the_end_pulls_no_more() {
    let end = 2.5 * f64::from(FRAME);
    let run = |steps: usize| {
        let to = class("C_OP_MoveToHitbox", vec![("m_flLifeTimeLerpEnd", num(end))]);
        let mut sim = play(burst(1.0), vec![alive(), start([0.0; 3]), belongs_to(1)], vec![to]);
        (0..steps).for_each(|_| _ = sim.step(FRAME));
        position(&sim, 0)[0]
    };
    // Part of the way while it is younger, and then nothing.
    assert!(run(3) > 1.0 && run(3) < 10.0, "{}", run(3));
    assert_eq!(run(5), run(9));
}

#[test]
fn the_order_of_a_pull_and_a_move_shows() {
    let set = || class("C_OP_SetVec", vec![("m_nOutputField", int(0)), ("m_InputValue", nums(&[0.0, 4.0, 0.0]))]);
    let run = |operators| {
        let mut sim = play(burst(1.0), vec![alive(), start([0.0; 3]), belongs_to(1)], operators);
        (0..3).for_each(|_| _ = sim.step(FRAME));
        position(&sim, 0)
    };
    let half = || pull(vec![("m_flInterpolation", num(0.5))]);
    assert_eq!(run(vec![set(), half()]), [5.0, 2.0, 0.0]);
    assert_eq!(run(vec![half(), set()]), [0.0, 4.0, 0.0]);
}

fn at_height(height: f64, mut fields: Vec<(&'static str, Node)>) -> Node {
    fields.extend([("m_flDesiredHeight", num(height)), (MIDDLE.0, nums(&MIDDLE.1))]);
    class("C_INIT_CreateOnModelAtHeight", fields)
}

#[test]
fn particles_start_in_what_crosses_the_height() {
    let one = |node| {
        let mut sim = play(burst(1.0), vec![alive(), node], vec![]);
        sim.step(FRAME);
        (position(&sim, 0), sim.particles().int(Attribute::HITBOX, 0))
    };
    assert_eq!(one(at_height(63.0, vec![])), ([0.0, 0.0, 60.0], 0));
    assert_eq!(one(at_height(63.0, vec![("m_bForceZ", yes())])), ([0.0, 0.0, 63.0], 0));
    assert_eq!(one(at_height(-2.0, vec![])), ([10.0, 0.0, 0.0], 1));
}

#[test]
fn where_nothing_crosses_the_height_particles_end() {
    let life = |inits| {
        let mut sim = play(burst(1.0), inits, vec![]);
        sim.step(FRAME);
        sim.particles().float(Attribute::LIFETIME, 0)
    };
    assert_eq!(life(vec![alive(), at_height(30.0, vec![])]), 0.0);
    // Unless what comes later says otherwise.
    assert_eq!(life(vec![at_height(30.0, vec![]), alive()]), 9.0);
    assert_eq!(life(vec![alive(), at_height(60.0, vec![])]), 9.0);
}

#[test]
fn particles_at_a_height_take_over_the_speed_of_the_hitbox() {
    let emitter = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(60.0))]);
    let keeps = class("C_OP_BasicMovement", vec![]);
    let mut sim = play(emitter, vec![alive(), at_height(60.0, vec![("m_flHitboxVelocityScale", num(1.0))])], vec![keeps]);
    for k in 0..6 {
        stand(&mut sim, [6.0 * k as f32, 0.0, 0.0]);
        sim.step(FRAME);
    }
    let i = sim.count() - 1;
    let before = sim.particles().vector(Attribute::PREVIOUS_POSITION, i);
    assert!((position(&sim, i)[0] - before[0] - 6.0).abs() < 1e-3 && position(&sim, i)[1..] == before[1..], "{before:?}");
}

/// Whether a particle there is still there.
fn stays(there: [f64; 3], fields: Vec<(&str, Node)>) -> bool {
    let mut sim = play(burst(1.0), vec![alive(), start(there)], vec![class("C_OP_ModelCull", fields)]);
    (0..2).for_each(|_| _ = sim.step(FRAME));
    sim.count() == 1
}

#[test]
fn particles_in_a_hitbox_go() {
    assert!(!stays([11.9, 0.0, 0.0], vec![]));
    assert!(stays([12.1, 0.0, 0.0], vec![]));
    // On the edge is inside.
    assert!(!stays([12.0, 2.0, -2.0], vec![]));
}

#[test]
fn the_box_round_the_model_can_be_enough() {
    let between = [5.0, 0.0, 30.0];
    assert!(stays(between, vec![]) && !stays(between, vec![("m_bBoundBox", yes())]));
}

#[test]
fn or_those_outside_go() {
    let outside = || vec![("m_bCullOutside", yes())];
    assert!(stays([10.0, 0.0, 0.0], outside()) && !stays([10.0, 0.0, 9.0], outside()));
}

#[test]
fn without_a_model_nothing_is_culled() {
    let file = effect(vec![
        ("m_Emitters", arr(vec![burst(1.0)])),
        ("m_Initializers", arr(vec![alive()])),
        ("m_Operators", arr(vec![class("C_OP_ModelCull", vec![("m_bCullOutside", yes())])])),
    ]);
    let mut sim = sim(&file, 1);
    (0..2).for_each(|_| _ = sim.step(FRAME));
    assert_eq!(sim.count(), 1);
}

#[test]
fn the_nearest_hitbox_draws_a_particle_onto_it() {
    let closest = class("C_INIT_SetHitboxToClosest", vec![("m_bUseClosestPointOnHitbox", yes()), ("m_bUpdatePosition", yes())]);
    let run = |inits| {
        let mut sim = play(burst(1.0), inits, vec![]);
        sim.step(FRAME);
        (position(&sim, 0), sim.particles().int(Attribute::HITBOX, 0))
    };
    assert_eq!(run(vec![alive(), start([20.0, 1.0, 0.0]), closest.clone()]), ([12.0, 1.0, 0.0], 1));
    // A place that comes after it is the one that counts.
    assert_eq!(run(vec![alive(), closest, start([20.0, 1.0, 0.0])]).0, [20.0, 1.0, 0.0]);
}

#[test]
fn a_place_drawn_by_the_game_is_reported() {
    let of = |fields| {
        let all = effect(vec![("m_Initializers", arr(vec![class("C_INIT_SetHitboxToClosest", fields)]))]);
        program(&all).report().functions[0].state.clone()
    };
    assert_eq!(of(vec![("m_bUseClosestPointOnHitbox", yes())]), State::Implemented);
    assert!(matches!(of(vec![]), State::Approximate(r) if matches!(r[..], [Reason::Random { .. }])));
}

#[test]
fn control_points_go_where_the_particles_are() {
    let places = class("C_OP_SetControlPointsToModelParticles", vec![("m_nFirstControlPoint", int(5)), ("m_nNumControlPoints", int(3))]);
    let mut sim = play(burst(2.0), vec![alive(), at_height(60.0, vec![])], vec![places]);
    (0..2).for_each(|_| _ = sim.step(FRAME));
    let at = |p: usize| sim.points().get(p).position;
    assert_eq!((at(5), at(6), at(7)), ([0.0, 0.0, 60.0], [0.0, 0.0, 60.0], [0.0; 3]));
    assert!(!sim.is_exact());
}

#[derive(Debug)]
struct Names;

impl World for Names {
    fn trace(&self, _: &Ray) -> Option<Hit> {
        None
    }

    fn sequences(&self, model: &str) -> Option<Vec<String>> {
        let all: &[&str] = match model {
            "a.vmdl" => &["idle", "Run", "walk"],
            "b.vmdl" => &["walk"],
            _ => return None,
        };
        Some(all.iter().map(|s| (*s).to_owned()).collect())
    }
}

fn named(mut fields: Vec<(&str, Node)>, renderers: Vec<Node>) -> Vec<f32> {
    fields.push(("m_names", arr(["walk", "none", "run"].map(s).to_vec())));
    let inits = vec![alive(), class("C_INIT_RandomNamedModelSequence", fields)];
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(4.0)])), ("m_Initializers", arr(inits)), ("m_Renderers", arr(renderers))]), 1);
    let runs = |f: &s2_particle_sim::FunctionReport| f.class == "C_INIT_RandomNamedModelSequence" && f.state == State::Implemented;
    assert!(sim.program().report().functions.iter().any(runs));
    sim.set_world(Arc::new(Names));
    sim.step(FRAME);
    (0..sim.count()).map(|i| sim.particles().float(Attribute::SEQUENCE, i)).collect()
}

#[test]
fn sequences_are_found_by_name_and_taken_in_turn() {
    let own = |name| vec![("m_hModel", res(name)), ("m_bLinear", yes())];
    // A name the model does not have is -1.
    assert_eq!(named(own("a.vmdl"), vec![]), [2.0, -1.0, 1.0, 2.0]);
    assert_eq!(named(own("b.vmdl"), vec![]), [0.0, -1.0, -1.0, 0.0]);
    assert_eq!(named(own("c.vmdl"), vec![]), [-1.0; 4]);
}

#[test]
fn a_shuffle_gives_every_name_once_a_round() {
    let mut first = named(vec![("m_hModel", res("a.vmdl")), ("m_bShuffle", yes())], vec![])[..3].to_vec();
    first.sort_by(f32::total_cmp);
    assert_eq!(first, [-1.0, 1.0, 2.0]);
}

#[test]
fn the_model_can_come_from_the_renderers() {
    let draws = |name| class("C_OP_RenderModels", vec![("m_ModelList", arr(vec![obj(vec![("m_model", res(name))])]))]);
    let linear = || vec![("m_hModel", res("a.vmdl")), ("m_bModelFromRenderer", yes()), ("m_bLinear", yes())];
    let sprites = || class("C_OP_RenderSprites", vec![]);
    assert_eq!(named(linear(), vec![sprites(), draws("b.vmdl"), draws("a.vmdl")])[0], 0.0);
    // Its own only counts when there is no renderer at all.
    assert_eq!(named(linear(), vec![sprites()])[0], -1.0);
    assert_eq!(named(linear(), vec![])[0], 2.0);
}

/// Where the game leaves the number of the hitbox unset.
#[test]
fn particles_on_the_bounds_are_remarked_when_something_follows_them() {
    let run = |shape: Option<Arc<ModelShape>>, operators: Vec<Node>| {
        let inits = arr(vec![alive(), class("C_INIT_CreateOnModel", vec![])]);
        let file = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", inits), ("m_Operators", arr(operators))]);
        let mut sim = sim(&file, 1);
        sim.set_model(0, shape);
        assert!(sim.remarks().is_empty());
        sim.step(FRAME);
        sim.remarks()
    };
    let lock = || vec![class("C_OP_LockToBone", vec![])];
    let bare = ModelShape { hitbox_sets: vec![], ..ModelShape::clone(&model()) };
    assert_eq!(run(Some(Arc::new(bare)), lock()), [Reason::Unnumbered]);
    assert_eq!(run(None, lock()), [Reason::Unnumbered]);
    assert_eq!(run(None, vec![]), []);
    assert_eq!(run(Some(model()), lock()), []);
}
