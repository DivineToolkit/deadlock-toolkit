//! Checks against the installed game. The engine's tables and files are read at run time and never stored here.
//! cargo test -p s2-particle-sim --release --test game -- --ignored --nocapture

mod common;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use common::*;
use s2_particle::snapshot::Snapshot;
use s2_particle::{Entry, Function, List, ParticleFile};
use s2_particle_sim::coverage::{coverage, file_name, FileCoverage, Probe, Share, VALUE_KINDS};
use s2_particle_sim::draw::DrawList;
use s2_particle_sim::model::Bone;
use s2_particle_sim::noise;
use s2_particle_sim::tables::{find_noise, find_random, RANDOM_FILE_OFFSET};
use s2_particle_sim::{
    Attribute, AttributeKind, Effect, EffectLimits, EffectSystem, ModelShape, Options, Pose, Program, Reason, Reciprocal, Sim, Source, State, Stop, Tables,
    Transform,
};
use s2_testkit::{Corpus, Filter, Report};

/// `S2_PARTICLES_DLL` names another copy of the library.
fn library(corpus: &Corpus) -> Vec<u8> {
    let path = std::env::var_os("S2_PARTICLES_DLL").map_or_else(|| corpus.install().root().join("game/bin/win64/particles.dll"), Into::into);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn effects(corpus: &Corpus, mut f: impl FnMut(&str, ParticleFile)) {
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| f(item.path, ParticleFile::read(item.bytes).unwrap_or_else(|e| panic!("{}: {e}", item.path))));
}

#[test]
#[ignore = "reads the installed game"]
fn the_random_table_is_found_by_its_shape() {
    let Some(corpus) = Corpus::open() else { return };
    let image = library(&corpus);
    let t = Tables::from_particles_dll(&image).unwrap();
    println!("found at {:x?}, {:?}", find_random(&image), t.random_source());
    assert_eq!(find_random(&image), Some(RANDOM_FILE_OFFSET), "another build: check the classes again, then move the offset and hash on");
    assert_eq!(t.random_source(), Source::Verified);
    assert_eq!([0, 1, 2, 3].map(|i| t.random(i)), [0.336914, 0.671387, 0.539307, 0.165039]);
    // Entries the id vectors for seed 100 lead to.
    let at = |first: i32| (first..first + 6).map(|i| t.random(i)).collect::<Vec<_>>();
    assert_eq!(at(200), [0.880615, 0.553955, 0.961182, 0.360352, 0.489990, 0.175781]);
    assert_eq!(at(208), [0.346436, 0.250732, 0.094482, 0.900146, 0.185547, 0.317139]);
    assert_eq!(at(217), [0.774902, 0.978027, 0.819580, 0.967773, 0.811523, 0.038574]);
    assert_eq!(at(225), [0.543701, 0.705566, 0.586426, 0.585449, 0.016846, 0.413086]);
}

// The expected values come from a separate transcription of the engine's code.
#[test]
#[ignore = "reads the installed game"]
fn the_noise_tables_are_found_by_their_shape() {
    let Some(corpus) = Corpus::open() else { return };
    let image = library(&corpus);
    let t = Tables::from_particles_dll(&image).unwrap();
    println!("found at {:x?}, {:?}", find_noise(&image), t.noise_source());
    assert_eq!(t.noise_source(), Source::Verified, "another build: check the noise again, then move the hash on");
    let close = |got: [f32; 3], want: [f32; 3]| assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{got:?} is not {want:?}");
    for (p, table, curl) in [
        ([0.0; 3], [0.132631, 0.979299, 0.755432], [-0.545940, 1.161494, -1.362672]),
        ([0.5; 3], [-0.271645, 0.064603, -0.046639], [0.895602, 0.010790, 0.152525]),
        ([1.25, 2.5, 3.75], [0.181914, -0.176029, -0.447912], [-0.657574, -0.103357, 0.095430]),
        ([-0.3, 10.7, 100.1], [-0.134690, -0.055456, -0.720515], [-0.937506, -0.745886, -0.298440]),
        ([123.456, -7.89, 0.001], [0.001578, -0.617857, -0.419984], [-0.002083, 0.181306, 0.473724]),
    ] {
        close(noise::table(&t, p), table);
        close(noise::curl(&t, p), curl);
    }
}

