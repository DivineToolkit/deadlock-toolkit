//! An effect with children: which there are, when each runs, and what they know of each other.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::{Effect, EffectLimits, Options, Sim, SimError};

const STEP: f32 = 0.0625;
const PLAY: Stop = Stop { infinite_only: false, remove_all: false, wake_on_stop: false, play_endcap: true };
const KILLED: &str = "PARTICLE_EVENT_TYPE_MASK_KILLED";
const SPAWNED: &str = "PARTICLE_EVENT_TYPE_MASK_SPAWNED";
const CULLED: &str = "PARTICLE_EVENT_TYPE_MASK_CULLED_ON_SPAWN";

fn child(name: &str, mut fields: Vec<(&str, Node)>) -> Node {
    fields.insert(0, ("m_ChildRef", res(name)));
    obj(fields)
}

fn children(names: &[&str]) -> (&'static str, Node) {
    ("m_Children", arr(names.iter().map(|n| child(n, vec![])).collect()))
}

fn emitters(list: Vec<Node>) -> (&'static str, Node) {
    ("m_Emitters", arr(list))
}

fn stream(rate: f64, mut fields: Vec<(&str, Node)>) -> Node {
    fields.push(("m_flEmitRate", num(rate)));
    class("C_OP_ContinuousEmitter", fields)
}

fn lasting(emitter: Node) -> ParticleFile {
    effect(vec![("m_flConstantLifespan", num(100.0)), emitters(vec![emitter])])
}

fn counts(sim: &Sim) -> Vec<usize> {
    sim.systems().iter().map(|s| s.count()).collect()
}

fn after(sim: &mut Sim, frames: usize) -> Vec<usize> {
    (0..frames).for_each(|_| _ = sim.step(STEP));
    counts(sim)
}

fn names(effect: &Effect) -> Vec<&str> {
    effect.systems().iter().map(|s| s.name.as_str()).collect()
}

// 38B80, ACA90
#[test]
fn every_entry_moves_the_seed_on() {
    let seeds = |version: i64| {
        let list = arr(vec![child("a", vec![]), child("b", vec![("m_bDisableChild", yes())]), child("a", vec![])]);
        let root = file(class("CParticleSystemDefinition", vec![("m_nBehaviorVersion", int(version)), ("m_Children", list)]));
        let sim = play(&vec![("root", root), ("a", effect(vec![children(&["b"])])), ("b", effect(vec![]))]);
        sim.systems().iter().map(|s| s.random().seed()).collect::<Vec<_>>()
    };
    // The effect's own is drawn last, after those of its children.
    assert_eq!(seeds(12), [358, 358, 358, 487, 487]);
    // An older file keeps the disabled one, which plays as little.
    assert_eq!(seeds(4), [487, 358, 358, 616, 616]);
}

// 28D7A0
#[test]
fn a_group_to_be_triggered_sleeps_under_a_parent_that_waits() {
    let trigger = class("C_OP_RepeatedTriggerChildGroup", vec![("m_nChildGroupID", int(3)), ("m_flClusterRefireTime", num(100.0))]);
    let a = effect(vec![children(&["b", "c"]), ("m_PreEmissionOperators", arr(vec![trigger]))]);
    let burst = || emitters(vec![class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(2.0))])]);
    let b = effect(vec![("m_nGroupID", int(3)), ("m_flConstantLifespan", num(100.0)), burst()]);
    let c = effect(vec![("m_nGroupID", int(4)), ("m_flConstantLifespan", num(100.0)), burst()]);
    let root = effect(vec![("m_Children", arr(vec![child("a", vec![("m_flDelay", num(0.25))])]))]);
    let mut sim = play(&vec![("root", root), ("a", a), ("b", b), ("c", c)]);
    let clocks = |s: &Sim| s.systems()[2..].iter().map(|s| s.time().current).collect::<Vec<_>>();
    assert_eq!(clocks(&sim), [f32::MIN, 0.0]);
    after(&mut sim, 1);
    assert_eq!(clocks(&sim)[0], f32::MIN);
    assert_eq!(after(&mut sim, 7), [0, 0, 2, 2]);
}

