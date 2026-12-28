//! Control points listed and renumbered, references renamed: hand-made cases and every file of the installed game.
//!
//! cargo test -p s2-particle --release --all-features --test points -- --ignored --nocapture
#![cfg(feature = "schema")]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::*;
use s2_kv3::{first_difference, Node, Val, Version, WireType};
use s2_particle::typed::{PointPlace, Value, ValueError};
use s2_particle::validate::validate;
use s2_particle::{Format, List, ParticleFile};
use s2_testkit::{Corpus, Filter, Report};

fn read(root: Node) -> ParticleFile {
    ParticleFile::read(&file(root, Version::V5, Format::CURRENT)).unwrap_or_else(|e| panic!("{e}"))
}

fn yes() -> Node {
    Node::new(WireType::True, Val::None)
}

fn system(operators: Vec<Node>) -> ParticleFile {
    read(definition(vec![("m_nBehaviorVersion", int(12)), ("m_Operators", typed_objects(operators))]))
}

/// Path, point, whether it is one of a range, whether it is stored.
fn uses(p: &ParticleFile) -> Vec<(String, i64, bool, bool)> {
    let points = p.system().points().unwrap_or_else(|e| panic!("{e}"));
    points.iter().map(|u| (u.path.to_string(), u.point, u.place == PointPlace::Range, u.stored)).collect()
}

fn at(p: &ParticleFile, path: &str) -> Vec<i64> {
    uses(p).into_iter().filter(|u| u.0 == path).map(|u| u.1).collect()
}

#[test]
fn an_absent_point_is_a_use_and_gets_stored() {
    let mut p = system(vec![class("C_OP_PositionLock", vec![])]);
    let path = "m_Operators[0].m_TransformInput.m_nControlPoint";
    assert!(uses(&p).contains(&(path.to_owned(), 0, false, false)), "{:?}", uses(&p));
    assert_eq!(p.renumber_points(&[(0, 7)]), Ok(1));
    assert_eq!(uses(&p), [(path.to_owned(), 7, false, true)]);
    assert_eq!(p.system().points().unwrap()[0].function(), Some((List::Operators, 0)));
    assert!(validate(&p, None).is_clean());
}

#[test]
fn points_in_inputs_follow_and_trade_places() {
    let float = |t: &str, cp: i64| obj(vec![("m_nType", s(t)), ("m_nControlPoint", int(cp))]);
    let delta = obj(vec![("m_nType", s("PVEC_TYPE_CP_DELTA")), ("m_nControlPoint", int(3)), ("m_nDeltaControlPoint", int(4))]);
    let parts = obj(vec![
        ("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")),
        ("m_FloatComponentX", float("PF_TYPE_CONTROL_POINT_COMPONENT", 3)),
        ("m_FloatComponentY", float("PF_TYPE_LITERAL", 3)),
        ("m_FloatComponentZ", float("PF_TYPE_CONTROL_POINT_SPEED", 4)),
    ]);
    let set = |v| class("C_OP_SetVec", vec![("m_InputValue", v)]);
    let mut p = system(vec![set(delta), set(parts)]);
    let of = |p: &ParticleFile| uses(p).iter().map(|u| u.1).collect::<Vec<_>>();
    assert_eq!(of(&p), [3, 4, 3, 4]);
    assert_eq!(p.renumber_points(&[(3, 4), (4, 3)]), Ok(4));
    assert_eq!(of(&p), [4, 3, 4, 3]);
    // The literal's leftover number is no use and stays.
    let left: s2_kv3::Path = "m_Operators[1].m_InputValue.m_FloatComponentY.m_nControlPoint".parse().unwrap();
    assert_eq!(p.document().get(&left).and_then(|n| n.as_i64()), Some(3));
}

