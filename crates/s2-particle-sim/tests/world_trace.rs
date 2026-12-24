//! `C_OP_WorldTraceConstraint` under a moving particle.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use s2_kv3::Node;
use s2_particle_sim::world::{Empty, FlatGround, Hit, Ray};
use s2_particle_sim::{Attribute, ControlPoint, Sim, World};

/// Flat ground that keeps the lines it was asked.
#[derive(Debug, Default)]
struct Asked(Mutex<Vec<Ray>>);

impl World for Asked {
    fn trace(&self, ray: &Ray) -> Option<Hit> {
        self.0.lock().ok()?.push(*ray);
        FlatGround::default().trace(ray)
    }
}

impl Asked {
    fn take(&self) -> Vec<Ray> {
        self.0.lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default()
    }
}

/// Particles with radius 4 that go from (2, 0, 4) to the place 2 along x and 4 down with the first step.
fn members(count: f64, fields: Vec<(&str, Node)>) -> Vec<(&'static str, Node)> {
    let to = |field: Attribute, v: [f64; 3]| class("C_INIT_InitVec", vec![("m_nOutputField", int(field.index() as i64)), ("m_InputValue", nums(&v))]);
    let new = vec![
        init(Attribute::LIFETIME, num(9.0)),
        init(Attribute::RADIUS, num(4.0)),
        to(Attribute::POSITION, [2.0, 0.0, 4.0]),
        to(Attribute::PREVIOUS_POSITION, [0.0, 0.0, 8.0]),
    ];
    vec![
        ("m_Emitters", arr(vec![burst(count)])),
        ("m_Initializers", arr(new)),
        ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![])])),
        ("m_Constraints", arr(vec![class("C_OP_WorldTraceConstraint", fields)])),
    ]
}

/// One of them after that step.
fn falling(world: Arc<dyn World>, fields: Vec<(&str, Node)>) -> Sim {
    let mut sim = sim(&effect(members(1.0, fields)), 1);
    sim.set_world(world);
    sim.set_point(0, ControlPoint::at([0.0, 0.0, 20.0]));
    sim.step(0.05);
    sim
}

fn at(sim: &Sim) -> ([f32; 3], [f32; 3]) {
    let p = sim.particles();
    (p.vector(Attribute::POSITION, 0), p.vector(Attribute::PREVIOUS_POSITION, 0))
}

fn ground() -> Arc<dyn World> {
    Arc::new(FlatGround::default())
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} is not {b:?}");
}

const AROUND: &str = "COLLISION_MODE_PER_FRAME_PLANESET";

// 20 long is the step's square, 2 what the radius adds: the line ends 4 + 4 / sqrt(5) lower.
const PART: f32 = 4.0 / (4.0 + 1.788_854_4);

// EED37
#[test]
fn a_particle_stops_at_the_ground() {
    let world = Arc::new(Asked::default());
    let (place, previous) = at(&falling(Arc::clone(&world) as Arc<dyn World>, vec![("m_nIgnoreCP", int(2))]));
    close(place, [2.0 + 2.0 * PART, 0.0, 4.0 - 4.0 * PART]);
    assert_eq!(previous, [2.0, 0.0, 4.0]);
    // It looks again after each move until nothing is moved.
    let rays = world.take();
    close(rays[0].start, [2.0, 0.0, 4.0]);
    close(rays[0].end, [4.0 + 0.894_427_2, 0.0, -1.788_854_4]);
    assert_eq!((rays[0].mask, rays[0].ignore), (0xC_3001, Some(2)));
    // Nothing to meet leaves it alone, and so does a mode that is off.
    assert_eq!(at(&falling(Arc::new(Empty), vec![])).0, [4.0, 0.0, 0.0]);
    assert_eq!(at(&falling(ground(), vec![("m_nCollisionMode", s("COLLISION_MODE_DISABLED"))])).0, [4.0, 0.0, 0.0]);
}

// FFFB0 to 1003B0
#[test]
fn a_bounce_is_a_length_unless_it_decays_and_a_slide_keeps_the_flat_part() {
    let inside = 1.0 - PART;
    let (x, z) = (2.0 + 2.0 * PART, 4.0 - 4.0 * PART);
    let up = [0.447_213_6, 0.0, 0.894_427_2];
    let check = |fields, way: [f32; 3]| {
        let (place, previous) = at(&falling(ground(), fields));
        close(place, [x + inside * way[0], 0.0, z + inside * way[2]]);
        close(previous, [place[0] - way[0], 0.0, place[2] - way[2]]);
    };
    check(vec![("m_flBounceAmount", num(3.0))], up.map(|c| c * 3.0));
    check(vec![("m_flBounceAmount", num(0.5)), ("m_bDecayBounce", yes())], [1.0, 0.0, 2.0]);
    check(vec![("m_flSlideAmount", num(0.5))], [1.0, 0.0, 0.0]);
}