#[test]
fn unseeded_systems_draw_apart() {
    let files = vec![("root", effect(vec![children(&["a", "a"])])), ("a", effect(vec![]))];
    let sim = play_with(&files, Options::unseeded(7));
    let mut seeds: Vec<_> = sim.systems().iter().map(|s| s.random().seed() & 0xFFF).collect();
    seeds.sort_unstable();
    seeds.dedup();
    assert_eq!(seeds.len(), 3);
}

// 39693
#[test]
fn a_child_starts_drawing_further_on() {
    let small = effect(vec![("m_nMaxParticles", int(10)), emitters(vec![burst(1.0)])]);
    let alone = sim(&small, 1).random().queries();
    let all = play(&vec![("root", effect(vec![children(&["a", "a", "a"])])), ("a", small)]);
    let more: Vec<_> = all.systems()[1..].iter().map(|s| s.random().queries() - alone).collect();
    assert_eq!(more, [10, 20, 30]);
}

// 474F0
#[test]
fn a_delay_is_waited_for_and_the_frame_that_ends_it_is_lost() {
    let list = arr(vec![child("a", vec![("m_flDelay", num(0.1))]), child("a", vec![])]);
    let mut sim = play(&vec![("root", effect(vec![("m_Children", list)])), ("a", lasting(burst(2.0)))]);
    let times = |sim: &Sim| sim.systems().iter().map(|s| s.time().current).collect::<Vec<_>>();
    assert_eq!(times(&sim), [0.0, -0.1, 0.0]);
    assert_eq!(after(&mut sim, 1), [0, 0, 2]);
    assert_eq!(after(&mut sim, 1), [0, 0, 2]);
    assert_eq!(times(&sim), [0.125, -0.1 + STEP + STEP, 0.125]);
    assert_eq!(after(&mut sim, 1), [0, 2, 2]);
}

// 4C590, 4C510
#[test]
fn a_child_for_the_endcap_waits_for_a_stop_that_plays_it() {
    let list = || arr(vec![child("end", vec![("m_bEndCap", yes()), ("m_flDelay", num(1.0))]), child("a", vec![])]);
    let short = || effect(vec![("m_flConstantLifespan", num(0.1)), emitters(vec![burst(3.0)]), ("m_Operators", arr(vec![decay()]))]);
    let start = || play(&vec![("root", effect(vec![("m_Children", list())])), ("end", short()), ("a", short())]);
    let mut sim = start();
    assert_eq!(after(&mut sim, 1), [0, 0, 3]);
    assert_eq!(sim.systems()[1].time().current, f32::MIN);
    sim.stop(PLAY);
    assert_eq!(after(&mut sim, 1), [0, 3, 0]);
    let end = sim.systems()[1].time();
    assert_eq!((end.current, end.in_endcap, sim.is_finished()), (STEP, true, false));
    assert_eq!(after(&mut sim, 1), [0, 0, 0]);
    assert!(sim.is_finished());

    let mut sim = start();
    after(&mut sim, 1);
    sim.stop(Stop::default());
    assert_eq!(after(&mut sim, 1), [0, 0, 0]);
    assert!(sim.is_finished());
}

#[test]
fn a_stop_reaches_every_child_and_counts_from_its_own_time() {
    let list = arr(vec![child("a", vec![("m_flDelay", num(0.0625))])]);
    let mut sim = play(&vec![("root", effect(vec![("m_Children", list)])), ("a", lasting(stream(16.0, vec![])))]);
    // The first frame ends the delay at exactly 0, so the second is the first that emits.
    assert_eq!(after(&mut sim, 4), [0, 3]);
    sim.stop(PLAY);
    assert_eq!(after(&mut sim, 4), [0, 3]);
    let times = sim.systems().iter().map(|s| (s.time().in_endcap, s.time().endcap_start)).collect::<Vec<_>>();
    assert_eq!(times, [(true, 0.25), (true, 0.1875)]);
    assert!(!sim.is_finished());
    sim.stop_now(Stop { remove_all: true, ..Stop::default() });
    assert!(sim.is_finished());
}

