//! How a frame is split into steps, and when a function runs.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::DrawList;
use s2_particle_sim::math::finite;
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::{Options, Program, Sim, Tables};
use std::sync::Arc;

fn empty(members: Vec<(&str, Node)>) -> s2_particle_sim::Sim {
    sim(&effect(members), 1)
}

#[test]
fn a_frame_is_one_step_until_the_longest_step() {
    let mut sim = empty(vec![]);
    assert_eq!((sim.step(0.1), sim.step(0.25)), (1, 3));
    let t = sim.time();
    assert!((t.current - 0.35).abs() < 1e-6 && (t.dt - 0.05).abs() < 1e-6 && t.previous_dt == 0.1, "{t:?}");
}

#[test]
fn at_most_ten_steps_are_simulated() {
    let mut sim = empty(vec![]);
    assert_eq!(sim.step(60.0), 10);
    assert!((sim.time().current - 1.0).abs() < 1e-5);
    let mut sim = empty(vec![("m_flMaximumTimeStep", num(0.02))]);
    sim.step(60.0);
    assert!((sim.time().current - 0.2).abs() < 1e-5);
}

#[test]
fn a_step_of_zero_or_less_only_starts_the_effect() {
    let mut sim = empty(vec![("m_nInitialParticles", int(3))]);
    for dt in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e-30] {
        assert_eq!(sim.step(dt), 0);
        assert_eq!((sim.count(), sim.time().current), (3, 0.0));
    }
}

// 477A7
#[test]
fn a_maximum_time_can_shorten_the_first_frames() {
    let mut sim = empty(vec![("m_flMaximumSimTime", num(0.05)), ("m_flMinimumSimTime", num(0.01)), ("m_nMinimumFrames", int(1))]);
    let times: Vec<f32> = (0..3)
        .map(|_| {
            sim.step(0.08);
            sim.time().current
        })
        .collect();
    for (t, expected) in times.iter().zip([0.05, 0.06, 0.14]) {
        assert!((t - expected).abs() < 1e-6, "{times:?}");
    }
}

#[test]
fn an_effect_freezes_after_its_stop_time() {
    let mut sim = empty(vec![("m_flStopSimulationAfterTime", num(0.03))]);
    let steps: Vec<u32> = (0..4).map(|_| sim.step(FRAME)).collect();
    assert_eq!(steps, [1, 1, 0, 0]);
}

// 47AA4, 23710
#[test]
fn a_minimum_step_runs_ahead_and_the_drawing_lies_between() {
    let mut sim = empty(vec![
        ("m_flMinimumTimeStep", num(0.045)),
        ("m_Emitters", arr(vec![burst(1.0)])),
        (
            "m_Initializers",
            arr(vec![class(
                "C_INIT_CreateWithinSphereTransform",
                vec![("m_LocalCoordinateSystemSpeedMin", nums(&[100.0, 0.0, 0.0])), ("m_LocalCoordinateSystemSpeedMax", nums(&[100.0, 0.0, 0.0]))],
            )]),
        ),
        ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![])])),
        ("m_Renderers", arr(vec![class("C_OP_RenderSprites", vec![])])),
    ]);
    let mut list = DrawList::default();
    let (mut steps, mut shown) = (Vec::new(), Vec::new());
    for _ in 0..8 {
        steps.push(sim.step(0.01));
        sim.draw(&mut list);
        let r = list.sprites[0].records[0];
        shown.push((r.color[3], r.position[0], r.age));
    }
    assert_eq!(steps, [1, 0, 0, 0, 1, 0, 0, 0]);
    // Hidden while the time shown lies inside the step it was born in.
    assert_eq!(shown[..4].iter().map(|s| s.0).collect::<Vec<_>>(), [0; 4]);
    for (k, (alpha, x, age)) in shown.iter().enumerate().skip(4) {
        let t = 0.01 * (k + 1) as f32;
        assert!(*alpha == 255 && (x - 100.0 * t).abs() < 1e-3 && (age - t).abs() < 1e-5, "{k}: {alpha} {x} {age}");
    }
}