#[test]
fn a_range_moves_whole_or_not_at_all() {
    let first = "m_PreEmissionOperators[0].m_nFirstControlPoint";
    let set = class("C_OP_SetControlPointsToParticle", vec![("m_nFirstControlPoint", int(2)), ("m_nNumControlPoints", int(3))]);
    let mut p = system(vec![set]);
    let first = first.replace("PreEmissionOperators", "Operators");
    assert_eq!(at(&p, &first), [2, 3, 4]);
    let before = p.write().unwrap();
    let Err(ValueError::PointsStay(stay)) = p.renumber_points(&[(3, 9)]) else { panic!() };
    assert_eq!(stay.iter().map(|u| (u.point, u.place)).collect::<Vec<_>>(), [2, 3, 4].map(|p| (p, PointPlace::Range)));
    assert_eq!(p.write().unwrap(), before);
    assert_eq!(p.renumber_points(&[(2, 10), (3, 11), (4, 12)]), Ok(1));
    assert_eq!(at(&p, &first), [10, 11, 12]);

    let mut p =
        read(definition(vec![("m_Initializers", typed_objects(vec![class("C_INIT_CreateFromCPs", vec![("m_nMinCP", int(1)), ("m_nMaxCP", int(2))])]))]));
    assert_eq!(p.renumber_points(&[(1, 5), (2, 6)]), Ok(1));
    assert_eq!(at(&p, "m_Initializers[0].m_nMinCP"), [5, 6]);

    let path = obj(vec![("m_nStartControlPointNumber", int(1)), ("m_nEndControlPointNumber", int(4))]);
    let mut p = read(definition(vec![(
        "m_Initializers",
        typed_objects(vec![class("C_INIT_CreateSequentialPath", vec![("m_bCPPairs", yes()), ("m_PathParams", path)])]),
    )]));
    assert_eq!(at(&p, "m_Initializers[0].m_PathParams"), [2, 3]);
    assert!(matches!(p.renumber_points(&[(4, 9)]), Err(ValueError::PointsStay(s)) if s.len() == 2));
    p.renumber_points(&[(1, 11), (2, 12), (3, 13), (4, 14)]).unwrap();
    assert_eq!(at(&p, "m_Initializers[0].m_PathParams"), [12, 13]);

    // Neighbours have nothing between them, and must not get anything.
    let path = obj(vec![("m_nStartControlPointNumber", int(1)), ("m_nEndControlPointNumber", int(2))]);
    let mut p = read(definition(vec![(
        "m_Initializers",
        typed_objects(vec![class("C_INIT_CreateSequentialPath", vec![("m_bCPPairs", yes()), ("m_PathParams", path)])]),
    )]));
    assert!(matches!(p.renumber_points(&[(2, 9)]), Err(ValueError::PointsStay(s)) if s.len() == 2));
    assert_eq!(p.renumber_points(&[(1, 8), (2, 9)]), Ok(2));

    // An end below the first point is not one.
    let one = obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT_RANGE")), ("m_nControlPoint", int(4)), ("m_nControlPointRangeMax", int(2))]);
    let mut p = system(vec![class("C_OP_PositionLock", vec![("m_TransformInput", one)])]);
    let input = "m_Operators[0].m_TransformInput.m_nControlPoint";
    for (new, max) in [(3, 2), (0, 0), (5, 5)] {
        let old = at(&p, input)[0];
        p.renumber_points(&[(old, new)]).unwrap();
        assert_eq!(at(&p, input), [new]);
        let end: s2_kv3::Path = "m_Operators[0].m_TransformInput.m_nControlPointRangeMax".parse().unwrap();
        assert_eq!(p.document().get(&end).and_then(|n| n.as_i64()), Some(max), "to {new}");
    }
}