// 3FCB0
#[test]
fn a_restart_plays_the_children_again_without_their_delays() {
    let list = arr(vec![child("a", vec![("m_flDelay", num(1.0))]), child("end", vec![("m_bEndCap", yes())])]);
    let mut sim = play(&vec![("root", effect(vec![("m_Children", list)])), ("a", lasting(burst(1.0))), ("end", lasting(burst(1.0)))]);
    sim.stop(PLAY);
    assert_eq!(after(&mut sim, 2), [0, 0, 1]);
    sim.restart();
    assert_eq!(sim.systems().iter().map(|s| s.time().current).collect::<Vec<_>>(), [0.0, 0.0, f32::MIN]);
    assert_eq!(after(&mut sim, 1), [0, 1, 0]);
    sim.stop(PLAY);
    assert_eq!(after(&mut sim, 1), [0, 1, 1]);
}

// 4C430
#[test]
fn an_effect_goes_on_while_a_child_does() {
    let list = arr(vec![child("a", vec![("m_flDelay", num(0.25))])]);
    let short = effect(vec![("m_flConstantLifespan", num(0.1)), emitters(vec![burst(1.0)]), ("m_Operators", arr(vec![decay()]))]);
    let mut sim = play(&vec![("root", effect(vec![("m_Children", list)])), ("a", short)]);
    let frames = (1..100).find(|_| {
        sim.step(STEP);
        sim.is_finished()
    });
    // Four to the end of the delay, one with the particle, and one that kills it.
    assert_eq!(frames, Some(6));
}

// 360E0
#[test]
fn a_control_point_reaches_all_that_is_below() {
    let list = arr(vec![child("a", vec![]), child("b", vec![("m_flDelay", num(1.0))])]);
    let files = vec![("root", effect(vec![("m_Children", list)])), ("a", effect(vec![children(&["b"])])), ("b", effect(vec![]))];
    let mut sim = play(&files);
    sim.set_point(1, ControlPoint::at([1.0, 2.0, 3.0]));
    after(&mut sim, 2);
    sim.set_point(1, ControlPoint::at([4.0, 5.0, 6.0]));
    for s in sim.systems() {
        let p = s.points();
        assert_eq!((p.get(1).position, p.previous(1).position), ([4.0, 5.0, 6.0], [1.0, 2.0, 3.0]));
        assert_eq!(p.changed(1), s.time().current);
    }
}

#[test]
fn a_point_can_be_moved_without_turning_it() {
    let mut sim = play(&vec![("root", effect(vec![children(&["a"])])), ("a", effect(vec![]))]);
    let turned = ControlPoint { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], ..ControlPoint::default() };
    sim.set_point(1, turned);
    assert!(sim.place_point(1, [4.0, 5.0, 6.0]) && !sim.place_point(64, [0.0; 3]));
    for s in sim.systems() {
        assert_eq!(s.points().get(1), ControlPoint { position: [4.0, 5.0, 6.0], ..turned });
    }
}

/// Moves point 5 of what the file says, to the time.
struct Moves(i64);

impl Operator for Moves {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let to = [cx.time.current, cx.parent().map_or(-1.0, |p| p.time().current), 1.0];
        match self.0 {
            0 => cx.place_point(5, to),
            1 => cx.place_point_above(false, 5, to),
            2 => cx.place_point_above(true, 5, to),
            _ => cx.place_child_point(1, 5, to),
        };
    }
}

static MOVES: ClassDef = ClassDef {
    name: "C_OP_SetSingleControlPointPosition",
    list: List::PreEmission,
    engine: &[],
    notes: &[],
    build: |b| {
        let to = b.int("m_nCP1")?;
        Ok(Built::operator(Moves(to.into())))
    },
};