fn radius_after(gate: Vec<(&str, Node)>, seconds: f32) -> f32 {
    let mut fields = vec![("m_flStartScale", num(2.0)), ("m_flEndScale", num(2.0))];
    fields.extend(gate);
    let mut sim = empty(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Operators", arr(vec![class("C_OP_InterpolateRadius", fields)]))]);
    sim.step(seconds);
    sim.floats(Attribute::RADIUS)[0]
}

// 3F560
#[test]
fn the_gate_decides_whether_a_function_runs() {
    assert_eq!(radius_after(vec![], 0.05), 10.0);
    for off in [
        ("m_bDisableOperator", yes()),
        ("m_nOpEndCapState", s("PARTICLE_ENDCAP_ENDCAP_ON")),
        ("m_nToolsState", s("PARTICLE_TOOLS_STATE_TOOLS_ONLY")),
        ("m_flOpStrength", num(-1.0)),
        ("m_flOpStartFadeInTime", num(0.06)),
        ("m_flOpEndFadeOutTime", num(0.04)),
    ] {
        let name = off.0;
        if s2_particle::schema::schema()
            .enum_named("ParticleEndcapMode_t")
            .is_some_and(|e| name == "m_nOpEndCapState" && e.value("PARTICLE_ENDCAP_ENDCAP_ON").is_none())
        {
            assert_eq!(radius_after(vec![("m_nOpEndCapState", int(1))], 0.05), 5.0);
            continue;
        }
        if name == "m_nToolsState" {
            assert_eq!(radius_after(vec![(name, int(0))], 0.05), 5.0);
            assert_eq!(radius_after(vec![(name, int(1))], 0.05), 10.0);
            continue;
        }
        assert_eq!(radius_after(vec![off], 0.05), 5.0, "{name}");
    }
    assert_eq!(radius_after(vec![("m_nOpEndCapState", int(0))], 0.05), 10.0);
    assert_eq!(radius_after(vec![("m_flOpFadeOscillatePeriod", num(0.04)), ("m_flOpStartFadeInTime", num(0.5))], 0.05), 5.0);
}

#[test]
fn finished_when_nothing_lives_or_is_to_come() {
    let late = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(2.0)), ("m_flStartTime", num(0.05))]);
    let mut sim = empty(vec![("m_flConstantLifespan", num(0.035)), ("m_Emitters", arr(vec![late])), ("m_Operators", arr(vec![decay()]))]);
    let mut seen = Vec::new();
    for _ in 0..8 {
        sim.step(0.02);
        seen.push((sim.count(), sim.finished()));
    }
    // Born at 0.05 and dead once their age reaches 0.035.
    assert_eq!(seen, [(0, false), (0, false), (2, false), (2, false), (0, true), (0, true), (0, true), (0, true)]);
    assert_eq!(finite(f64::NAN), 0.0);
}

#[test]
fn a_clone_runs_on_the_same() {
    let mut a = sim(&impact_flash(), 77);
    a.step(FRAME);
    let mut b = a.clone();
    let mut again = sim(&impact_flash(), 77);
    again.step(FRAME);
    for _ in 0..6 {
        let mut lists = [DrawList::default(), DrawList::default(), DrawList::default()];
        for (s, l) in [&mut a, &mut b, &mut again].into_iter().zip(&mut lists) {
            s.step(FRAME);
            s.draw(l);
        }
        assert_eq!(lists[0], lists[1]);
        assert_eq!(lists[0], lists[2]);
    }
}

/// Moves control point 1 by 1 along x and puts 2 where 1 was at the end of the frame before.
struct Follow;

