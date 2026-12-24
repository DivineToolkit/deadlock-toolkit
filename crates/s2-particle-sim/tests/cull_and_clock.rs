//! What a distance cull and a line of sight ask, how often constraints pass, what the ground keeps and the machine's
//! clock.

#![expect(clippy::expect_used, reason = "setup failures should fail the test")]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::world::{FlatGround, Hit, Ray};
use s2_particle_sim::{Attribute, ControlPoint, Options, Sim, World};

fn at(x: f64, y: f64, z: f64) -> Node {
    class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", nums(&[x, y, z]))])
}

/// The x of those left after a step at this distance from control point 0; the step before was at `idle`, which culls
/// none, and left the box.
fn culled(inside: bool, idle: f32, distance: f32, offset: f64, places: [f64; 2]) -> Vec<f32> {
    let mut fields = vec![
        ("m_flDistance", obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(1))])),
        ("m_vecPointOffset", nums(&[offset, 0.0, 0.0])),
    ];
    if inside {
        fields.push(("m_bCullInside", yes()));
    }
    let x = obj(vec![
        ("m_nType", s("PF_TYPE_PARTICLE_NUMBER")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(1.0)),
        ("m_flOutput0", num(places[0])),
        ("m_flOutput1", num(places[1])),
    ]);
    let place =
        obj(vec![("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")), ("m_FloatComponentX", x), ("m_FloatComponentY", num(0.0)), ("m_FloatComponentZ", num(0.0))]);
    let place = class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", place)]);
    let file = effect(vec![
        ("m_flConstantRadius", num(0.5)),
        ("m_Emitters", arr(vec![burst(2.0)])),
        ("m_Initializers", arr(vec![place])),
        ("m_Operators", arr(vec![class("C_OP_DistanceCull", fields)])),
    ]);
    let mut sim = sim(&file, 1);
    for distance in [idle, distance] {
        sim.set_point(1, ControlPoint::at([distance, 0.0, 0.0]));
        sim.step(FRAME);
    }
    (0..sim.count()).map(|i| sim.particles().vector(Attribute::POSITION, i)[0]).collect()
}

// 1F1CD0: the ball round the control point, without the offset, is held against the box of the frame before. Where it
// does not reach the box, a cull inside does nothing, and where it does, a cull outside does nothing.
#[test]
fn a_cull_asks_the_box_first() {
    // The box reaches 10 further than the particles.
    assert_eq!(culled(false, 1e4, 45.0, 0.0, [40.0, 60.0]), [40.0, 60.0]);
    assert_eq!(culled(false, 1e4, 20.0, 0.0, [40.0, 60.0]), []);
    assert_eq!(culled(true, 0.0, 5.0, 100.0, [100.0, 130.0]), [100.0, 130.0]);
    assert_eq!(culled(true, 0.0, 15.0, 0.0, [10.0, 30.0]), [30.0]);
    // The particles are measured from the point with the offset.
    assert_eq!(culled(true, 0.0, 5.0, 10.0, [10.0, 30.0]), [30.0]);
}

/// Keeps the lines asked and meets nothing.
#[derive(Debug, Default)]
struct Asked(Mutex<Vec<Ray>>);

impl World for Asked {
    fn trace(&self, ray: &Ray) -> Option<Hit> {
        self.0.lock().ok()?.push(*ray);
        None
    }
}

/// The line of sight from the transform at (10, 0, 0) to a particle at (10, 0, -30).
fn sight(longest: Option<f64>) -> Ray {
    let mut fields = vec![("m_nFieldOutput", int(3)), ("m_bLOS", yes())];
    fields.extend(longest.map(|v| ("m_flMaxTraceLength", num(v))));
    let file = effect(vec![
        ("m_Emitters", arr(vec![burst(1.0)])),
        ("m_Initializers", arr(vec![at(10.0, 0.0, -30.0)])),
        ("m_Operators", arr(vec![class("C_OP_DistanceToTransform", fields)])),
    ]);
    let world = Arc::new(Asked::default());
    let mut sim = sim(&file, 1);
    sim.set_world(Arc::clone(&world) as Arc<dyn World>);
    sim.set_point(0, ControlPoint::at([10.0, 0.0, 0.0]));
    sim.step(FRAME);
    let ray = world.0.lock().ok().and_then(|r| r.first().copied());
    ray.expect("a line was asked")
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-2), "{a:?} is not {b:?}");
}

// 1EA000: the limit is held against the square of the distance, and what is over it goes this far from the transform
// along the way of the particle from the origin.
#[test]
fn a_line_of_sight_is_cut_at_its_longest() {
    let whole = sight(None);
    assert_eq!((whole.start, whole.end, whole.mask), ([10.0, 0.0, 0.0], [10.0, 0.0, -30.0], 0x8_0080));
    assert_eq!(sight(Some(-1.0)).end, [10.0, 0.0, -30.0]);
    let part = 40.0 / 1000.0_f32.sqrt();
    close(sight(Some(40.0)).end, [10.0 + 10.0 * part, 0.0, -30.0 * part]);
}