#[test]
fn a_function_can_move_the_points_of_the_others() {
    let moved = |target: i64| {
        let mover = |n| effect(vec![("m_PreEmissionOperators", arr(vec![class(MOVES.name, vec![("m_nCP1", int(target))])])), children(n)]);
        let plain = |n| effect(vec![children(n)]);
        // root > (side, mid > (own > below, next))
        let files = vec![
            ("root", plain(&["side", "mid"])),
            ("mid", plain(&["own", "next"])),
            ("own", mover(&["below", "below"])),
            ("side", effect(vec![])),
            ("next", effect(vec![])),
            ("below", effect(vec![])),
        ];
        let mut sim = play_class(&files, &MOVES, Options::seeded(1));
        after(&mut sim, 2);
        sim.systems().iter().map(|s| s.points().get(5).position).collect::<Vec<_>>()
    };
    // The parent has run the frame already.
    let (to, no) = ([0.125, 0.125, 1.0], [0.0; 3]);
    // root, side, mid, own, below, below, next
    assert_eq!(moved(0), [no, no, no, to, to, to, no]);
    assert_eq!(moved(1), [no, no, to, to, to, to, to]);
    assert_eq!(moved(2), [to; 7]);
    assert_eq!(moved(3), [no, no, no, no, no, to, no]);
}

fn answering(events: &str, count: f64, each: f64) -> Node {
    let fields = vec![("m_nParticlesToEmit", num(count)), ("m_flInitFromKilledParentParticles", num(each)), ("m_nEventType", s(events))];
    class("C_OP_InstantaneousEmitter", fields)
}

fn parent(lifespan: f64) -> ParticleFile {
    let members = vec![("m_flConstantLifespan", num(lifespan)), emitters(vec![burst(4.0)]), ("m_Operators", arr(vec![decay()]))];
    effect(members.into_iter().chain([children(&["a"])]).collect())
}

// 44500, 1043A0
#[test]
fn a_burst_answers_what_happens_to_the_parents_particles() {
    let run = |lifespan, events| {
        let mut sim = play(&vec![("root", parent(lifespan)), ("a", lasting(answering(events, 3.5, 1.5)))]);
        [after(&mut sim, 1), after(&mut sim, 1), after(&mut sim, 2)]
    };
    // Four events, each 3 (whole) times 1.5.
    assert_eq!(run(0.1, KILLED), [[4, 0], [0, 18], [0, 18]]);
    assert_eq!(run(0.1, SPAWNED), [[4, 18], [0, 18], [0, 18]]);
    assert_eq!(run(0.1, CULLED), [[4, 0], [0, 0], [0, 0]]);
    // Born dead: the operator that kills them tells of it too.
    assert_eq!(run(0.0, CULLED), [[0, 18], [0, 18], [0, 18]]);
    assert_eq!(run(0.0, SPAWNED), [[0, 0], [0, 0], [0, 0]]);
    assert_eq!(run(0.0, KILLED), [[0, 18], [0, 18], [0, 18]]);
}

#[test]
fn an_event_is_answered_even_before_the_delay_is_over() {
    let list = arr(vec![child("a", vec![("m_flDelay", num(9.0))])]);
    let mut root = vec![("m_flConstantLifespan", num(0.1)), emitters(vec![burst(4.0)]), ("m_Operators", arr(vec![decay()]))];
    root.push(("m_Children", list));
    let mut sim = play(&vec![("root", effect(root)), ("a", lasting(answering(KILLED, 1.0, 1.0)))]);
    after(&mut sim, 2);
    let a = sim.systems()[1];
    // The parent steps first, so the child's clock is a frame behind.
    assert_eq!(a.floats(Attribute::CREATION_TIME), [STEP - 9.0; 4]);
}

