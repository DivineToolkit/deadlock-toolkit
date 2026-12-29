//! What a system does and what an effect takes from outside: hand-made cases and every effect of the installed game.
//!
//! cargo test -p s2-particle-sim --release --test traits -- --ignored --nocapture

mod common;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::draw::{BlendMode, DrawList};
use s2_particle_sim::traits::{Amount, DrawKind, EmitKind, Shape, Traits};
use s2_particle_sim::{Attribute, Cell, ControlPoint, Effect, EffectLimits, Need, Options, Origin, PointKind, Program, Sim, State, Stop, Tables, POINTS};
use s2_testkit::{Corpus, Filter};

fn component(point: i64, number: i64) -> Node {
    obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(point)), ("m_nVectorComponent", int(number))])
}

fn sphere(point: i64) -> Node {
    class("C_INIT_CreateWithinSphereTransform", vec![("m_fRadiusMax", num(5.0)), ("m_TransformInput", obj(vec![("m_nControlPoint", int(point))]))])
}

fn place(point: i64, more: Vec<(&str, Node)>) -> Node {
    class("C_OP_SetSingleControlPointPosition", [("m_nCP1", int(point))].into_iter().chain(more).collect())
}

fn alone(members: Vec<(&str, Node)>) -> Effect {
    load_effect(&vec![("root", effect(members))], EffectLimits::default()).unwrap_or_else(|e| panic!("{e}"))
}

/// Point, whether it is open, which numbers.
fn needs(e: &Effect) -> Vec<(usize, bool, [bool; 3])> {
    e.needs().iter().map(|n| (n.point, n.is_open(), n.components())).collect()
}