/// As the engine plays them: a path that is not stored ends at 1, a stored one without an end at 0.
#[test]
fn only_an_absent_path_has_the_end_of_its_owner() {
    let bolt = |more| class("C_OP_LightningSnapshotGenerator", [vec![("m_nCPSnapshot", int(2))], more].concat());
    let of = |more| read(definition(vec![("m_PreEmissionOperators", typed_objects(vec![bolt(more)]))]));
    let end = |p: &ParticleFile| {
        let f = p.system().functions(List::PreEmission)[0].function().unwrap().typed().unwrap();
        f.object("m_PathParams").unwrap().effective("m_nEndControlPointNumber").unwrap().value().cloned()
    };
    const END: &str = "m_PreEmissionOperators[0].m_PathParams.m_nEndControlPointNumber";

    let mut p = of(vec![]);
    assert_eq!((at(&p, END), end(&p)), (vec![1], Some(Value::Int(1))));
    assert_eq!(p.renumber_points(&[(1, 9)]), Ok(1));
    assert_eq!((at(&p, END), end(&p)), (vec![9], Some(Value::Int(9))));

    for path in [vec![], vec![("m_nStartControlPointNumber", int(3))]] {
        let mut p = of(vec![("m_PathParams", obj(path))]);
        assert_eq!((at(&p, END), end(&p)), (vec![0], Some(Value::Int(0))));
        assert_eq!(p.renumber_points(&[(0, 9)]).map(|n| n > 0), Ok(true));
        assert_eq!((at(&p, END), end(&p)), (vec![9], Some(Value::Int(9))));
    }

    // Changing something else in an absent path stores its end with it.
    let mut p = of(vec![]);
    let mut f = p.function_mut(List::PreEmission, 0).unwrap();
    let mut path = f.object("m_PathParams").unwrap();
    path.set("m_flBulge", &Value::Float(2.0)).unwrap();
    assert_eq!(path.as_ref().get("m_nEndControlPointNumber"), Ok(Some(Value::Int(1))));
    // Without it the stored path ends at 0, so 1 has to be written.
    path.reset("m_nEndControlPointNumber").unwrap();
    path.set("m_nEndControlPointNumber", &Value::Int(0)).unwrap();
    assert_eq!(path.as_ref().get("m_nEndControlPointNumber"), Ok(None));
    path.set("m_nEndControlPointNumber", &Value::Int(1)).unwrap();
    assert_eq!(path.as_ref().get("m_nEndControlPointNumber"), Ok(Some(Value::Int(1))));
    assert_eq!((at(&p, END), end(&p)), (vec![1], Some(Value::Int(1))));
}

/// A path that runs through the points between two ends.
fn path_file(class_name: &str, start: i64, end: i64) -> ParticleFile {
    let int64 = |v| Node::new(WireType::Int64, Val::Int(v));
    let path = obj(vec![("m_nStartControlPointNumber", int64(start)), ("m_nEndControlPointNumber", int64(end))]);
    read(definition(vec![("m_Initializers", typed_objects(vec![class(class_name, vec![("m_bCPPairs", yes()), ("m_PathParams", path)])]))]))
}

/// The result, or a panic of the test when it takes long.
fn soon<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn any_stored_numbers_are_read_at_once() {
    let ends = [i64::MIN, i32::MIN.into(), -1, 5, 63, 64, i32::MAX.into(), i64::MAX];
    for class_name in ["C_INIT_CreateSequentialPath", "C_INIT_CreateSequentialPathV2"] {
        for (a, b) in ends.iter().flat_map(|a| ends.map(|b| (*a, b))) {
            let mut p = path_file(class_name, a, b);
            let points = soon(move || {
                let points = p.system().points().unwrap_or_else(|e| panic!("{e}"));
                let _ = p.renumber_points(&[(5, 40)]);
                points
            });
            assert!(points.len() <= 66 && points.iter().all(|u| (0..64).contains(&u.point)), "{a} to {b}");
        }
    }
    for (a, b) in ends.iter().flat_map(|a| ends.map(|b| (*a, b))) {
        let int64 = |v| Node::new(WireType::Int64, Val::Int(v));
        let of = |name: &str, first: &str, last: &str| {
            let list = if name.starts_with("C_INIT") { "m_Initializers" } else { "m_PreEmissionOperators" };
            read(definition(vec![(list, typed_objects(vec![class(name, vec![(first, int64(a)), (last, int64(b))])]))]))
        };
        let files = [
            of("C_OP_SetChildControlPoints", "m_nFirstControlPoint", "m_nNumControlPoints"),
            of("C_INIT_CreateFromCPs", "m_nMinCP", "m_nMaxCP"),
            of("C_OP_SetControlPointPositionToRandomActiveCP", "m_nHeadLocationMin", "m_nHeadLocationMax"),
        ];
        for mut p in files {
            let points = p.system().points().unwrap();
            assert!(points.len() <= 70 && points.iter().all(|u| (0..64).contains(&u.point)), "{a} and {b}");
            let _ = p.renumber_points(&[(5, 40)]);
        }
    }
}