// 105A50
#[test]
fn a_stream_answers_with_one_particle_for_each() {
    let fields = |v: Vec<(&'static str, Node)>| v.into_iter().chain([("m_bInitFromKilledParentParticles", yes()), ("m_nEventType", s(KILLED))]).collect();
    let run = |v| after(&mut play(&vec![("root", parent(0.1)), ("a", lasting(stream(0.5, fields(v))))]), 4)[1];
    assert_eq!(run(vec![]), 4);
    assert_eq!(run(vec![("m_nLimitPerUpdate", int(3))]), 3);
    assert_eq!(run(vec![("m_flStartTime", num(1.0))]), 0);
}

// 107890, 1043A0
#[test]
fn emitters_count_the_parents_particles() {
    let with = |a: Node| {
        let root = effect(vec![("m_flConstantLifespan", num(100.0)), emitters(vec![burst(4.0)]), children(&["a"])]);
        after(&mut play(&vec![("root", root), ("a", lasting(a))]), 1)[1]
    };
    assert_eq!(with(stream(16.0, vec![("m_flScalePerParentParticle", num(0.5))])), 2);
    assert_eq!(with(class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.5)), ("m_flParentParticleScale", num(0.5))])), 3);
    assert_eq!(with(class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(5.0))])), 5);
}

/// Keeps the parent's particle each was emitted for; like the engine's class only when it gets them together.
struct Keeps;

impl Initializer for Keeps {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: Attribute::PARENT_ID.set() | Attribute::PARENT_INDEX.set(), parent_ids: true, ..Access::default() }
    }

    fn only_for_events(&self) -> bool {
        true
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        for (n, i) in new.enumerate() {
            let from = cx.event()[n];
            let id = cx.parent().map_or(0, |p| p.particles().int(Attribute::ID, from));
            cx.particles.set(Attribute::PARENT_ID, i, Cell::Int(id));
            cx.particles.set(Attribute::PARENT_INDEX, i, Cell::Int(from as i32));
        }
    }
}

static KEEPS: ClassDef =
    ClassDef { name: "C_INIT_InitFromParentKilled", list: List::Initializers, engine: &[], notes: &[], build: |_| Ok(Built::initializer(Keeps)) };

// 3712C, 3C5E7
#[test]
fn children_find_the_parents_particles_after_a_removal() {
    let root = effect(vec![
        emitters(vec![burst(4.0)]),
        ("m_Initializers", arr(vec![init(Attribute::LIFETIME, uniform(0.05, 0.3))])),
        ("m_Operators", arr(vec![decay()])),
        children(&["a"]),
    ]);
    let keeps = effect(vec![
        ("m_flConstantLifespan", num(100.0)),
        emitters(vec![answering(SPAWNED, 1.0, 1.0)]),
        ("m_Initializers", arr(vec![class(KEEPS.name, vec![])])),
    ]);
    let mut sim = play_class(&vec![("root", root), ("a", keeps)], &KEEPS, Options::unseeded(1));
    let mut moved = false;
    for _ in 0..8 {
        sim.step(0.03125);
        let [root, a] = sim.systems()[..] else { panic!() };
        let alive = ids(root);
        for i in 0..4 {
            let (id, at) = (a.particles().int(Attribute::PARENT_ID, i), a.particles().int(Attribute::PARENT_INDEX, i));
            if id == PARENT_GONE {
                continue;
            }
            assert_eq!(alive[at as usize], id);
            moved |= at != i as i32;
        }
        let gone = (0..4).filter(|i| a.particles().int(Attribute::PARENT_ID, *i) == PARENT_GONE).count();
        assert_eq!(gone, 4 - alive.len());
    }
    assert!(moved, "no particle took another's place");
}

#[test]
fn what_is_not_there_is_named() {
    let files = vec![("root", effect(vec![children(&["a", "gone"])])), ("a", effect(vec![children(&["gone"])]))];
    let e = load_effect(&files, EffectLimits::default()).unwrap();
    assert_eq!((names(&e), e.missing()), (vec!["root", "a"], &["gone".to_owned()][..]));
    assert!(!e.is_exact());
    assert!(matches!(load_effect(&vec![], EffectLimits::default()), Err(SimError::NoFile(n)) if n == "root"));
}