#[test]
fn contact_kills_and_sticks() {
    let life = |sim: &Sim| sim.particles().float(Attribute::LIFETIME, 0);
    let dead = falling(ground(), vec![("m_bKillonContact", yes())]);
    assert_eq!((life(&dead), at(&dead).0), (0.0, at(&dead).1));
    // The step is 4.47 long: 89.4 a second.
    assert_eq!(life(&falling(ground(), vec![("m_flMinSpeed", num(80.0))])), 9.0);
    assert_eq!(life(&falling(ground(), vec![("m_flMinSpeed", num(100.0))])), 0.0);
    let mut stuck = falling(ground(), vec![("m_nStickOnCollisionField", int(17)), ("m_bSetNormal", yes())]);
    let (place, _) = at(&stuck);
    assert_eq!(vector(&stuck, 17), place);
    assert_eq!(vector(&stuck, 21), [0.0, 0.0, 1.0]);
    stuck.step(0.05);
    assert_eq!(at(&stuck), (place, place));
}

fn vector(sim: &Sim, attribute: i64) -> [f32; 3] {
    Attribute::new(attribute).map_or([f32::NAN; 3], |a| sim.particles().vector(a, 0))
}

// ED7E0: 26 lines around the point, and one for the particle since it is fast.
#[test]
fn planes_around_a_point_stand_for_the_world() {
    let world = Arc::new(Asked::default());
    let shared = || Arc::clone(&world) as Arc<dyn World>;
    let mode = |confirm: f64| vec![("m_nCollisionMode", s(AROUND)), ("m_flCollisionConfirmationSpeed", num(confirm))];
    let slow = at(&falling(shared(), mode(1e6)));
    close(slow.0, [2.0 + 2.0 * PART, 0.0, 4.0 - 4.0 * PART]);
    let rays = world.take();
    assert_eq!(rays.len(), 26);
    assert_eq!((rays[0].start, rays[0].end), ([0.0, 0.0, 20.0], [-1000.0, -1000.0, -980.0]));
    // Its line starts the radius earlier, but its part is taken of the step alone.
    let part = (4.0 + 1.788_854_4) / (4.0 + 2.0 * 1.788_854_4);
    close(at(&falling(shared(), mode(24.0))).0, [2.0 + 2.0 * part, 0.0, 4.0 - 4.0 * part]);
    assert!(world.take().len() > 26);
    // One line down is enough for flat ground too.
    let down = at(&falling(shared(), vec![("m_nCollisionMode", s("COLLISION_MODE_INITIAL_TRACE_DOWN")), ("m_flCollisionConfirmationSpeed", num(1e6))]));
    assert_eq!((down, world.take().len()), (slow, 1));
}

// ED7E0: a line that meets nothing leaves no plane at its end, 1000 away.
#[test]
fn planes_are_only_where_something_was_met() {
    for mode in [AROUND, "COLLISION_MODE_INITIAL_TRACE_DOWN"] {
        let mut sim = sim(&effect(members(1.0, vec![("m_nCollisionMode", s(mode)), ("m_flCollisionConfirmationSpeed", num(1e6))])), 1);
        sim.set_world(Arc::new(Empty));
        sim.set_point(0, ControlPoint::at([0.0, 0.0, 1002.0]));
        sim.step(0.05);
        assert_eq!(at(&sim).0, [4.0, 0.0, 0.0], "{mode}");
    }
}

// ED7E0: a point has to go as far as the tolerance, of which the engine takes the square.
#[test]
fn planes_are_looked_for_again_when_the_point_has_moved() {
    let world = Arc::new(Asked::default());
    let fields = vec![
        ("m_nCollisionMode", s(AROUND)),
        ("m_flCollisionConfirmationSpeed", num(1e6)),
        ("m_flRetestRate", num(-1.0)),
        ("m_flCpMovementTolerance", num(5.0)),
    ];
    let mut sim = falling(Arc::clone(&world) as Arc<dyn World>, fields);
    assert_eq!(world.take().len(), 26);
    let lines = [23.0, 24.5, 26.0].map(|z| {
        sim.set_point(0, ControlPoint::at([0.0, 0.0, z]));
        sim.step(0.05);
        world.take().len()
    });
    assert_eq!(lines, [0, 0, 26]);
}

