//! Scalar ramps, clamps, fades and noise in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

fn system(life: f64, count: f64, operators: Vec<Node>) -> Sim {
    let mut s = sim(&effect(vec![("m_flConstantLifespan", num(life)), ("m_Emitters", arr(vec![burst(count)])), ("m_Operators", arr(operators))]), 5);
    s.step(FRAME);
    s
}

// 1C7C90
#[test]
fn fade_and_kill_writes_alpha_and_removes_the_dead() {
    let fade = |strength: f64| {
        class("C_OP_FadeAndKill", vec![("m_flStartFadeOutTime", num(0.0)), ("m_flEndFadeOutTime", num(1.0)), ("m_flOpStrength", num(strength))])
    };
    // Half a life old: the curve is half way to 0.
    let half = f64::from(FRAME) * 2.0;
    assert!((system(half, 2.0, vec![fade(1.0)]).floats(Attribute::ALPHA)[1] - 0.5).abs() < 1e-5);
    assert!((system(half, 1.0, vec![fade(0.5)]).floats(Attribute::ALPHA)[0] - 0.75).abs() < 1e-5);
    assert_eq!(system(f64::from(FRAME) * 0.5, 3.0, vec![fade(1.0)]).count(), 0);
}

// 1CFF80
#[test]
fn what_can_be_seen_sets_a_number() {
    let seen = |field: Attribute, to: f64, strength: f64| {
        let fields =
            vec![("m_nFieldOutput", int(field.index() as i64)), ("m_flOutputMin", num(0.0)), ("m_flOutputMax", num(to)), ("m_flOpStrength", num(strength))];
        system(10.0, 5.0, vec![class("C_OP_RemapVisibilityScalar", fields)]).floats(field)
    };
    assert_eq!(seen(Attribute::RADIUS, 6.0, 1.0), [6.0; 5]);
    // Half way from the constant radius.
    assert_eq!(seen(Attribute::RADIUS, 6.0, 0.5), [5.5; 5]);
    assert_eq!(seen(Attribute::ALPHA, 0.25, 1.0), [0.25; 5]);
    assert_eq!(seen(Attribute::ALPHA, 3.0, 1.0), [1.0; 5]);
}

// 1D3A20
#[test]
fn a_simple_ramp_adds_rate_times_step_and_strength() {
    let ramp = class("C_OP_RampScalarLinearSimple", vec![("m_Rate", num(60.0)), ("m_nField", int(3)), ("m_flOpStrength", num(0.5))]);
    let radius = |frames: usize| {
        let mut s = system(10.0, 1.0, vec![ramp.clone()]);
        (1..frames).for_each(|_| {
            s.step(FRAME);
        });
        s.floats(Attribute::RADIUS)[0]
    };
    let start = system(10.0, 1.0, vec![]).floats(Attribute::RADIUS)[0];
    assert!((radius(1) - start - 0.5).abs() < 1e-5 && (radius(3) - start - 1.5).abs() < 1e-5);
}

// 1C9660
#[test]
fn a_clamp_reads_its_bounds_for_each_particle() {
    let clamp = class("C_OP_ClampScalar", vec![("m_nFieldOutput", int(3)), ("m_flOutputMin", num(2.0)), ("m_flOutputMax", uniform(3.0, 4.0))]);
    let s = system(10.0, 8.0, vec![clamp]);
    let radius = s.floats(Attribute::RADIUS);
    // The constant radius is above every upper bound, and each particle has its own.
    assert!(radius.iter().all(|r| (3.0..=4.0).contains(r)), "{radius:?}");
    assert!(radius.windows(2).any(|w| w[0] != w[1]), "{radius:?}");
}

// 1D3030
#[test]
fn each_particle_ramps_at_its_own_rate() {
    let ramp = class("C_OP_RampScalarLinear", vec![("m_RateMin", num(60.0)), ("m_RateMax", num(120.0)), ("m_nField", int(3))]);
    let start = system(10.0, 1.0, vec![]).floats(Attribute::RADIUS)[0];
    let mut s = system(10.0, 8.0, vec![ramp]);
    let first = s.floats(Attribute::RADIUS);
    assert!(first.iter().all(|r| (start + 0.999..=start + 2.001).contains(r)), "{first:?}");
    assert!(first.windows(2).any(|w| w[0] != w[1]), "{first:?}");
    // The number follows the id and the salt, so every step adds the same.
    s.step(FRAME);
    for (second, first) in s.floats(Attribute::RADIUS).iter().zip(&first) {
        assert!((second - first - (first - start)).abs() < 1e-4);
    }
}