#[test]
fn a_child_that_cannot_be_read_is_named_as_missing() {
    let bad = || effect(vec![("m_nMaxParticles", s("many"))]);
    let files = vec![("root", effect(vec![children(&["bad", "a", "bad"])])), ("a", effect(vec![])), ("bad", bad())];
    let e = load_effect(&files, EffectLimits::default()).unwrap();
    assert_eq!((names(&e), e.missing()), (vec!["root", "a"], &["bad".to_owned()][..]));
    assert!(load_effect(&vec![("root", bad())], EffectLimits::default()).is_err());
}

#[test]
fn an_effect_without_end_is_refused() {
    let files = vec![("root", effect(vec![children(&["root"])]))];
    assert!(matches!(load_effect(&files, EffectLimits::default()), Err(SimError::TooDeep(32))));
    let files = vec![("root", effect(vec![children(&["root", "root"])]))];
    let mut limits = EffectLimits::default();
    (limits.max_systems, limits.max_depth) = (20, 1000);
    assert!(matches!(load_effect(&files, limits), Err(SimError::TooManySystems(20))));
}

// 38B80
#[test]
fn another_file_can_take_a_systems_place() {
    let resolved = |fields: Vec<(&str, Node)>| {
        let files = vec![("root", effect(vec![children(&["a"])])), ("a", effect(fields)), ("b", effect(vec![])), ("c", effect(vec![]))];
        let e = load_effect(&files, EffectLimits::default()).unwrap();
        e.systems()[1].name.clone()
    };
    assert_eq!(resolved(vec![]), "a");
    assert_eq!(resolved(vec![("m_hReferenceReplacement", res("b"))]), "b");
    assert_eq!(resolved(vec![("m_hFallback", res("c"))]), "c");
    assert_eq!(resolved(vec![("m_hFallback", res("c")), ("m_nFallbackMaxCount", int(4))]), "a");
}

#[test]
fn a_copy_runs_on_as_the_original() {
    let mut sim = play(&vec![("root", parent(0.1)), ("a", lasting(answering(KILLED, 2.0, 1.0)))]);
    after(&mut sim, 1);
    let mut copy = sim.clone();
    assert_eq!(after(&mut sim, 3), after(&mut copy, 3));
    assert_eq!(counts(&copy), [0, 8]);
}

/// Does to its first child what the file says, at these frames.
struct Handles;

impl Operator for Handles {
    type State = i32;

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, frame: &mut i32, cx: &mut StepCx, _: f32) {
        // The first frame runs it twice.
        match *frame {
            2 => cx.put_child_to_sleep(0),
            4 => {
                cx.wake_child(0);
                cx.restart_child(0);
            }
            6 => cx.restart_child(0),
            7 => cx.stop_child(0, Stop { remove_all: true, ..Stop::default() }),
            _ => {}
        }
        *frame += 1;
    }
}

static HANDLES: ClassDef = ClassDef { build: |_| Ok(Built::operator(Handles)), ..MOVES };

// 28AB70, 3FCF0
#[test]
fn a_function_can_let_a_child_sleep_wake_and_begin_anew() {
    let root = effect(vec![("m_PreEmissionOperators", arr(vec![class(HANDLES.name, vec![])])), children(&["a"])]);
    let mut sim = play_class(&vec![("root", root), ("a", lasting(burst(2.0)))], &HANDLES, Options::seeded(1));
    let mut now = || {
        sim.step(STEP);
        let a = sim.systems()[1];
        (a.count(), a.time().current, a.time().restarted)
    };
    assert_eq!(now(), (2, 0.0625, 0.0));
    // Asleep it keeps what it has.
    assert_eq!([now(), now()], [(2, f32::MIN, 0.0); 2]);
    assert_eq!([now(), now()], [(4, 0.0625, 0.0), (4, 0.125, 0.0)]);
    // Without sleep before it, the clock of its functions starts at its present time.
    assert_eq!(now(), (6, 0.1875, 0.125));
    assert_eq!(sim.systems()[1].floats(Attribute::CREATION_TIME), [0.0, 0.0, 0.0, 0.0, 0.125, 0.125]);
    sim.step(STEP);
    assert_eq!((sim.systems()[1].count(), sim.is_finished()), (0, true));
}