impl Operator for Follow {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        cx.set_point(2, cx.points.previous(1));
        let [x, y, z] = cx.points.get(1).position;
        assert!(cx.set_point(1, ControlPoint::at([x + 1.0, y, z])) && !cx.set_point(64, ControlPoint::default()));
    }
}

static FOLLOW: ClassDef =
    ClassDef { name: "C_OP_SetSingleControlPointPosition", list: List::PreEmission, engine: &[], notes: &[], build: |_| Ok(Built::operator(Follow)) };

// 443E1, 47668
#[test]
fn control_points_are_remembered_after_each_operator_at_the_start_and_then_each_frame() {
    let follow = || class(FOLLOW.name, vec![]);
    let e = effect(vec![("m_PreEmissionOperators", arr(vec![follow(), follow()]))]);
    let program = Arc::new(Program::build_with(&e, &[&FOLLOW]).unwrap());
    let mut sim = Sim::new(program, Arc::new(Tables::substitute()), Options::seeded(1)).unwrap();
    let mut now = |dt| {
        sim.step(dt);
        [sim.points().get(1), sim.points().previous(1), sim.points().get(2)].map(|p| p.position[0])
    };
    // The second operator already finds what the first did, and nothing counts as moved.
    assert_eq!(now(0.0), [2.0, 2.0, 1.0]);
    assert_eq!(now(0.05), [4.0, 4.0, 2.0]);
    // Two steps in one frame see the same frame before.
    assert_eq!(now(0.2), [8.0, 8.0, 4.0]);
}

/// Draws once when created, and shows on point 3 what it drew, its own constant random input and its restarts.
struct Drawing(FloatValue);

impl Operator for Drawing {
    type State = [f32; 2];

    fn access(&self) -> Access {
        Access::default()
    }

    fn create(&self, random: &mut Random) -> [f32; 2] {
        [random.query(), 0.0]
    }

    fn restart(&self, state: &mut [f32; 2], _cx: &mut StepCx) {
        state[1] += 1.0;
    }

    fn run(&self, state: &mut [f32; 2], cx: &mut StepCx, _strength: f32) {
        let own = self.0.collection(cx);
        let index = 3 + cx.random.salt() as usize / 17;
        cx.set_point(index, ControlPoint::at([state[0], own, state[1]]));
    }
}

static DRAWING: ClassDef = ClassDef {
    name: "C_OP_SetSingleControlPointPosition",
    list: List::PreEmission,
    engine: &[],
    notes: &[],
    build: |b| {
        let own = b.float_input("m_flOpStrength")?;
        Ok(Built::operator(Drawing(own)))
    },
};

// 38B80, 3FCF0
#[test]
fn a_function_draws_after_its_own_integers_and_before_the_next_ones() {
    // The strength is read by the gate and once more by the class: two integers each.
    let e = effect(vec![("m_PreEmissionOperators", arr(vec![class(DRAWING.name, vec![("m_flOpStrength", uniform(1.0, 2.0))]); 2]))]);
    let program = Arc::new(Program::build_with(&e, &[&DRAWING]).unwrap());
    let mut sim = Sim::new(program, Arc::new(Tables::substitute()), Options::seeded(1)).unwrap();
    let r = |i| sim.random().at(1 + i);
    let own = |slot: i32, salt: i32| r((r(slot) * -2_147_483_648.0) as i32 + salt) + 1.0;
    let first = [[r(2), own(1, 0), 0.0], [r(5), own(4, 17), 0.0]];
    // The integers are drawn anew on a restart, what the functions drew themselves is not.
    let second = [[r(2), own(7, 0), 1.0], [r(5), own(9, 17), 1.0]];
    let now = |sim: &Sim| [3, 4].map(|i| sim.points().get(i).position);
    sim.step(0.0);
    assert_eq!((now(&sim), sim.random().queries()), (first, 6));
    sim.restart();
    sim.step(0.0);
    assert_eq!((now(&sim), sim.random().queries()), (second, 10));
}