// 1D5140
#[test]
fn vector_noise_sets_or_adds() {
    let noise = |additive: bool, strength: f64| {
        let ends = nums(&[60.0, 0.0, -60.0]);
        let mut fields = vec![("m_vecOutputMin", ends.clone()), ("m_vecOutputMax", ends), ("m_flOpStrength", num(strength))];
        fields.push(("m_nFieldOutput", int(0)));
        if additive {
            fields.push(("m_bAdditive", yes()));
            // Says it writes the previous position, which is stored only then or when another function writes it.
            fields.push(("m_bOffset", yes()));
        }
        class("C_OP_VectorNoise", fields)
    };
    let at = |a| {
        let s = system(10.0, 1.0, vec![noise(a, 0.5)]);
        (s.particles().vector(Attribute::POSITION, 0), s.particles().vector(Attribute::PREVIOUS_POSITION, 0))
    };
    // Setting takes neither the step nor the strength; adding takes both and moves the previous position along.
    assert_eq!(at(false).0, [60.0, 0.0, -60.0]);
    let (now, before) = at(true);
    assert!((now[0] - 0.5).abs() < 1e-6 && now[1] == 0.0 && (now[2] + 0.5).abs() < 1e-6, "{now:?}");
    assert_eq!(now, before);
}

// 112DF0, 1C51F0
#[test]
fn a_noise_force_pushes_what_moves() {
    let force = |kind: &str, strength: f64| {
        class(
            "C_OP_CurlNoiseForce",
            vec![
                ("m_nNoiseType", s(kind)),
                ("m_vecNoiseFreq", nums(&[0.0; 3])),
                ("m_vecOffset", nums(&[0.25, 0.5, 0.75])),
                ("m_vecNoiseScale", nums(&[3600.0, 7200.0, 0.0])),
                ("m_flOpStrength", num(strength)),
            ],
        )
    };
    let moved = |forces: Vec<Node>, moving: bool| {
        let movement = if moving { vec![class("C_OP_BasicMovement", vec![("m_Gravity", nums(&[0.0, 0.0, 3600.0]))])] } else { vec![] };
        let mut s = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Operators", arr(movement)), ("m_ForceGenerators", arr(forces))]), 5);
        s.step(FRAME);
        s.particles().vector(Attribute::POSITION, 0)
    };
    let noise = s2_particle_sim::noise::vector([0.25, 0.5, 0.75]);
    // Gravity and the force are added up, then moved by the step squared: 3600 units per second squared is 1 here.
    let got = moved(vec![force("PARTICLE_DIR_NOISE_PERLIN", 1.0)], true);
    let want = [noise[0], noise[1] * 2.0, 1.0];
    assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5), "{got:?} {want:?}");
    let got = moved(vec![force("PARTICLE_DIR_NOISE_PERLIN", 0.5), force("PARTICLE_DIR_NOISE_PERLIN", 0.25)], true);
    assert!((got[0] - noise[0] * 0.75).abs() < 1e-5 && (got[2] - 1.0).abs() < 1e-5, "{got:?}");
    assert_eq!(moved(vec![force("PARTICLE_DIR_NOISE_PERLIN", 1.0)], false), [0.0; 3]);
    // The curling noise is another one.
    assert_ne!(moved(vec![force("PARTICLE_DIR_NOISE_CURL", 1.0)], true)[0], got[0]);
}