// 107890: from 64 a second to none over a quarter of one, and again when it begins anew in the middle of the effect.
#[test]
fn a_rate_counts_the_age_from_where_its_emitter_began_anew() {
    let rate = obj(vec![
        ("m_nType", s("PF_TYPE_COLLECTION_AGE")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(0.25)),
        ("m_flOutput0", num(64.0)),
        ("m_flOutput1", num(0.0)),
    ]);
    let root = effect(vec![("m_PreEmissionOperators", arr(vec![class(HANDLES.name, vec![])])), children(&["a"])]);
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", rate)]);
    let mut sim = play_class(&vec![("root", root), ("a", lasting(stream))], &HANDLES, Options::seeded(1));
    let born = [0; 6].map(|_| {
        let before = sim.systems()[1].count();
        sim.step(STEP);
        sim.systems()[1].count() - before
    });
    assert_eq!([born[0], born[5]], [3, 3]);
    assert_eq!(sim.systems()[1].time().restarted, 0.125);
}

/// Culls the parent's second particle in its second step.
struct Culls;

impl Operator for Culls {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        if cx.time.previous > 0.0 && cx.particles.len() == 4 {
            cx.raise(Events::CULLED, 1);
            cx.kill(1);
        }
    }
}

static CULLS: ClassDef = ClassDef { name: "C_OP_Cull", list: List::Operators, build: |_| Ok(Built::operator(Culls)), ..MOVES };

// 36FE0
#[test]
fn a_class_can_raise_an_event_of_its_own() {
    let root = effect(vec![
        ("m_flConstantLifespan", num(100.0)),
        emitters(vec![burst(4.0)]),
        ("m_Operators", arr(vec![class(CULLS.name, vec![])])),
        children(&["culled", "killed", "born"]),
    ]);
    let answer = |event| lasting(answering(event, 1.0, 1.0));
    let culled = answer("PARTICLE_EVENT_TYPE_MASK_KILLED_ON_CULL");
    let mut sim = play_class(&vec![("root", root), ("culled", culled), ("killed", answer(KILLED)), ("born", answer(SPAWNED))], &CULLS, Options::seeded(1));
    assert_eq!(after(&mut sim, 1), [4, 0, 0, 4]);
    assert_eq!(after(&mut sim, 2), [3, 1, 1, 4]);
}

// 20F080, 20F180
#[test]
fn only_the_first_of_the_functions_that_tell_of_an_edge_remembers_it() {
    let edge = |more: Vec<(&str, Node)>| {
        let mut m = vec![("m_flInput", num(1.0)), ("m_flRisingEdge", num(0.5)), ("m_flFallingEdge", num(-1.0))];
        m.extend(more);
        class("C_OP_SetUserEvent", m)
    };
    let second = |event| vec![("m_nRisingEventType", s(event))];
    let told = |functions: Vec<Node>| {
        let root = effect(vec![("m_flConstantLifespan", num(100.0)), emitters(vec![burst(3.0)]), ("m_Operators", arr(functions)), children(&["one", "two"])]);
        let answer = |event| lasting(answering(event, 1.0, 1.0));
        let files = vec![("root", root), ("one", answer("PARTICLE_EVENT_TYPE_MASK_USER_1")), ("two", answer("PARTICLE_EVENT_TYPE_MASK_USER_2"))];
        after(&mut play(&files), 4)
    };
    assert_eq!(told(vec![edge(vec![])]), [3, 3, 0]);
    assert_eq!(told(vec![edge(vec![]), edge(second("PARTICLE_EVENT_TYPE_MASK_USER_2"))]), [3, 3, 12]);
    let off = edge(vec![("m_bDisableOperator", yes())]);
    assert_eq!(told(vec![off, edge(second("PARTICLE_EVENT_TYPE_MASK_USER_2"))]), [3, 0, 3]);
}