fn game_effect(corpus: &Corpus, name: &str) -> ParticleFile {
    let mut found = None;
    effects(corpus, |path, file| {
        if file_name(path) == name {
            found = Some(file);
        }
    });
    found.unwrap_or_else(|| panic!("{name} is not in the game"))
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|v| v.to_bits()).collect()
}

// Worked by hand from the engine's code for seed 1234 and frames of 1/60 s. What that code gave when run
// outside the game are the values with exact reciprocals, the count of draws, the colour and the position: the last two
// come from numbers drawn in turn, after the one the sprite renderer takes.
#[test]
#[ignore = "reads the installed game"]
fn the_impact_flash_plays_as_worked_out() {
    let Some(corpus) = Corpus::open() else { return };
    let tables = Arc::new(Tables::from_particles_dll(&library(&corpus)).unwrap());
    let file = game_effect(&corpus, "particles/abilities/astro/astro_marksman_projectile_impact_flash.vpcf");
    let program = Arc::new(Program::build(&file).unwrap());
    assert!(program.report().is_exact(), "{:#?}", program.report());
    let radii = [16.518276, 27.531893, 35.39947, 41.300533, 45.89048, 49.562576, 52.56712, 55.070965];
    let alphas = [1.0, 1.0, 1.0, 1.0, 0.8443674, 0.50106174, 0.1572259, 0.0000030994415];
    let exact = [
        [0x4184_22CD, 0x3F80_0000],
        [0x41DC_3DAB, 0x3F80_0000],
        [0x420D_970C, 0x3F80_0000],
        [0x4225_31B2, 0x3F80_0000],
        [0x4237_8DD2, 0x3F58_2CEB],
        [0x4246_3E1B, 0x3F00_47EE],
        [0x4252_42D4, 0x3E20_FC0C],
        [0x425C_46D8, 0x3640_0000],
    ];
    for reciprocal in [Reciprocal::Approximate, Reciprocal::Exact] {
        let mut sim = Sim::new(program.clone(), tables.clone(), Options { reciprocal, ..Options::seeded(1234) }).unwrap();
        assert!(sim.is_exact());
        for (k, (radius, alpha)) in radii.into_iter().zip(alphas).enumerate() {
            sim.step(FRAME);
            let p = sim.particles();
            let got = [p.float(Attribute::RADIUS, 0), p.float(Attribute::ALPHA, 0)];
            println!("{reciprocal:?} {}: radius {} alpha {}", k + 1, got[0], got[1]);
            if reciprocal == Reciprocal::Approximate {
                assert_eq!(bits(&got), bits(&[radius, alpha]), "step {}", k + 1);
            } else {
                assert_eq!(bits(&got), exact[k], "step {}", k + 1);
            }
            assert_eq!(p.float(Attribute::LIFETIME, 0).to_bits(), 0x3E08_9998);
            assert_eq!(p.initial(Attribute::RADIUS, 0), s2_particle_sim::Cell::Float(f32::from_bits(0x4212_E003)));
            assert_eq!(bits(&p.vector(Attribute::TINT, 0)), [0x3F64_AD0D, 0x3ED2_A527, 0x3E28_4D52]);
            assert_eq!(p.float(Attribute::ROTATION, 0).to_bits(), 0xC02D_1508);
            let position = p.vector(Attribute::POSITION, 0);
            for (a, b) in position.into_iter().zip([0xBF8E_50EC, 0xBE06_57D7, 0x3F04_426B].map(f32::from_bits)) {
                assert!((a - b).abs() <= b.abs() * 1e-6, "{position:?}");
            }
            assert_eq!((ids(&sim), sim.random().queries()), (vec![1246], 12));
        }
        sim.step(FRAME);
        assert_eq!((sim.count(), sim.is_finished()), (0, true));
    }
}