// 113526
#[test]
fn the_cell_noise_pulls_to_the_nearest_strewn_point() {
    let force = |seed: f64, jitter: f64, strength: f64| {
        class(
            "C_OP_CurlNoiseForce",
            vec![
                ("m_nNoiseType", s("PARTICLE_DIR_NOISE_WORLEY_BASIC")),
                ("m_vecNoiseFreq", nums(&[0.0; 3])),
                ("m_vecOffset", nums(&[1.25, 2.5, 3.75])),
                ("m_vecNoiseScale", nums(&[3600.0, 7200.0, 3600.0])),
                ("m_flWorleySeed", num(seed)),
                ("m_flWorleyJitter", num(jitter)),
                ("m_flOpStrength", num(strength)),
            ],
        )
    };
    let moved = |force: Node| {
        let movement = arr(vec![class("C_OP_BasicMovement", vec![])]);
        let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Operators", movement), ("m_ForceGenerators", arr(vec![force]))]);
        let mut s = sim(&e, 5);
        s.step(FRAME);
        s.particles().vector(Attribute::POSITION, 0)
    };
    let close = |got: [f32; 3], want: [f32; 3]| assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5), "{got:?} {want:?}");
    // The engine's result for this point, with y doubled; a step squared turns 3600 into 1.
    close(moved(force(0.0, 0.5, 1.0)), [-0.200_980_4, -0.194_117_64 * 2.0, -0.514_705_9]);
    close(moved(force(0.0, 0.5, 0.5)), [-0.100_490_2, -0.194_117_64, -0.257_352_95]);
    // Without straying the points are the corners: x is 0.25 away, z 0.25, and of the two along y the lower comes first.
    close(moved(force(3.0, 0.0, 1.0)), [-0.25, -1.0, 0.25]);
}

// Operators move whole blocks of four, and an initializer that reads what is not filled yet finds what they left.
#[test]
fn a_new_particle_starts_from_what_operators_left_in_its_place() {
    let play = |gravity: f64| {
        let mut s = sim(
            &effect(vec![
                ("m_Emitters", arr(vec![class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(60.0))])])),
                ("m_Initializers", arr(vec![class("C_INIT_InitialVelocityNoise", vec![("m_flNoiseScaleLoc", num(5.0))])])),
                ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![("m_Gravity", nums(&[0.0, 0.0, gravity]))])])),
            ]),
            5,
        );
        s.step(FRAME);
        let left = s.particles().vector(Attribute::POSITION, 3)[2];
        s.step(FRAME);
        assert_eq!((s.count(), s.particles().lanes()), (2, 4));
        (left, [0, 1].map(|i| s.particles().vector(Attribute::POSITION, i)[0]))
    };
    let (still, falling) = (play(0.0), play(-3600.0));
    assert!(still.0 == 0.0 && (falling.0 + 1.0).abs() < 1e-5, "{falling:?}");
    // Gravity points down, and still the second one moves aside in another way.
    assert_eq!(still.1[0], falling.1[0]);
    assert!((still.1[1] - falling.1[1]).abs() > 1e-4, "{still:?} {falling:?}");
}

// 1D5140, 3D770
#[test]
fn noise_added_to_what_nothing_stores_goes_to_the_shared_default() {
    let ends = nums(&[60.0, 0.0, 0.0]);
    let noise = class("C_OP_VectorNoise", vec![("m_vecOutputMin", ends.clone()), ("m_vecOutputMax", ends), ("m_nFieldOutput", int(0)), ("m_bAdditive", yes())]);
    let s = system(10.0, 5.0, vec![noise]);
    assert!(!s.particles().is_stored(Attribute::PREVIOUS_POSITION));
    // Once for each of the two blocks.
    let before = s.particles().vector(Attribute::PREVIOUS_POSITION, 0)[0];
    assert!((before - 2.0).abs() < 1e-5 && (s.particles().vector(Attribute::POSITION, 0)[0] - 1.0).abs() < 1e-5, "{before}");
}

// 1FF9DA, 1D12AB: these two count particles.
#[test]
fn some_operators_leave_the_empty_places_alone() {
    let turned = ControlPoint { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], ..ControlPoint::default() };
    let normal = class("C_OP_SetVec", vec![("m_InputValue", nums(&[1.0, 0.0, 0.0])), ("m_nOutputField", int(21))]);
    let mut s = system(1.0, 1.0, vec![normal, class("C_OP_NormalLock", vec![("m_nControlPointNumber", int(1))])]);
    s.set_point(1, turned);
    s.step(FRAME);
    assert_eq!([0, 1].map(|i| s.particles().vector(Attribute::NORMAL, i)), [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]);

    let lerp = class("C_OP_LerpEndCapScalar", vec![("m_flOutput", num(0.0)), ("m_flLerpTime", num(0.5))]);
    let mut s = system(1.0, 1.0, vec![lerp]);
    s.stop_as_abilities_do();
    (0..8).for_each(|_| _ = s.step(0.1));
    let radius = [0, 1].map(|i| s.particles().float(Attribute::RADIUS, i));
    assert!(radius[0] < 1e-5 && radius[1] > 1.0, "{radius:?}");
}