// The engine passes as often as the file asks, while something moves: two planes at 45 degrees halve what is left with
// each pass.
#[test]
fn constraints_pass_as_often_as_asked() {
    let plane = |normal: [f64; 3]| class("C_OP_PlanarConstraint", vec![("m_PointOnPlane", nums(&[0.0; 3])), ("m_PlaneNormal", nums(&normal))]);
    let half = std::f64::consts::FRAC_1_SQRT_2;
    for (passes, left) in [(1, 2.0), (3, 0.5), (6, 0.0625)] {
        let still = class("C_INIT_InitVec", vec![("m_nOutputField", int(2)), ("m_InputValue", nums(&[-4.0, 0.0, -4.0]))]);
        let file = effect(vec![
            ("m_flConstantRadius", num(0.0)),
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![at(-4.0, 0.0, -4.0), still])),
            ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![("m_nMaxConstraintPasses", int(passes))])])),
            ("m_Constraints", arr(vec![plane([0.0, 0.0, 1.0]), plane([half, 0.0, -half])])),
        ]);
        let mut sim = sim(&file, 1);
        sim.step(FRAME);
        close(sim.particles().vector(Attribute::POSITION, 0), [-left, 0.0, -left]);
    }
}

/// Flat ground until it is taken away.
#[derive(Debug, Default)]
struct Ground(AtomicBool);

impl World for Ground {
    fn trace(&self, ray: &Ray) -> Option<Hit> {
        if self.0.load(Ordering::Relaxed) {
            return None;
        }
        FlatGround::default().trace(ray)
    }
}

// ED7E0: a line that meets nothing takes the plane of its side with it.
#[test]
fn a_plane_is_dropped_when_its_line_meets_nothing() {
    let falling = |start: Option<f64>| {
        let mut fields = vec![("m_nParticlesToEmit", num(1.0))];
        fields.extend(start.map(|t| ("m_flStartTime", num(t))));
        class("C_OP_InstantaneousEmitter", fields)
    };
    let previous = class("C_INIT_InitVec", vec![("m_nOutputField", int(2)), ("m_InputValue", nums(&[0.0, 0.0, 8.0]))]);
    let ground = class(
        "C_OP_WorldTraceConstraint",
        vec![("m_nCollisionMode", s("COLLISION_MODE_PER_FRAME_PLANESET")), ("m_flCollisionConfirmationSpeed", num(1e6)), ("m_flRetestRate", num(0.0))],
    );
    let file = effect(vec![
        ("m_flConstantRadius", num(4.0)),
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![falling(None), falling(Some(2.0))])),
        ("m_Initializers", arr(vec![at(2.0, 0.0, 4.0), previous])),
        ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![])])),
        ("m_Constraints", arr(vec![ground])),
    ]);
    let world = Arc::new(Ground::default());
    let mut sim = sim(&file, 1);
    sim.set_world(Arc::clone(&world) as Arc<dyn World>);
    sim.set_point(0, ControlPoint::at([0.0, 0.0, 20.0]));
    sim.step(0.05);
    world.0.store(true, Ordering::Relaxed);
    while sim.count() < 2 {
        sim.step(0.05);
    }
    close(sim.particles().vector(Attribute::POSITION, 1), [4.0, 0.0, 0.0]);
}

/// The radii after one step of half a second of particles coloured by noise of their creation.
fn noisy(count: f64, offset: f64, per_millisecond: f64, clock: u32, groups: bool) -> Vec<f32> {
    let noise = class(
        "C_INIT_CreationNoise",
        vec![
            ("m_nFieldOutput", int(3)),
            ("m_flOffset", num(offset)),
            ("m_flWorldTimeScale", num(per_millisecond)),
            ("m_flOutputMax", num(100.0)),
            ("m_flNoiseScale", num(1.0)),
        ],
    );
    let file: ParticleFile = effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(vec![noise]))]);
    let options = if groups { Options::unseeded(1) } else { Options::seeded(1) };
    let mut sim =
        Sim::new(program(&file), Arc::new(s2_particle_sim::Tables::substitute()), Options { world_time: clock, ..options }).expect("a program that plays");
    sim.step(0.5);
    sim.floats(Attribute::RADIUS)
}

// 148570: the clock in milliseconds, times the scale, moves the place in the noise as the offset does. It starts at the
// number given and goes on with the frames.
#[test]
fn the_machines_clock_moves_the_noise() {
    let still = |offset| noisy(1.0, offset, 0.0, 1000, false);
    assert_ne!(still(0.0), still(0.5));
    assert_ne!(still(0.5), still(1.5));
    let near = |a: Vec<f32>, b: Vec<f32>| assert!((a[0] - b[0]).abs() < 1e-3, "{a:?} is not {b:?}");
    near(noisy(1.0, 0.0, 0.001, 0, false), still(0.5));
    near(noisy(1.0, 0.0, 0.001, 1000, false), still(1.5));
}

// 148300: initializers that run four at a time leave the clock out.
#[test]
fn groups_of_four_leave_the_clock_out() {
    assert_eq!(noisy(16.0, 0.0, 0.001, 1000, true), noisy(16.0, 0.0, 0.0, 1000, true));
}