#[test]
#[ignore = "reads the installed game"]
fn the_second_effect_falls_and_is_lit() {
    let Some(corpus) = Corpus::open() else { return };
    let tables = Arc::new(Tables::from_particles_dll(&library(&corpus)).unwrap());
    let file = game_effect(&corpus, "particles/abilities/disarm_projectile_impact_flash.vpcf");
    let program = Arc::new(Program::build(&file).unwrap());
    assert!(program.report().is_exact(), "{:#?}", program.report());
    let mut sim = Sim::new(program, tables, Options::seeded(1234)).unwrap();
    let mut list = DrawList::default();
    sim.step(FRAME);
    // Three integers and the renderer's, then seven draws for each of the six particles. The engine's code gives the same
    // counts, ids and radii outside the game.
    assert_eq!((sim.count(), sim.random().queries(), sim.random().id_counter()), (6, 46, 32));
    assert_eq!(bits(&sim.floats(Attribute::RADIUS)), [0x41B9_DC2B, 0x41DF_7B66, 0x4209_0329, 0x41CD_F257, 0x41C4_2F30, 0x418E_0332]);
    assert_eq!(ids(&sim), (1258..1264).collect::<Vec<_>>());
    sim.draw(&mut list);
    let first = list.clone();
    sim.step(FRAME);
    sim.draw(&mut list);
    let (a, b) = (&first.sprites[0], &list.sprites[0]);
    assert_eq!((b.params.self_illum, b.params.diffuse, b.params.overbright, b.params.max_size), (0.0, 1.0, 15.0, 0.7));
    for (a, b) in a.records.iter().zip(&b.records) {
        let speed = (a.position[2] - b.position[2]) / FRAME;
        assert!((99.9..=200.1).contains(&speed), "{speed}");
        assert_eq!((b.color, b.position[0]), ([99, 141, 255, 100], a.position[0]));
    }
    println!("{:?}", b.records[0]);
}

#[test]
#[ignore = "reads the installed game"]
fn every_input_gives_a_number() {
    let Some(corpus) = Corpus::open() else { return };
    let tables = Arc::new(Tables::from_particles_dll(&library(&corpus)).unwrap());
    let mut probe = Probe::default();
    effects(&corpus, |path, file| probe.add(&file, &tables, &[0.0, 0.1, 1.0, 12.5]).unwrap_or_else(|e| panic!("{path}: {e}")));
    println!("{} inputs, {} not finite", probe.inputs, probe.not_finite);
    for (what, counts) in [("evaluated", &probe.kinds), ("not proven", &probe.unproven), ("not evaluated", &probe.not_evaluated)] {
        println!("{what}:");
        counts.iter().for_each(|(kind, n)| println!("  {n:>7} {kind}"));
    }
    assert_eq!(probe.not_finite, 0);
    assert!(probe.not_evaluated.keys().all(|k| !VALUE_KINDS.contains(&k.as_str())));
    let unseen: Vec<_> = VALUE_KINDS.iter().filter(|k| !probe.kinds.contains_key(**k)).collect();
    assert!(unseen.is_empty(), "no file uses {unseen:?}");
    assert!(probe.not_evaluated.is_empty(), "{:?}", probe.not_evaluated);
}