// The class has no slot 21.
#[test]
fn a_normal_lock_remembers_the_point_over_a_restart() {
    let normal = class("C_OP_SetVec", vec![("m_InputValue", nums(&[1.0, 0.0, 0.0])), ("m_nOutputField", int(21))]);
    let mut s = system(1.0, 1.0, vec![normal, class("C_OP_NormalLock", vec![("m_nControlPointNumber", int(1))])]);
    assert_eq!(s.particles().vector(Attribute::NORMAL, 0), [1.0, 0.0, 0.0]);
    s.set_point(1, ControlPoint { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], ..ControlPoint::default() });
    s.restart();
    s.step(FRAME);
    let first = s.particles().vector(Attribute::NORMAL, 0);
    s.step(FRAME);
    assert_eq!([first, s.particles().vector(Attribute::NORMAL, 0)], [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]);
}

// The class has no slot 21.
#[test]
fn the_turns_of_a_path_go_on_over_a_restart() {
    let path = obj(vec![("m_nStartControlPointNumber", int(0)), ("m_nEndControlPointNumber", int(1))]);
    let members = vec![("m_flNumToAssign", num(3.0)), ("m_flCohesionStrength", num(1.0)), ("m_bLoop", yes()), ("m_PathParams", path)];
    let mut s = system(1.0, 1.0, vec![class("C_OP_MaintainSequentialPath", members)]);
    s.set_point(1, ControlPoint::at([16.0, 0.0, 0.0]));
    let next = |s: &mut Sim| {
        s.step(FRAME);
        s.particles().vector(Attribute::POSITION, 0)[0]
    };
    assert_eq!(next(&mut s), 8.0);
    s.restart();
    assert_eq!([next(&mut s), next(&mut s)], [16.0, 0.0]);
}

// BB970: the time a step before is not quite the last frame's.
#[test]
fn a_lock_first_looks_back_at_the_last_frame() {
    let emitter = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(0.04))]);
    let lock = class("C_OP_PositionLock", vec![("m_bLockRot", yes())]);
    let mut s = sim(&effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Operators", arr(vec![lock]))]), 1);
    (0..2).for_each(|_| _ = s.step(FRAME));
    assert_eq!(s.count(), 0);
    s.set_point(0, ControlPoint::at([1024.0, 0.0, 0.0]));
    s.step(FRAME);
    assert_eq!((s.count(), s.particles().vector(Attribute::POSITION, 1)), (1, [1024.0, 0.0, 0.0]));
}

// The engine's own code, run outside the game.
#[test]
fn an_angle_reads_back_as_degrees() {
    let yaw = || class("C_OP_SetFloat", vec![("m_InputValue", num(64.0)), ("m_nOutputField", int(12))]);
    let read = obj(vec![("m_nType", s("PF_TYPE_PARTICLE_FLOAT")), ("m_nScalarAttribute", int(12))]);
    let s = system(1.0, 1.0, vec![yaw(), class("C_OP_SetFloat", vec![("m_InputValue", read)])]);
    assert_eq!(s.particles().float(Attribute::RADIUS, 0), 63.999996);
}

// 208A64, 20ADBB, 209EB0
#[test]
fn expressions_set_the_empty_places_too() {
    let float = |a: Attribute, op: Node| {
        let s = system(1.0, 1.0, vec![op]);
        [0, 3].map(|i| s.particles().float(a, i))
    };
    let scalar = class("C_OP_SetAttributeToScalarExpression", vec![("m_flInput1", num(2.0)), ("m_flInput2", num(1.0))]);
    assert_eq!(float(Attribute::RADIUS, scalar), [3.0; 2]);
    let ends = |name| class(name, vec![("m_vInput1", nums(&[2.0, 0.0, 0.0])), ("m_vInput2", nums(&[1.0, 0.0, 0.0]))]);
    assert_eq!(float(Attribute::RADIUS, ends("C_OP_SetFloatAttributeToVectorExpression")), [2.0; 2]);
    let s = system(1.0, 1.0, vec![ends("C_OP_SetVectorAttributeToVectorExpression")]);
    assert_eq!([0, 3].map(|i| s.particles().vector(Attribute::NORMAL, i)), [[3.0, 0.0, 0.0]; 2]);
}