// 283EE1
#[test]
fn a_random_place_in_the_world_is_there_before_the_first_step() {
    let place = |world| {
        let corner = || nums(&[1.0, 2.0, 3.0]);
        let mut m = vec![("m_vecCPMinPos", corner()), ("m_vecCPMaxPos", corner())];
        m.extend(world);
        let root = effect(vec![("m_PreEmissionOperators", arr(vec![class("C_OP_SetRandomControlPointPosition", m)])), children(&["a"])]);
        let sim = play(&vec![("root", root), ("a", effect(vec![]))]);
        sim.systems().iter().map(|s| s.points().get(1).position).collect::<Vec<_>>()
    };
    assert_eq!(place(Some(("m_bUseWorldLocation", yes()))), [[1.0, 2.0, 3.0]; 2]);
    assert_eq!(place(None), [[0.0; 3]; 2]);
}

// 281BF0
#[test]
fn the_points_set_for_children_name_the_child() {
    let grouped = |group| effect(vec![("m_nGroupID", int(group))]);
    let set = |class_name: &str, more: Vec<(&'static str, Node)>| {
        let mut m = vec![("m_nChildGroupID", int(4))];
        m.extend(more);
        class(class_name, m)
    };
    let points = |list: &'static str, function: Node| {
        let root = effect(vec![(list, arr(vec![function])), children(&["other", "a", "b"])]);
        let files = vec![("root", root), ("other", grouped(0)), ("a", grouped(4)), ("b", grouped(4))];
        let effect = load_effect(&files, EffectLimits::default()).unwrap();
        effect.child_points().iter().map(|p| (p.system, p.child, p.point)).collect::<Vec<_>>()
    };
    let all = set("C_OP_SetChildControlPoints", vec![("m_nFirstControlPoint", int(5)), ("m_nNumControlPoints", int(2))]);
    assert_eq!(points("m_Operators", all), [(0, 2, 5), (0, 3, 5), (0, 2, 6), (0, 3, 6)]);
    let first = set("C_OP_SetParentControlPointsToChildCP", vec![("m_nChildControlPoint", int(7))]);
    assert_eq!(points("m_PreEmissionOperators", first), [(0, 2, 7)]);
    let any = class("C_OP_ConnectParentParticleToNearest", vec![]);
    assert_eq!(points("m_Operators", any).iter().filter(|p| p.2 == 0).map(|p| p.1).collect::<Vec<_>>(), [1, 2, 3]);
}

#[test]
fn a_point_can_be_given_to_one_child_alone() {
    let mut sim =
        play(&vec![("root", effect(vec![children(&["a", "b"])])), ("a", effect(vec![children(&["below"])])), ("b", effect(vec![])), ("below", effect(vec![]))]);
    sim.step(STEP);
    let places = |sim: &mut Sim| -> Vec<_> {
        sim.step(STEP);
        sim.systems().iter().map(|s| s.points().get(1).position).collect()
    };
    let (at, below, all) = ([1.0, 2.0, 3.0], [4.0; 3], [5.0; 3]);
    assert!(sim.nested(1).unwrap().set_point(1, ControlPoint::at(at)));
    assert_eq!(places(&mut sim), [[0.0; 3], at, at, [0.0; 3]]);
    assert!(sim.nested(2).unwrap().place_point(1, below));
    assert_eq!(places(&mut sim), [[0.0; 3], at, below, [0.0; 3]]);
    // The system above gives it to all again.
    assert!(sim.nested(0).unwrap().set_point(1, ControlPoint::at(all)));
    assert_eq!(places(&mut sim), [all; 4]);
    assert!(sim.nested(4).is_none());
}