#[test]
fn a_path_past_the_last_point_stays_when_its_points_move() {
    // Every number past 63 is the last point, so nothing consecutive can be named instead.
    let mut p = path_file("C_INIT_CreateSequentialPath", 60, 100);
    assert_eq!(at(&p, "m_Initializers[0].m_PathParams"), [61, 62, 63]);
    for point in 60..64 {
        assert!(matches!(p.renumber_points(&[(point, 5)]), Err(ValueError::PointsStay(_))), "{point}");
    }
    assert_eq!(p.renumber_points(&[(5, 6)]), Ok(0));
}

#[test]
fn a_range_the_engine_cuts_or_counts_itself_stays() {
    let stays = |mut p: ParticleFile, from: i64| {
        let to: Vec<_> = (0..4).map(|i| (from + i, 20 + i)).filter(|(p, _)| *p < 64).collect();
        assert!(matches!(p.renumber_points(&to), Err(ValueError::PointsStay(_))), "{to:?}");
    };
    let many = |first, n| system(vec![class("C_OP_SetControlPointsToParticle", vec![("m_nFirstControlPoint", int(first)), ("m_nNumControlPoints", int(n))])]);
    let transform = |first, last| {
        let range = obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT_RANGE")), ("m_nControlPoint", int(first)), ("m_nControlPointRangeMax", int(last))]);
        system(vec![class("C_OP_PositionLock", vec![("m_TransformInput", range)])])
    };
    // Past the last point, before the first; just inside both all of it goes.
    for (mut p, cut) in [(many(61, 3), false), (many(61, 4), true), (transform(61, 63), false), (transform(61, 64), true)] {
        let first = uses(&p)[0].1;
        assert_eq!(uses(&p).iter().map(|u| u.1).collect::<Vec<_>>(), [61, 62, 63]);
        match cut {
            true => stays(p, first),
            false => assert_eq!(p.renumber_points(&[(61, 20), (62, 21), (63, 22)]), Ok(1)),
        }
    }
    stays(many(-1, 3), 0);
    stays(transform(-1, 2), 0);
    // A count taken while it plays.
    let dynamic = |count: Option<Node>| {
        let fields = [("m_nMinCP", int(1)), ("m_nMaxCP", int(3))].into_iter().chain(count.map(|c| ("m_nDynamicCPCount", c)));
        let create = class("C_INIT_CreateFromCPs", fields.collect());
        read(definition(vec![("m_nBehaviorVersion", int(12)), ("m_Initializers", typed_objects(vec![create]))]))
    };
    let point = obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(9))]);
    stays(dynamic(Some(point)), 1);
    stays(dynamic(Some(dbl(2.0))), 1);
    for literal in [None, Some(dbl(-1.0))] {
        let mut p = dynamic(literal);
        assert_eq!(p.renumber_points(&[(1, 20), (2, 21), (3, 22)]), Ok(1));
        assert_eq!(at(&p, "m_Initializers[0].m_nMinCP"), [20, 21, 22]);
    }
}

#[test]
fn a_point_the_function_always_takes_stays() {
    let mut p = read(definition(vec![("m_Constraints", typed_objects(vec![class("C_OP_WorldCollideConstraint", vec![])]))]));
    let Err(ValueError::PointsStay(stay)) = p.renumber_points(&[(0, 1)]) else { panic!() };
    assert_eq!((stay[0].path.to_string(), stay[0].place), ("m_Constraints[0]".to_owned(), PointPlace::Fixed));
    for bad in [(1, 64), (1, -1), (64, 1), (-1, 1)] {
        assert!(matches!(p.renumber_points(&[bad]), Err(ValueError::OutOfRange { .. })), "{bad:?}");
    }
    assert_eq!(p.renumber_points(&[(5, 6)]), Ok(0));
    // Below behavior version 3 a local axis is turned by point 0.
    for (version, local, want) in [(2, true, vec![0, 5]), (2, false, vec![5]), (3, true, vec![5])] {
        let local = Node::new(if local { WireType::True } else { WireType::False }, Val::None);
        let twist = class("C_OP_TwistAroundAxis", vec![("m_bLocalSpace", local), ("m_nControlPointNumber", int(5))]);
        let mut p = read(definition(vec![("m_nBehaviorVersion", int(version)), ("m_ForceGenerators", typed_objects(vec![twist]))]));
        let mut points: Vec<i64> = uses(&p).iter().map(|u| u.1).collect();
        points.sort_unstable();
        assert_eq!(points, want);
        assert_eq!(p.renumber_points(&[(0, 1)]).is_err(), want.contains(&0));
        assert_eq!(p.renumber_points(&[(5, 6)]), Ok(1));
    }
    let old = ParticleFile::read(&file(definition(vec![]), Version::V4, Format::Vpcf(61))).unwrap();
    assert!(old.system().points().is_err());
}