#[test]
#[ignore = "reads the installed game"]
fn every_effect_builds_and_runs() {
    let Some(corpus) = Corpus::open() else { return };
    let tables = Arc::new(Tables::from_particles_dll(&library(&corpus)).unwrap());
    let mut report = Report::default();
    let (mut states, mut files, mut runs, mut with_strips, mut odd) = ([0_usize; 3], 0, 0, 0, BTreeMap::<String, usize>::new());
    let mut covered = Vec::new();
    effects(&corpus, |path, file| {
        files += 1;
        let program = match Program::build(&file) {
            Ok(p) => Arc::new(p),
            Err(e) => return report.fail("build", path, &e.to_string()),
        };
        for f in &program.report().functions {
            let state = match &f.state {
                State::Implemented => 0,
                State::Approximate(_) => 1,
                _ => 2,
            };
            states[state] += 1;
        }
        report.pass("build");
        runs += usize::from(program.report().missing().count() == 0);
        let run = |options: Options, copied: bool| {
            let mut sim = Sim::new(program.clone(), tables.clone(), options).unwrap();
            let told = foretold(&sim);
            let (mut list, mut bytes, mut segments) = (DrawList::default(), Vec::new(), 0);
            for k in 0..120 {
                if copied && k == 60 {
                    sim = sim.clone();
                }
                sim.step(FRAME);
                if k % 10 == 0 {
                    sim.draw(&mut list);
                    list.sprites.iter().for_each(|b| b.write(&mut bytes));
                    list.strips.iter().for_each(|b| b.write(&mut bytes));
                    segments += list.strips.iter().map(|b| b.records.len()).sum::<usize>();
                }
            }
            sim.draw(&mut list);
            assert!(came_as_told(&told, &sim), "{path}");
            (bytes, list, segments)
        };
        for (what, options) in [("run as the game does", Options::unseeded(1)), ("run with a seed", Options::seeded(1))] {
            let (bytes, list, segments) = run(options, false);
            with_strips += usize::from(segments > 0);
            // The second run goes on from a copy half way.
            let sprites = list.sprites.iter().flat_map(|b| &b.records).all(|r| r.position.iter().chain([&r.radius, &r.roll]).all(|v| v.is_finite()));
            let strips = list.strips.iter().flat_map(|b| &b.records);
            let finite = sprites && strips.flat_map(|r| r.points).all(|p| p.position.iter().chain([&p.radius]).all(|v| v.is_finite()));
            if !finite {
                *odd.entry(file_name(path)).or_default() += 1;
            }
            if run(options, true).0 == bytes && finite {
                report.pass(what);
            } else {
                report.fail(what, path, "not finite, or two runs differ");
            }
        }
        covered.push(FileCoverage::read(path, &file).unwrap());
    });
    println!("{files} files; functions: {} implemented, {} approximate, {} missing; {runs} files without a missing function", states[0], states[1], states[2]);
    println!("not finite: {odd:?}; {with_strips} of the runs drew ropes or trails");
    let hero = |f: &FileCoverage| f.name.starts_with("particles/abilities/") || f.name.starts_with("particles/heroes/");
    let c = coverage(&covered, hero);
    println!("hero files {:?}\nhero effects {:?}", c.files, c.effects);
    report.print();
    report.assert_all_pass();
    // Coverage may only grow.
    let at_least = |s: Share, percent: f64| assert!(s.percent() >= percent, "{s:?} is below {percent} %");
    at_least(c.files.by_class, 32.0);
    at_least(c.files.with_kinds, 28.0);
    at_least(c.effects.with_kinds, 10.5);
}

// Making a vector without length a unit vector gives no number in the engine too (`173FF4`).
fn may_be_no_number(file: &ParticleFile) -> Vec<usize> {
    let initializers = file.system().functions(List::Initializers);
    let units = initializers.into_iter().filter_map(Entry::function).filter(|f| f.class() == "C_INIT_InitVec");
    let units = units.filter(|f| f.get("m_bNormalizedOutput").and_then(|v| v.as_bool()) == Some(true));
    units.map(|f| f.get("m_nOutputField").and_then(|v| v.as_i64()).map_or(Attribute::TINT.index(), |v| v as usize)).collect()
}

fn not_finite(sim: &Sim) -> impl Iterator<Item = Attribute> + '_ {
    let p = sim.particles();
    Attribute::all().filter(|a| p.is_stored(*a)).filter(|&a| {
        !(0..p.len()).all(|i| match a.kind() {
            AttributeKind::Float => p.float(a, i).is_finite(),
            AttributeKind::Vector => p.vector(a, i).iter().all(|v| v.is_finite()),
            _ => true,
        })
    })
}