// FFE7A
#[test]
fn only_so_many_of_four_ask_for_a_line_of_their_own() {
    let lines = |most: Option<f64>| {
        let world = Arc::new(Asked::default());
        // A bounce has the constraint look once.
        let mut fields = vec![("m_nCollisionMode", s(AROUND)), ("m_flCollisionConfirmationSpeed", num(24.0)), ("m_flBounceAmount", num(3.0))];
        fields.extend(most.map(|n| ("m_nMaxTracesPerFrame", num(n))));
        let mut sim = sim(&effect(members(8.0, fields)), 1);
        sim.set_world(Arc::clone(&world) as Arc<dyn World>);
        sim.set_point(0, ControlPoint::at([0.0, 0.0, 20.0]));
        sim.step(0.05);
        world.take().len() - 26
    };
    assert_eq!([Some(-1.0), Some(2.0), Some(0.0)].map(lines), [8, 4, 0]);
}

// FE8CE: they are told before the next constraint.
#[test]
fn a_child_sees_the_contact_itself() {
    let event = "PARTICLE_EVENT_TYPE_MASK_COLLISION";
    let answers = vec![("m_nParticlesToEmit", num(1.0)), ("m_flInitFromKilledParentParticles", num(1.0)), ("m_nEventType", s(event))];
    let copy = class("C_INIT_InitFromParentKilled", vec![("m_nAttributeToCopy", int(0)), ("m_nEventType", s(event))]);
    let child = effect(vec![("m_Emitters", arr(vec![class("C_OP_InstantaneousEmitter", answers)])), ("m_Initializers", arr(vec![copy]))]);
    let mut root = members(1.0, vec![]);
    // Lifts what is at the ground.
    let higher = class("C_OP_PlanarConstraint", vec![("m_PointOnPlane", nums(&[0.0, 0.0, 30.0])), ("m_PlaneNormal", nums(&[0.0, 0.0, 1.0]))]);
    root.pop();
    root.push(("m_Constraints", arr(vec![class("C_OP_WorldTraceConstraint", vec![]), higher])));
    root.push(("m_Children", arr(vec![obj(vec![("m_ChildRef", res("a"))])])));
    let mut sim = play(&vec![("root", effect(root)), ("a", child)]);
    sim.set_point(0, ControlPoint::at([0.0, 0.0, 20.0]));
    sim.step(0.05);
    let [parent, child] = [0, 1].map(|k| sim.systems()[k].particles().vector(Attribute::POSITION, 0));
    close(child, [2.0 + 2.0 * PART, 0.0, 4.0 - 4.0 * PART]);
    assert!(parent[2] > 9.0, "{parent:?}");
}

// 36FE0. A block of four with places left over does not tell of those.
#[test]
fn children_answer_what_a_contact_does() {
    let told = |event: &str, fields: Vec<(&'static str, Node)>| {
        let answers = vec![("m_nParticlesToEmit", num(1.0)), ("m_flInitFromKilledParentParticles", num(1.0)), ("m_nEventType", s(event))];
        let child = effect(vec![("m_Emitters", arr(vec![class("C_OP_InstantaneousEmitter", answers)]))]);
        let below = arr(vec![obj(vec![("m_ChildRef", res("a"))])]);
        let root = members(5.0, fields).into_iter().chain([("m_Children", below)]).collect();
        let mut sim = play(&vec![("root", effect(root)), ("a", child)]);
        [0; 3].map(|_| {
            sim.step(0.05);
            sim.systems()[1].count()
        })
    };
    let bounce = || vec![("m_flBounceAmount", num(3.0))];
    let kill = || [bounce(), vec![("m_bKillonContact", yes()), ("m_bKillonContactBounce", yes())]].concat();
    assert_eq!(told("PARTICLE_EVENT_TYPE_MASK_COLLISION", bounce())[0], 5);
    assert_eq!(told("PARTICLE_EVENT_TYPE_MASK_COLLISION", kill()), [0; 3]);
    assert_eq!(told("PARTICLE_EVENT_TYPE_MASK_KILLED_ON_COLLISION", kill())[0], 5);
    // Lying on the ground it is met again and again, but only the first time counts.
    assert_eq!(told("PARTICLE_EVENT_TYPE_MASK_FIRST_COLLISION", vec![]), [5; 3]);
    assert_eq!(told("PARTICLE_EVENT_TYPE_MASK_COLLISION_STOPPED", vec![]), [0; 3]);
    assert_eq!(told("PARTICLE_EVENT_TYPE_MASK_COLLISION_STOPPED", vec![("m_nStickOnCollisionField", int(17))]), [5; 3]);
}