#[test]
fn points_become_one_only_when_asked() {
    let delta = obj(vec![("m_nType", s("PVEC_TYPE_CP_DELTA")), ("m_nControlPoint", int(3)), ("m_nDeltaControlPoint", int(4))]);
    let start = system(vec![class("C_OP_SetVec", vec![("m_InputValue", delta)])]);
    let points = |p: &ParticleFile| uses(p).iter().map(|u| u.1).collect::<Vec<_>>();
    let mut p = start.clone();
    assert_eq!(p.renumber_points(&[(3, 4)]), Err(ValueError::PointsMerge(3, 4, 4)));
    assert_eq!(p.renumber_points(&[(3, 9), (4, 9)]), Err(ValueError::PointsMerge(3, 4, 9)));
    assert_eq!(p.renumber_points(&[(3, 5), (3, 6)]), Err(ValueError::PointTwice(3, 5, 6)));
    assert_eq!(p.merge_points(&[(3, 5), (4, 5), (3, 6)]), Err(ValueError::PointTwice(3, 5, 6)));
    assert_eq!(p.document(), start.document());
    // Points nothing uses do not count, nor does the same pair twice.
    assert_eq!(p.renumber_points(&[(3, 5), (3, 5), (7, 4), (8, 4)]), Ok(1));
    assert_eq!(points(&p), [5, 4]);
    assert_eq!(p.merge_points(&[(5, 4)]), Ok(1));
    assert_eq!(points(&p), [4, 4]);
}

#[test]
fn a_bare_transform_stays_bare() {
    let mut p = read(definition(vec![("m_Constraints", typed_objects(vec![class("C_OP_ConstrainDistance", vec![("m_nControlPointNumber", int(6))])]))]));
    assert_eq!(uses(&p), [("m_Constraints[0].m_nControlPointNumber".to_owned(), 6, false, true)]);
    assert_eq!(p.renumber_points(&[(6, 0)]), Ok(1));
    let field: s2_kv3::Path = "m_Constraints[0].m_nControlPointNumber".parse().unwrap();
    assert_eq!(p.document().get(&field).and_then(|n| n.as_i64()), Some(0));
}

#[test]
fn a_field_that_is_turned_off_is_no_use() {
    let limited = |on: bool| {
        let mut m = vec![("m_nControlPointNumber", int(3))];
        if on {
            m.push(("m_bLocalCoords", yes()));
        }
        read(definition(vec![("m_Initializers", typed_objects(vec![class("C_INIT_NormalOffset", m)]))]))
    };
    assert_eq!(at(&limited(false), "m_Initializers[0].m_nControlPointNumber"), []);
    assert_eq!(at(&limited(true), "m_Initializers[0].m_nControlPointNumber"), [3]);
}

#[test]
fn references_get_new_names() {
    let mut p = ParticleFile::read(&file(sample(), Version::V4, Format::Vpcf(61))).unwrap();
    let before = p.write().unwrap();
    assert_eq!(p.rename_references(|_| None).unwrap(), 0);
    assert_eq!(p.rename_references(|_| Some(String::new())).unwrap(), 0);
    let bad = p.rename_references(|r| Some(if r.ends_with("child.vpcf") { "a\0b".to_owned() } else { format!("new/{r}") }));
    assert!(matches!(bad, Err(s2_particle::Error::NulInName(n)) if n == "a\0b"));
    assert_eq!(p.write().unwrap(), before);
    let n = p.rename_references(|r| (r == "particles/child.vpcf").then(|| "particles/mine/child.vpcf".to_owned())).unwrap();
    let back = ParticleFile::read(&p.write().unwrap()).unwrap();
    assert_eq!((n, back.system().children()[0].name()), (1, Some("particles/mine/child.vpcf")));
}