/// Why particles are left 600 frames after a stop.
fn why_they_live(name: &str, file: &ParticleFile, sim: &Sim) -> &'static str {
    let report = sim.program().report();
    let is_missing = |class: &str| report.missing().any(|f| f.class == class);
    let operators = file.system().functions(List::Operators);
    let kills = operators.into_iter().filter_map(Entry::function).filter(|f| ["Decay", "Kill", "Cull"].iter().any(|k| f.class().contains(k)));
    let (there, missing): (Vec<_>, Vec<_>) = kills.partition(|f| !is_missing(f.class()));
    let runs = |f: &Function| f.get("m_nOpEndCapState").is_none_or(|v| v.as_str() != Some("PARTICLE_ENDCAP_ENDCAP_OFF"));
    let p = sim.particles();
    if there.is_empty() && missing.is_empty() {
        "no function kills"
    } else if !missing.is_empty() {
        "the class that kills is missing"
    } else if !there.iter().any(runs) {
        "what kills runs only before the endcap"
    } else if (0..p.len()).any(|i| p.float(Attribute::LIFETIME, i) > 10.0) {
        "one lives longer than 10 s"
    } else {
        let classes: Vec<_> = there.iter().map(|f| f.class()).collect();
        println!("{} keeps {} particles in spite of {}", file_name(name), p.len(), classes.join(", "));
        "unexplained"
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_effect_can_be_stopped() {
    let Some(corpus) = Corpus::open() else { return };
    let tables = Arc::new(Tables::from_particles_dll(&library(&corpus)).unwrap());
    let mut report = Report::default();
    let mut counts = BTreeMap::<String, usize>::new();
    let mut slowest = (0, String::new());
    effects(&corpus, |path, file| {
        let mut count = |what: &str| *counts.entry(what.to_owned()).or_default() += 1;
        let program = Arc::new(Program::build(&file).unwrap());
        let functions = || program.report().functions.iter().filter(|f| !f.disabled);
        if functions().any(|f| f.endcap_only) {
            count("with functions only for the endcap");
        }
        if program.report().children.iter().any(|c| c.endcap_only) {
            count("with children only for the endcap");
        }
        let mut sim = Sim::new(program.clone(), tables.clone(), Options::unseeded(1)).unwrap();
        let units = may_be_no_number(&file);
        let (mut no_length, mut bad) = (false, None);
        let mut check = |sim: &Sim, frame: usize, when: &str| {
            for a in not_finite(sim) {
                if units.contains(&a.index()) {
                    no_length = true;
                } else if bad.is_none() {
                    bad = Some(format!("{a} is not finite in frame {frame} {when} the stop"));
                }
            }
        };
        for k in 1..=60 {
            sim.step(FRAME);
            check(&sim, k, "before");
        }
        if sim.is_finished() {
            count("finished before the stop");
        }
        sim.stop(Stop { play_endcap: true, ..Stop::default() });
        let mut frames = 0;
        while frames < 600 && (frames == 0 || !sim.is_finished()) {
            sim.step(FRAME);
            frames += 1;
            check(&sim, frames, "after");
        }
        if no_length {
            count("with a unit vector of no length, which is no number in the engine too");
        }
        let whole = if program.report().missing().count() == 0 { "every class is there" } else { "classes are missing" };
        if sim.is_finished() {
            count("finished after the stop");
            count(&format!("  finished, {whole}"));
            if frames > slowest.0 {
                slowest = (frames, file_name(path));
            }
        } else if sim.count() > 0 {
            count("never finished");
            let why = why_they_live(path, &file, &sim);
            count(&format!("  particles left, {whole}, {why}"));
        } else {
            count("never finished");
            let emitters = file.system().functions(List::Emitters).into_iter().filter_map(Entry::function);
            let forced = emitters.filter(|f| f.get("m_bForceEmitOnLastUpdate").and_then(|v| v.as_bool()) == Some(true)).count();
            count(&format!("  no particles, {}", if forced > 0 { "a last emission is forced and never comes" } else { "unexplained" }));
        }
        match bad {
            None => report.pass("stop"),
            Some(why) => report.fail("stop", path, &why),
        }
    });
    counts.iter().for_each(|(what, n)| println!("{n:>6} {what}"));
    println!("the longest endcap that ended: {} frames, {}", slowest.0, slowest.1);
    report.print();
    report.assert_all_pass();
}

/// Of each system, whether it is told before it plays that the game may leave hitboxes unnumbered.
fn foretold(sim: &Sim) -> Vec<bool> {
    sim.systems().iter().map(|s| !s.unnumbered_points().is_empty()).collect()
}

/// Whether no system came to that untold.
fn came_as_told(told: &[bool], sim: &Sim) -> bool {
    sim.systems().iter().zip(told).all(|(s, told)| *told || !s.remarks().contains(&Reason::Unnumbered))
}

#[test]
#[ignore = "reads the installed game"]
fn every_effect_plays_with_its_children() {
    let Some(corpus) = Corpus::open() else { return };
    let tables = Arc::new(Tables::from_particles_dll(&library(&corpus)).unwrap());
    let mut files = HashMap::new();
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| _ = files.insert(file_name(item.path), item.bytes.to_vec()));
    let read = |name: &str| files.get(&file_name(name)).map(|bytes| ParticleFile::read(bytes).unwrap());
    let mut names: Vec<_> = files.keys().collect();
    names.sort_unstable();
    let mut report = Report::default();
    let mut counts = BTreeMap::<String, usize>::new();
    let (mut most, mut deepest) = ((0, ""), (0, ""));
    for name in names {
        let mut count = |what: &str| *counts.entry(what.to_owned()).or_default() += 1;
        let effect = match Effect::load(name, read, EffectLimits::default()) {
            Ok(e) => e,
            Err(e) => {
                report.fail("load", name, &e.to_string());
                continue;
            }
        };
        report.pass("load");
        let systems = effect.systems();
        if systems[0].name != *name {
            count("replaced by another");
        }
        if !effect.missing().is_empty() {
            count("with a child that is not there");
        }
        if systems.len() == 1 {
            continue;
        }
        count("with children");
        let depth = |mut i: usize| std::iter::from_fn(|| systems[i].parent.map(|p| i = p)).count();
        most = most.max((systems.len(), name));
        deepest = deepest.max(((0..systems.len()).map(depth).max().unwrap_or(0), name));
        if effect.is_exact() {
            count("exact in everything");
        }
        let run = |copied: bool| {
            let mut sim = effect.play(tables.clone(), Options::unseeded(1)).unwrap();
            assert!(sim.systems().iter().enumerate().all(|(i, s)| s.system() == i));
            let told = foretold(&sim);
            let (mut list, mut bytes) = (DrawList::default(), Vec::new());
            for k in 0..60 {
                if copied && k == 30 {
                    sim = sim.clone();
                }
                sim.step(FRAME);
            }
            for s in sim.systems() {
                s.draw(&mut list);
                list.sprites.iter().for_each(|b| b.write(&mut bytes));
            }
            (bytes, sim, told)
        };
        let ((bytes, mut sim, told), (again, ..)) = (run(false), run(true));
        if bytes == again {
            report.pass("two runs");
        } else {
            report.fail("two runs", name, "they differ");
        }
        sim.stop(Stop { play_endcap: true, ..Stop::default() });
        for frame in 0..600 {
            if frame > 0 && sim.is_finished() {
                break;
            }
            sim.step(FRAME);
        }
        if came_as_told(&told, &sim) {
            report.pass("unnumbered as told");
        } else {
            report.fail("unnumbered as told", name, "nobody told");
        }
        if told.contains(&true) {
            count("told that hitboxes may stay unnumbered");
        }
        if sim.systems().iter().any(|s| s.remarks().contains(&Reason::Unnumbered)) {
            count("with unnumbered hitboxes");
        }
        if sim.is_finished() {
            count("finished after the stop");
            continue;
        }
        count("never finished");
        let left: Vec<_> = sim.systems().into_iter().zip(systems).filter(|(s, _)| s.count() > 0).collect();
        let why: BTreeSet<_> = left.into_iter().filter_map(|(sim, of)| Some(why_they_live(&of.name, &read(&of.name)?, sim))).collect();
        if why.is_empty() {
            let waits = sim.systems().iter().any(|s| s.time().current < 0.0 && !s.is_endcap_only());
            let what = if waits { "a child still waits" } else { "an emitter goes on without particles" };
            count(&format!("  {what}"));
            println!("{name}: {what}");
        }
        why.into_iter().for_each(|w| count(&format!("  particles left, {w}")));
    }
    counts.iter().for_each(|(what, n)| println!("{n:>6} {what}"));
    println!("most systems: {most:?}, deepest: {deepest:?}");
    report.print();
    report.assert_all_pass();
}