#[test]
fn what_an_emitter_is_told_at_a_glance() {
    let sprites = class(
        "C_OP_RenderSprites",
        vec![
            ("m_nOutputBlendMode", s("PARTICLE_OUTPUT_BLEND_MODE_ADD")),
            ("m_vecTexturesInput", arr(vec![obj(vec![("m_hTexture", res("a.vtex"))]), obj(vec![("m_hTexture", res("a.vtex"))])])),
        ],
    );
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", uniform(10.0, 20.0)), ("m_flStartTime", num(0.5)), ("m_flOpStrength", num(2.0))]);
    let file = effect(vec![
        ("m_Emitters", arr(vec![burst(24.0), stream])),
        ("m_Initializers", arr(vec![init(Attribute::LIFETIME, uniform(0.1, 0.6)), sphere(0)])),
        ("m_Renderers", arr(vec![sprites, class("C_OP_RenderSound", vec![("m_bDisableOperator", yes())])])),
    ]);
    let t = Traits::read(&file).unwrap();
    assert_eq!(t.lifetime, Amount::Between(0.1, 0.6));
    assert_eq!(t.emits[0].kind, EmitKind::Burst { count: Amount::Fixed(24.0) });
    assert_eq!((t.emits[1].kind, t.emits[1].start), (EmitKind::Stream { rate: Amount::Between(20.0, 40.0), duration: Amount::Fixed(0.0) }, Amount::Fixed(0.5)));
    assert_eq!((t.shape(), t.is_endless(), t.moves(), t.is_helper(), t.complete), (Shape::Sphere, true, false, false, true));
    assert_eq!((t.draws.len(), t.draws[0].kind, t.draws[0].blend), (1, DrawKind::Sprites, Some(BlendMode::Add)));
    assert_eq!(t.draws[0].resources, ["a.vtex"]);
    assert!(t.born_with.contains(Attribute::LIFETIME) && t.changes.is_empty() && t.parent.is_empty() && t.models.is_empty());
    let moving = Traits::read(&effect(vec![("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![])]))])).unwrap();
    assert!(moving.moves() && moving.is_helper() && moving.shape() == Shape::Point);
}

#[test]
fn what_ties_an_emitter_to_its_surroundings() {
    let killed = class("C_OP_InstantaneousEmitter", vec![("m_flInitFromKilledParentParticles", num(2.0))]);
    let on_model = class("C_INIT_CreateOnModel", vec![("m_HitboxSetName", s("head")), ("m_bUseBones", yes())]);
    let up = class("C_OP_SetControlPointsToParticle", vec![("m_nFirstControlPoint", int(4)), ("m_nSetParent", s("PARTICLE_SET_PARENT_ROOT"))]);
    let file = effect(vec![
        ("m_nGroupID", int(3)),
        ("m_Emitters", arr(vec![burst(1.0), killed])),
        ("m_Initializers", arr(vec![class("C_INIT_CreateFromParentParticles", vec![]), on_model])),
        ("m_Operators", arr(vec![up])),
    ]);
    let t = Traits::read(&file).unwrap();
    assert_eq!(t.parent.iter().map(|p| p.to_string()).collect::<Vec<_>>(), ["m_Emitters[1]", "m_Initializers[0]"]);
    assert_eq!((t.group, t.emits[0].by_parent, t.emits[1].by_parent, t.shape()), (3, false, true, Shape::Model));
    assert_eq!((t.models[0].hitbox_set.as_str(), t.models[0].bones), ("head", true));
    assert_eq!((t.outward[0].points.as_slice(), t.outward[0].root), (&[4][..], true));
}

#[test]
fn a_snapshot_says_how_many_are_emitted() {
    let at = |point: i64, name: &str, more: Vec<(&str, Node)>| {
        let emitter = class(name, [vec![("m_nSnapshotControlPoint", int(point))], more].concat());
        let e = Traits::read(&effect(vec![("m_Emitters", arr(vec![emitter]))])).unwrap().emits.remove(0);
        (e.kind, e.by_parent)
    };
    let zero = Amount::Fixed(0.0);
    let burst_at = |point, more| at(point, "C_OP_InstantaneousEmitter", [vec![("m_nParticlesToEmit", num(1.0))], more].concat());
    let burst = |more| burst_at(6, more);
    assert_eq!(burst(vec![]), (EmitKind::Burst { count: Amount::Varies }, false));
    // It does not count for what the parent's particles bring about.
    let one = EmitKind::Burst { count: Amount::Fixed(1.0) };
    assert_eq!(burst(vec![("m_flInitFromKilledParentParticles", num(1.0))]), (one, true));
    assert_eq!(burst_at(-1, vec![]), (one, false));
    let stream = |more| at(6, "C_OP_ContinuousEmitter", [vec![("m_flEmitRate", num(9.0))], more].concat());
    assert_eq!(stream(vec![]), (EmitKind::Stream { rate: Amount::Varies, duration: zero }, false));
    assert_eq!(stream(vec![("m_bInitFromKilledParentParticles", yes())]), (EmitKind::Stream { rate: Amount::Fixed(9.0), duration: zero }, true));
    let kept = |point| at(point, "C_OP_MaintainEmitter", vec![("m_nParticlesToMaintain", num(9.0)), ("m_flScale", num(2.0))]).0;
    assert_eq!(kept(-1), EmitKind::Maintain { count: Amount::Fixed(18.0), duration: zero });
    assert_eq!(kept(0), EmitKind::Maintain { count: Amount::Varies, duration: zero });
}

#[test]
fn a_point_is_needed_until_it_is_surely_set() {
    let reads = || ("m_Initializers", arr(vec![init(Attribute::RADIUS, component(5, 0))]));
    let first = [true, false, false];
    assert_eq!(needs(&alone(vec![reads()])), [(5, true, first)]);
    let set = |more| ("m_PreEmissionOperators", arr(vec![place(5, more)]));
    // The function starts from point 0 itself.
    let from = needs(&alone(vec![set(vec![])]));
    assert_eq!(needs(&alone(vec![reads(), set(vec![])])), from);
    // One that waits, fades or ends leaves the first frames to the outside.
    for off in [("m_nOpEndCapState", s("PARTICLE_ENDCAP_ENDCAP_ON")), ("m_flOpStartFadeInTime", num(1.0)), ("m_flOpStrength", component(9, 0))] {
        let n = needs(&alone(vec![reads(), set(vec![off.clone()])]));
        assert!(n.contains(&(5, false, first)), "{}: {n:?}", off.0);
    }
    // It sets the position and leaves the axes to the outside.
    let e = alone(vec![set(vec![]), ("m_Initializers", arr(vec![sphere(5)]))]);
    let of: Vec<_> = e.needs().iter().filter(|n| n.point == 5).flat_map(|n| n.uses.iter().map(|u| (u.kind, u.also_set)).collect::<Vec<_>>()).collect();
    assert_eq!(of, [(PointKind::Orientation, true)]);
    // The values are numbers, and may be fixed.
    let e = alone(vec![reads(), ("m_Operators", arr(vec![class("C_OP_PositionLock", vec![])]))]);
    assert_eq!(e.needs().iter().map(Need::is_value).collect::<Vec<_>>(), [false, true]);
}

#[test]
fn a_child_needs_what_no_one_above_sets() {
    let steer = class("C_OP_SetChildControlPoints", vec![("m_nChildGroupID", int(1)), ("m_nFirstControlPoint", int(7)), ("m_nNumControlPoints", int(1))]);
    let child = |group: i64| effect(vec![("m_nGroupID", int(group)), ("m_Initializers", arr(vec![sphere(4), sphere(7), sphere(8)]))]);
    let root = effect(vec![
        ("m_PreEmissionOperators", arr(vec![place(4, vec![("m_bUseWorldLocation", yes())])])),
        ("m_Operators", arr(vec![steer])),
        ("m_Children", arr(vec![obj(vec![("m_ChildRef", res("in"))]), obj(vec![("m_ChildRef", res("out"))])])),
    ]);
    let e = load_effect(&vec![("root", root), ("in", child(1)), ("out", child(0))], EffectLimits::default()).unwrap();
    let all = e.needs();
    let of = |point: usize| -> Vec<(usize, bool)> { all.iter().filter(|n| n.point == point).flat_map(|n| &n.uses).map(|u| (u.system, u.also_set)).collect() };
    // The position of point 4 is set for all, its axes are not.
    assert_eq!((of(7), of(8)), (vec![(1, true), (2, false)], vec![(1, false), (2, false)]));
    let given = |group| e.given(0, group).iter().map(|g| (g.point, g.kind, g.for_children, g.surely)).collect::<Vec<_>>();
    assert_eq!(given(0), [(4, PointKind::Position, false, true)]);
    assert_eq!(given(1), [(4, PointKind::Position, false, true), (7, PointKind::Position, true, false)]);
    // Below a child of the group the point is there as well.
    assert_eq!(e.given(1, 0).iter().map(|g| (g.point, g.system)).collect::<Vec<_>>(), [(4, 0), (7, 0)]);
    assert_eq!(e.given(2, 0).len(), 1);
}

// 36FE0
#[test]
fn one_that_answers_its_parent_does_so_before_it_sets_its_points() {
    let killed = || class("C_OP_InstantaneousEmitter", vec![("m_flInitFromKilledParentParticles", num(1.0))]);
    let sets = |point| ("m_PreEmissionOperators", arr(vec![place(point, vec![("m_bUseWorldLocation", yes())])]));
    let reads = |point| ("m_Initializers", arr(vec![init(Attribute::RADIUS, component(point, 0))]));
    let below = |name: &str| ("m_Children", arr(vec![obj(vec![("m_ChildRef", res(name))])]));
    let of = |emitters: [Node; 2]| {
        let [middle, last] = emitters.map(|e| ("m_Emitters", arr(vec![e])));
        let files = vec![
            ("root", effect(vec![sets(4), below("middle")])),
            ("middle", effect(vec![sets(5), middle, reads(5), below("last")])),
            ("last", effect(vec![last, ("m_Initializers", arr(vec![init(Attribute::RADIUS, component(5, 0)), init(Attribute::ALPHA, component(4, 0))]))])),
        ];
        let e = load_effect(&files, EffectLimits::default()).unwrap();
        // Each function that sets a point here starts from point 0.
        e.needs().iter().filter(|n| n.point != 0).flat_map(|n| n.uses.iter().map(|u| (n.point, u.system, u.also_set))).collect::<Vec<_>>()
    };
    assert_eq!(of([burst(1.0), burst(1.0)]), []);
    assert_eq!(of([killed(), burst(1.0)]), [(5, 1, true)]);
    // The one in the middle tells of what it made in its own step.
    assert_eq!(of([burst(1.0), killed()]), []);
    assert_eq!(of([killed(), killed()]), [(5, 1, true), (5, 2, true)]);
}

#[test]
fn a_full_group_gives_nothing_to_one_more() {
    let steer = class("C_OP_SetPerChildControlPoint", vec![("m_nNumControlPoints", int(1)), ("m_nFirstControlPoint", int(3))]);
    let with = |children: usize| {
        let list = arr((0..children).map(|_| obj(vec![("m_ChildRef", res("a"))])).collect());
        let root = effect(vec![("m_Operators", arr(vec![steer.clone()])), ("m_Children", list)]);
        load_effect(&vec![("root", root), ("a", effect(vec![]))], EffectLimits::default()).unwrap()
    };
    assert_eq!([0, 1, 2].map(|n| with(n).given(0, 0).iter().filter(|g| g.for_children).count()), [1, 0, 0]);
}

struct Game {
    files: HashMap<String, ParticleFile>,
    names: Vec<String>,
    tables: Arc<Tables>,
}

fn game() -> Option<Game> {
    let corpus = Corpus::open()?;
    let dll = std::fs::read(corpus.install().root().join("game/bin/win64/particles.dll")).unwrap_or_else(|e| panic!("{e}"));
    let mut files = HashMap::new();
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| {
        files.insert(item.path.trim_end_matches("_c").to_owned(), ParticleFile::read(item.bytes).unwrap_or_else(|e| panic!("{e}")));
    });
    let mut names: Vec<String> = files.keys().cloned().collect();
    names.sort();
    Some(Game { files, names, tables: Arc::new(Tables::from_particles_dll(&dll).unwrap_or_else(|e| panic!("{e}"))) })
}

/// Every value of every particle, as bits.
fn state(sim: &Sim) -> Vec<u32> {
    let mut out = Vec::new();
    for s in sim.systems() {
        out.push(s.count() as u32);
        for a in Attribute::all() {
            for i in 0..s.count() {
                match s.particles().get(a, i) {
                    Cell::Float(v) => out.push(v.to_bits()),
                    Cell::Vector(v) => out.extend(v.map(f32::to_bits)),
                    Cell::Int(v) => out.push(v as u32),
                    Cell::Bones(v) => out.extend(v.map(u32::from)),
                    _ => {}
                }
            }
        }
    }
    out
}

/// Before which frames the points are given again.
struct Play {
    frames: usize,
    stop: Option<usize>,
    again: std::ops::Range<usize>,
}

fn play_to(e: &Effect, tables: &Arc<Tables>, points: &[ControlPoint; POINTS], again: &[(usize, ControlPoint)], how: &Play) -> (Vec<u32>, String) {
    let mut sim = e.play(tables.clone(), Options::seeded(100)).unwrap_or_else(|e| panic!("{e}"));
    for (i, p) in points.iter().enumerate() {
        sim.set_point(i, *p);
    }
    let (mut all, mut drawn) = (Vec::new(), String::new());
    for frame in 0..how.frames {
        if how.stop == Some(frame) {
            sim.stop(Stop { play_endcap: true, ..Stop::default() });
        }
        if how.again.contains(&frame) {
            for (i, p) in again {
                sim.set_point(*i, *p);
            }
        }
        sim.step(STEP);
        all.extend(state(&sim));
    }
    for s in sim.systems().into_iter().filter(|s| s.count() > 0) {
        let mut list = DrawList::default();
        s.clone().draw(&mut list);
        drawn.push_str(&format!("{list:?}"));
    }
    (all, drawn)
}

const STEP: f32 = 0.05;

/// What the effect does not name as a need can hold anything: it plays the same.
#[test]
#[ignore = "reads the installed game"]
fn every_effect_of_the_game_names_all_it_needs() {
    let Some(game) = game() else { return };
    let (mut effects, mut free, mut own, mut alive, mut differ) = (0, 0, 0, 0, Vec::new());
    let mut count: BTreeMap<usize, [usize; 2]> = BTreeMap::new();
    for name in &game.names {
        let e = Effect::load(name, |n| game.files.get(n).cloned(), EffectLimits::default()).unwrap();
        let needs = e.needs();
        for n in &needs {
            count.entry(n.point).or_default()[usize::from(n.is_open())] += 1;
        }
        let mut points = [ControlPoint::default(); POINTS];
        for p in e.start(None).points.iter().filter(|p| p.origin == Origin::File) {
            points[p.point] = p.place;
        }
        let set: Vec<usize> = e.systems().iter().flat_map(|s| s.program.report().points().filter(|u| u.sets).map(|u| u.point).collect::<Vec<_>>()).collect();
        let mut other = points;
        let mut again = Vec::new();
        for i in (0..POINTS).filter(|i| !needs.iter().any(|n| n.point == *i)) {
            let x = i as f32;
            let place = ControlPoint { position: [700.0 + x, -300.0 - x, 90.0], forward: [0.0, 0.0, 1.0], left: [1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0] };
            if set.contains(&i) {
                again.push((i, place));
            } else {
                other[i] = place;
            }
        }
        (free, own) = (free + POINTS - needs.len() - again.len(), own + again.len());
        // The ending has needs of its own.
        let whole = Play { frames: 12, stop: Some(8), again: 0..0 };
        let plain = play_to(&e, &game.tables, &points, &[], &whole);
        let mut same = plain == play_to(&e, &game.tables, &other, &[], &whole);
        if !again.is_empty() {
            // In a system's first frame its points still come from where they were.
            let last = e.systems().iter().map(|s| s.delay).filter(|d| *d < 3.0).fold(0.0, f32::max);
            let from = (last / STEP) as usize + 2;
            let frames = from + 8;
            let how = Play { frames, stop: None, again: from..frames };
            same &= play_to(&e, &game.tables, &points, &[], &how) == play_to(&e, &game.tables, &points, &again, &how);
        }
        effects += 1;
        alive += usize::from(plain.0.len() > 12 * e.systems().len());
        if !same {
            differ.push(name);
            println!("DIFFERS {name}: needs {:?}, sets {:?}", needs.iter().map(|n| n.point).collect::<Vec<_>>(), again.iter().map(|a| a.0).collect::<Vec<_>>());
        }
    }
    println!("{effects} effects, {alive} with particles, {free} free points and {own} it sets itself scrambled, {} differ", differ.len());
    println!("[also set, open] by point: {count:?}");
    assert!(differ.is_empty());
}

#[test]
#[ignore = "reads the installed game"]
fn traits_agree_with_how_the_games_files_play() {
    let Some(game) = game() else { return };
    let mut stats: BTreeMap<String, usize> = BTreeMap::new();
    let mut add = |k: String| *stats.entry(k).or_default() += 1;
    let mut wrong = Vec::new();
    for name in &game.names {
        let file = &game.files[name];
        let t = Traits::read(file).unwrap_or_else(|e| panic!("{name}: {e}"));
        add("files".into());
        t.draws.iter().for_each(|d| add(format!("draws {:?}", d.kind)));
        add(format!("shape {:?}", t.shape()));
        for (is, what) in [(t.is_endless(), "endless"), (t.is_helper(), "helper"), (t.moves(), "moves"), (!t.complete, "incomplete")] {
            if is {
                add(what.into());
            }
        }
        for (n, what) in [(t.parent.len(), "reads parent"), (t.models.len(), "uses model"), (t.outward.len(), "sets above")] {
            if n > 0 {
                add(what.into());
            }
        }
        let program = Arc::new(Program::build(file).unwrap());
        let mut sim = Sim::new(program.clone(), game.tables.clone(), Options::seeded(100)).unwrap();
        sim.step(FRAME);
        if let ([one], 0) = (&t.emits[..], t.initial_particles) {
            if let (EmitKind::Burst { count: Amount::Fixed(n) }, Amount::Fixed(at), false) = (one.kind, one.start, one.by_parent) {
                let most = (n.max(0.0) as usize).min(t.max_particles);
                let whole = program.report().functions.iter().all(|f| !matches!(f.state, State::Missing(_)));
                if sim.count() > most {
                    wrong.push(format!("{name}: {} of {most} at once", sim.count()));
                } else if whole && at <= 0.0 && program.definition().pre_simulated == 0.0 {
                    add(format!("burst counts {}", if sim.count() == most { "as read" } else { "less" }));
                }
            }
        }
        if !t.moves() && sim.count() > 0 {
            let at = |sim: &Sim| {
                (0..sim.count()).map(|i| (sim.particles().int(Attribute::ID, i), sim.particles().vector(Attribute::POSITION, i))).collect::<Vec<_>>()
            };
            let before = at(&sim);
            sim.step(FRAME);
            // Without ids only a count that stays tells which is which.
            if sim.count() == before.len() && at(&sim) != before && !t.is_endless() {
                wrong.push(format!("{name} moves"));
            }
            add("still".into());
        }
    }
    println!("{stats:#?}");
    assert_eq!(wrong, Vec::<String>::new());
}

/// Each compared by hand with what its file says; last the numbers of functions that read the parent, need a model, set above.
#[test]
#[ignore = "reads the installed game"]
fn thirty_emitters_checked_by_hand() {
    let Some(game) = game() else { return };
    for (name, expected) in BY_HAND {
        let file = game.files.get(*name).unwrap_or_else(|| panic!("{name} is gone"));
        assert_eq!(brief(&Traits::read(file).unwrap()), *expected, "{name}");
    }
}

fn brief(t: &Traits) -> String {
    let n = |a: Amount| match a {
        Amount::Fixed(v) => format!("{}", v as f32),
        Amount::Between(a, b) => format!("{}-{}", a as f32, b as f32),
        _ => "varies".into(),
    };
    let emits = t.emits.iter().map(|e| match e.kind {
        EmitKind::Burst { count } => format!("{} once", n(count)),
        EmitKind::Stream { rate, duration } => format!("{} a second for {}", n(rate), n(duration)),
        EmitKind::Maintain { count, duration } => format!("up to {} for {}", n(count), n(duration)),
        _ => "other".into(),
    });
    let emits = emits.collect::<Vec<_>>().join(", ");
    let draws = t.draws.iter().map(|d| format!("{:?} {}", d.kind, d.resources.len())).collect::<Vec<_>>().join(", ");
    format!("{emits}; max {}; life {}; {:?}; {draws}; {} {} {}", t.max_particles, n(t.lifetime), t.shape(), t.parent.len(), t.models.len(), t.outward.len())
}

#[rustfmt::skip]
const BY_HAND: &[(&str, &str)] = &[
    ("particles/abilities/airheart/airheart_rocket_explo_scorch_mark.vpcf", "1 once; max 10; life 1.5; Point; Decals 1; 0 0 0"),
    ("particles/abilities/artist/artist_item_drop_glow.vpcf", "1 once; max 1; life 0.5; Point; Sprites 1; 0 0 0"),
    ("particles/abilities/baba/baba_homing_pigeon_lock_debuff_bread_bg.vpcf", "10 once; max 32; life 0.1; Path; Ropes 2; 0 0 0"),
    ("particles/abilities/bullet_amp_wall_scroll_bot.vpcf", "128 a second for 0; max 72; life 0.5; Parent; Sprites 1; 1 0 0"),
    ("particles/abilities/deadpack/deadpack_rocketeer_vtol_ground_preview.vpcf", "up to 1 for 0; max 1000; life 1; Point; Decals 1; 0 0 0"),
    ("particles/abilities/engineer/engineer_barrage_explode_proj.vpcf", "1 once; max 1; life 1-1.5; Point; Decals 1; 0 0 0"),
    ("particles/abilities/fencer/fencer_sigil_explode_dir_bursts.vpcf", "16 once; max 16; life 0.12-0.2; Ring; Trails 1; 0 0 0"),
    ("particles/abilities/gigawatt/gigawatt_storm_cloud_cast_ring.vpcf", "200 a second for 0; max 100; life 0.5; Ring; Ropes 1; 0 0 0"),
    ("particles/abilities/kali/kali_trappers_delight_reverse_lifesteal_debuff_arrow.vpcf", "1 once; max 4; life 2; Point; Sprites 1, Sprites 1; 0 0 0"),
    ("particles/abilities/melee/melee_activate.vpcf", "5 once; max 4; life 0.2; Point; ; 0 0 0"),
    ("particles/abilities/nano/nano_drone_impact_aoe_sphere.vpcf", "2 once; max 96; life 0.7; Point; Sprites 1; 0 0 0"),
    ("particles/abilities/nurse/nurse_fear_cone_refract.vpcf", "1 once; max 1; life 1; Point; Sprites 1; 0 0 0"),
    ("particles/abilities/pocket/pocket_satchel_detonation_ground_proj.vpcf", "1 once; max 10; life 2; Point; Decals 1; 0 0 0"),
    ("particles/abilities/shieldguy/shieldguy_protective_barrier.vpcf", "60 a second for 0; max 16; life 0.5-0.7; Sphere; Sprites 2; 0 0 0"),
    ("particles/abilities/synth/synth_affliction_debuff_beam.vpcf", "20 once; max 20; life 1.5; Path; Ropes 2, Ropes 1; 0 0 0"),
    ("particles/abilities/unicorn/unicorn_ball_projectile_stars.vpcf", "8 once; max 128; life 0.1; Sphere; Sprites 1; 0 0 0"),
    ("particles/abilities/warden/warden_crowd_control_debuff_ring_flash.vpcf", "24 once; max 32; life 0; Ring; Ropes 1; 0 0 0"),
    ("particles/abilities/yamato/blink_travel_impact.vpcf", "16 once; max 32; life 0.15-0.6; Model; Sprites 1; 0 2 0"),
    ("particles/dev/template_beam_ribbon_linger.vpcf", "30 a second for 0; max 24; life 0.7; Point; Ropes 1; 0 0 0"),
    ("particles/event/halloween/halloween_mask_ambient_rays.vpcf", "varies a second for 0; max 8; life 0.2-0.3; Point; Trails 1; 0 0 0"),
    ("particles/heroes/haze/haze_showcase_dagger_trail.vpcf", "8 once; max 8; life 1; Path; Ropes 1, Ropes 1; 0 0 0"),
    ("particles/items/tech_power_shard_gradient.vpcf", "14 once; max 16; life 0.75; Ring; Ropes 1; 0 0 0"),
    ("particles/modifiers/spirit_resist_debuff_streak.vpcf", "4 a second for 0; max 100; life 1.5-2; Model; Trails 1; 0 1 0"),
    ("particles/npc/patron/patron_boss_death_finale.vpcf", "1 once; max 1; life 1; Box; ; 0 0 0"),
    ("particles/trooper/tier1_boss_head_crit_light.vpcf", "1 once; max 2; life 0.375; Point; Lights 0; 0 0 0"),
    ("particles/upgrades/disarming_hex_preview_streaks.vpcf", "25 a second for 0; max 36; life 0.3-0.5; Sphere; Trails 1; 0 0 0"),
    ("particles/upgrades/root_area_debuff_ring_thick.vpcf", "12 once; max 100; life 0.1; Ring; Ropes 1; 0 0 0"),
    ("particles/weapon_fx/airheart/airheart_tracer_grunge_trail.vpcf", "25 a second for 0; max 36; life varies; Point; Ropes 1; 0 0 0"),
    ("particles/weapon_fx/gunslinger/gunslinger_tracer_smoke_trail.vpcf", "30 a second for 0; max 36; life 0.875; Point; Ropes 1; 0 0 0"),
    ("particles/weapon_fx/tracers/inferno_weapon_tracer_impact_flash.vpcf", "3 once; max 8; life 0.1-0.2; Point; Sprites 1; 0 0 0"),
];