/// Text that looks like a file but has no resource flag.
fn unflagged(v: &Val, flagged: bool, out: &mut BTreeSet<String>) {
    let ends = [".vpcf", ".vtex", ".vmat", ".vmdl", ".vsnap", ".vpost"];
    match v {
        // The preview model is for the editor only.
        Val::String(s) if !flagged && ends.iter().any(|e| s.ends_with(e)) => drop(out.insert(s.clone())),
        Val::Object(m) => m.iter().filter(|(k, _)| k != "m_previewModel").for_each(|(k, n)| {
            let mut found = BTreeSet::new();
            unflagged(&n.value, n.flag.is_some(), &mut found);
            out.extend(found.into_iter().map(|f| if f.contains(": ") { f } else { format!("{k}: {f}") }));
        }),
        Val::Array(a) => a.iter().for_each(|n| unflagged(&n.value, n.flag.is_some(), out)),
        Val::Typed(t) => t.items.iter().for_each(|i| unflagged(i, t.flag.is_some(), out)),
        _ => {}
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_point_of_the_game_moves_away_and_back() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    let mut report = Report::default();
    let (mut moved, mut stay, mut absent) = (0usize, BTreeMap::<String, usize>::new(), 0usize);
    let mut loose = BTreeSet::new();
    let mut full = 0;
    corpus.for_each(&filter, |item| {
        let result = (|| {
            let mut p = ParticleFile::read(item.bytes).map_err(|e| e.to_string())?;
            unflagged(&p.document().root.value, false, &mut loose);
            p.upgrade().map_err(|e| e.to_string())?;
            let start = p.system().points().map_err(|e| e.to_string())?;
            let used: BTreeSet<i64> = start.iter().map(|u| u.point).collect();
            absent += start.iter().filter(|u| !u.stored).count();
            // Two files name all 64.
            let Some(free) = (0..64).rev().find(|n| !used.contains(n)) else {
                full += 1;
                return Ok(());
            };
            for &point in &used {
                let mut q = p.clone();
                match q.renumber_points(&[(point, free)]) {
                    Ok(_) => {}
                    Err(ValueError::PointsStay(s)) => {
                        if q.document().root != p.document().root || s.is_empty() {
                            return Err("a refusal changed the file".to_owned());
                        }
                        for u in s {
                            let class =
                                u.function().and_then(|(l, i)| Some(p.system().functions(l).get(i)?.function()?.class().to_owned())).unwrap_or_default();
                            *stay.entry(format!("{class} {:?}", u.place)).or_default() += 1;
                        }
                        continue;
                    }
                    Err(e) => return Err(e.to_string()),
                }
                moved += 1;
                let away: Vec<i64> = q.system().points().map_err(|e| e.to_string())?.iter().map(|u| u.point).collect();
                let want: Vec<i64> = start.iter().map(|u| if u.point == point { free } else { u.point }).collect();
                if away != want {
                    return Err(format!("{point} to {free}: {away:?} is not {want:?}"));
                }
                let mut back = q.write().and_then(|b| ParticleFile::read(&b)).map_err(|e| e.to_string())?;
                if let Some(e) = validate(&back, None).errors().next() {
                    return Err(format!("{point} to {free}: {e}"));
                }
                back.renumber_points(&[(free, point)]).map_err(|e| e.to_string())?;
                // What was absent is now stored as its default; without it nothing differs.
                for u in start.iter().filter(|u| u.point == point) {
                    let mut end = u.path.clone();
                    end.0.pop();
                    for path in [u.path.clone(), end.key("m_nControlPointRangeMax")] {
                        if back.document().get(&path).is_some() {
                            forget(&mut back, &p, &path)?;
                        }
                    }
                }
                if let Some(d) = first_difference(&back.document().root, &p.document().root) {
                    return Err(format!("{point} to {free} and back differs at {d}"));
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => report.pass("points"),
            Err(e) => report.fail("points", item.path, &e),
        }
        let renamed = (|| {
            let mut p = ParticleFile::read(item.bytes).map_err(|e| e.to_string())?;
            let names: Vec<String> = p.system().references().iter().map(|r| r.name.to_owned()).collect();
            let n = p.rename_references(|r| Some(format!("mine/{r}"))).map_err(|e| e.to_string())?;
            let mut back = p.write().and_then(|b| ParticleFile::read(&b)).map_err(|e| e.to_string())?;
            let listed = back.block(s2_resource::FourCC::RERL).map(s2_resource::rerl::read).transpose().map_err(|e| e.to_string())?.unwrap_or_default();
            if listed.iter().any(|r| !r.name.starts_with("mine/")) || listed.is_empty() != names.is_empty() {
                return Err("RERL lists other names".to_owned());
            }
            let now: Vec<String> = back.system().references().iter().map(|r| r.name.to_owned()).collect();
            if n != names.iter().filter(|r| !r.is_empty()).count() && !names.iter().any(|r| r.is_empty()) {
                return Err(format!("{n} of {} renamed", names.len()));
            }
            if now != names.iter().map(|r| format!("mine/{r}")).collect::<Vec<_>>() {
                return Err("a name did not change".to_owned());
            }
            back.rename_references(|r| r.strip_prefix("mine/").map(str::to_owned)).map_err(|e| e.to_string())?;
            let (start, end) =
                (ParticleFile::read(item.bytes).map_err(|e| e.to_string())?, back.write().and_then(|b| ParticleFile::read(&b)).map_err(|e| e.to_string())?);
            let rerl = |p: &ParticleFile| p.block(s2_resource::FourCC::RERL).map(<[u8]>::to_vec);
            match end.document().root == start.document().root && rerl(&end) == rerl(&start) {
                true => Ok(()),
                false => Err("another file after renaming back".to_owned()),
            }
        })();
        match renamed {
            Ok(()) => report.pass("references"),
            Err(e) => report.fail("references", item.path, &e),
        }
    });
    println!("{moved} points moved and back; {absent} uses are defaults of absent fields; {full} files name every point");
    println!("stay: {stay:#?}");
    assert!(loose.is_empty(), "files named without the flag: {loose:#?}");
    report.print();
    report.assert_all_pass();
}

/// Removes the outermost member on the way to `path` that the start does not have.
fn forget(p: &mut ParticleFile, start: &ParticleFile, path: &s2_kv3::Path) -> Result<(), String> {
    use s2_kv3::Seg;
    let mut at = s2_kv3::Path::root();
    let mut parent = Vec::new();
    for seg in path.segs() {
        match seg {
            Seg::Key(k) => at = at.key(k.as_str()),
            Seg::Index(i) => at = at.index(*i),
        }
        if start.document().get(&at).is_none() {
            let Seg::Key(k) = seg else { return Err(format!("{at} is no member")) };
            let d = p.definition_mut().map_err(|e| e.to_string())?;
            return reset(d, &parent, k);
        }
        parent.push(seg.clone());
    }
    Ok(())
}

fn reset(mut o: s2_particle::typed::ObjectMut<'_>, parent: &[s2_kv3::Seg], key: &str) -> Result<(), String> {
    use s2_kv3::Seg;
    match parent {
        [] => o.reset(key).map(drop).map_err(|e| e.to_string()),
        [Seg::Key(k), Seg::Index(i), rest @ ..] => reset(o.item(k, *i).map_err(|e| e.to_string())?, rest, key),
        [Seg::Key(k), rest @ ..] => reset(o.object(k).map_err(|e| e.to_string())?, rest, key),
        _ => Err("an index without a list".to_owned()),
    }
}

#[test]
fn a_value_set_by_hand_reads_as_a_use() {
    let mut p = ParticleFile::new().unwrap();
    p.insert_function(List::PreEmission, 0, "C_OP_SetSingleControlPointPosition").unwrap().set("m_nCP1", &Value::Int(6)).unwrap();
    assert_eq!(at(&p, "m_PreEmissionOperators[0].m_nCP1"), [6]);
}