/// Every tenth of a second the bones go on by a step, each its own way.
fn posed(shape: &ModelShape, k: usize) -> Arc<Pose> {
    let bones = (0..shape.bones.len()).map(|b| Transform { position: [b as f32, k as f32, 60.0], ..Transform::IDENTITY }).collect();
    Arc::new(Pose { place: Transform::IDENTITY, bones, bounds: None })
}

#[test]
#[ignore = "reads the installed game"]
fn effects_play_with_their_snapshots() {
    let Some(corpus) = Corpus::open() else { return };
    let tables = Arc::new(Tables::from_particles_dll(&library(&corpus)).unwrap());
    let (mut files, mut snapshots) = (HashMap::new(), HashMap::new());
    let filter = |extension: &str| Filter { extensions: vec![extension.into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter("vpcf_c"), |item| _ = files.insert(file_name(item.path), item.bytes.to_vec()));
    corpus
        .for_each(&filter("vsnap_c"), |item| _ = snapshots.insert(item.path.trim_end_matches("_c").to_owned(), Arc::new(Snapshot::read(item.bytes).unwrap())));
    let read = |name: &str| files.get(&file_name(name)).map(|bytes| ParticleFile::read(bytes).unwrap());
    let mut names: Vec<_> = files.keys().collect();
    names.sort_unstable();
    let mut report = Report::default();
    let (mut with, mut lost, mut on_bones, mut other) = (0, BTreeSet::new(), 0, 0);
    for name in names {
        let Ok(effect) = Effect::load(name, read, EffectLimits::default()) else { continue };
        let mut shape = ModelShape::default();
        let children = effect.missing().len();
        let effect = effect.with_snapshots(|name| {
            let snapshot = snapshots.get(name.trim_end_matches("_c")).cloned()?;
            shape.bones.extend(snapshot.strings().iter().map(|name| Bone { name: name.clone(), bind: Transform::IDENTITY }));
            Some(snapshot)
        });
        lost.extend(effect.missing().iter().skip(children).cloned());
        if effect.systems().iter().all(|s| s.program.definition().snapshot.is_none()) {
            continue;
        }
        with += 1;
        let shape = Arc::new(shape);
        let run = |snapshots: bool, copied: bool| {
            let mut sim = effect.play(tables.clone(), Options::unseeded(1)).unwrap();
            for point in 0..64 {
                if !snapshots {
                    sim.set_snapshot(point, None);
                }
                sim.set_model(point, Some(shape.clone()));
            }
            for k in 0..60 {
                if copied && k == 30 {
                    sim = sim.clone();
                }
                (0..64).for_each(|point| _ = sim.set_pose(point, posed(&shape, k)));
                sim.step(FRAME);
            }
            let at = |s: &Sim| (0..s.count()).map(|i| s.particles().vector(Attribute::POSITION, i).map(f32::to_bits)).collect::<Vec<_>>();
            let places: Vec<_> = sim.systems().into_iter().map(at).collect();
            (places, sim)
        };
        let ((places, sim), (again, _)) = (run(true, false), run(true, true));
        other += usize::from(places != run(false, false).0);
        on_bones += usize::from(sim.systems().iter().any(|s| s.count() > 0 && s.particles().is_stored(Attribute::BONES)));
        let excused = |of: &EffectSystem| read(&of.name).map(|f| may_be_no_number(&f)).unwrap_or_default();
        let odd = |(s, of): (&Sim, _)| not_finite(s).find(|a| !excused(of).contains(&a.index()));
        let mut odd = sim.systems().into_iter().zip(effect.systems()).filter_map(odd);
        match odd.next() {
            Some(a) => report.fail("finite", name, &a.to_string()),
            None => report.pass("finite"),
        }
        if places == again {
            report.pass("two runs");
        } else {
            report.fail("two runs", name, "they differ");
        }
    }
    println!("{with} effects name a snapshot, {other} are another thing without it, {on_bones} hang on bones; not found: {lost:?}");
    report.print();
    report.assert_all_pass();
}
