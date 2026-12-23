//! Whole effects checked: hand-made cases and every effect of the installed game.
//!
//! cargo test -p s2-particle --release --all-features --test effect_check -- --ignored --nocapture
#![cfg(feature = "schema")]

mod common;

use std::collections::{BTreeMap, HashMap, HashSet};

use common::*;
use s2_kv3::{Node, Val, Version, WireType};
use s2_particle::validate::{validate_effect, EffectReport, EffectRule, Severity, MAX_EFFECT_DEPTH};
use s2_particle::{Error, Format, List, ParticleFile};
use s2_testkit::{Corpus, Filter};

fn read(root: Node) -> ParticleFile {
    ParticleFile::read(&file(root, Version::V5, Format::CURRENT)).unwrap_or_else(|e| panic!("{e}"))
}

fn yes() -> Node {
    Node::new(WireType::True, Val::None)
}

fn child(name: &str) -> Node {
    obj(vec![("m_ChildRef", res(name))])
}

fn system(mut members: Vec<(&str, Node)>, children: &[&str]) -> ParticleFile {
    members.insert(0, ("m_nBehaviorVersion", int(12)));
    members.push(("m_Children", arr(children.iter().map(|c| child(c)).collect())));
    read(definition(members))
}

fn check(files: &[(&str, ParticleFile)]) -> EffectReport {
    let load = |name: &str| files.iter().find(|(n, _)| *n == name).map(|(_, f)| Ok(f.clone()));
    validate_effect(files[0].0, load, None).unwrap_or_else(|e| panic!("{e}"))
}

/// File, path and rule of each problem.
fn found(r: &EffectReport) -> Vec<(&str, String, &EffectRule)> {
    r.problems.iter().map(|p| (r.files[p.file].name.as_str(), p.path.to_string(), &p.rule)).collect()
}

#[test]
fn files_are_checked_once_and_systems_counted_each_time() {
    let r = check(&[("a.vpcf", system(vec![], &["b.vpcf", "B.vpcf", "c.vpcf"])), ("b.vpcf", system(vec![], &["c.vpcf"])), ("c.vpcf", system(vec![], &[]))]);
    assert_eq!(r.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["a.vpcf", "b.vpcf", "c.vpcf"]);
    assert_eq!((r.systems, r.depth, r.is_clean()), (6, 3, true));
}

#[test]
fn a_hole_is_named_where_it_is() {
    let off = obj(vec![("m_ChildRef", res("off.vpcf")), ("m_bDisableChild", yes())]);
    let root = read(definition(vec![
        ("m_nBehaviorVersion", int(12)),
        ("m_Children", arr(vec![child("b.vpcf"), child("gone.vpcf"), off])),
        ("m_hFallback", res("low.vpcf")),
        ("m_nFallbackMaxCount", int(3)),
    ]));
    let r = check(&[("a.vpcf", root), ("b.vpcf", system(vec![], &[]))]);
    let missing = |name: &str| EffectRule::Missing { name: name.to_owned() };
    let (gone, off, low) = (missing("gone.vpcf"), missing("off.vpcf"), missing("low.vpcf"));
    let mut all = found(&r);
    all.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(
        all,
        [("a.vpcf", "m_Children[1].m_ChildRef".into(), &gone), ("a.vpcf", "m_Children[2].m_ChildRef".into(), &off), ("a.vpcf", "m_hFallback".into(), &low)]
    );
    // What does not play may be missing.
    assert_eq!(r.problems.iter().filter(|p| p.severity == Severity::Warning).count(), 1);
    assert_eq!((r.systems, r.is_clean()), (2, false));
    let load = |_: &str| None;
    assert!(matches!(validate_effect("a.vpcf", load, None), Err(Error::NoFile(n)) if n == "a.vpcf"));
}

#[test]
fn a_file_that_does_not_read_is_a_problem_of_its_parent() {
    let root = system(vec![], &["b.vpcf"]);
    let load = |name: &str| Some(if name == "a.vpcf" { Ok(root.clone()) } else { ParticleFile::read(b"nothing") });
    let r = validate_effect("a.vpcf", load, None).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(found(&r)[..], [("a.vpcf", _, EffectRule::Unreadable { name, .. })] if name == "b.vpcf"), "{r:?}");
}

#[test]
fn circles_are_found_and_end() {
    let own = check(&[("a.vpcf", system(vec![], &["a.vpcf", "a.vpcf"]))]);
    assert_eq!(found(&own)[0], ("a.vpcf", "m_Children[0].m_ChildRef".into(), &EffectRule::Loop { files: vec!["a.vpcf".into()] }));
    assert_eq!((own.problems.len(), own.systems), (2, 1));
    let r = check(&[
        ("a.vpcf", system(vec![], &["b.vpcf"])),
        ("b.vpcf", system(vec![], &["c.vpcf", "d.vpcf"])),
        ("c.vpcf", system(vec![("m_hFallback", res("b.vpcf"))], &[])),
        ("d.vpcf", system(vec![], &[])),
    ]);
    assert_eq!(found(&r), [("c.vpcf", "m_hFallback".into(), &EffectRule::Loop { files: vec!["b.vpcf".into(), "c.vpcf".into()] })]);
    assert_eq!(r.systems, 4);
}

#[test]
fn a_chain_without_end_ends() {
    // Every file names the next.
    let load = |name: &str| {
        let n: usize = name.trim_end_matches(".vpcf").parse().unwrap_or(0);
        let next = format!("{}.vpcf", n + 1);
        Some(Ok(system(vec![], &[&next, &next])))
    };
    let r = validate_effect("0.vpcf", load, None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((r.depth, r.files.len()), (MAX_EFFECT_DEPTH, MAX_EFFECT_DEPTH + 1));
    assert!(r.problems.iter().all(|p| matches!(p.rule, EffectRule::TooDeep { .. })) && !r.is_clean());
}

fn steer(class_name: &str, mut fields: Vec<(&str, Node)>, group: i64) -> Node {
    fields.push(("m_nChildGroupID", int(group)));
    class(class_name, fields)
}

#[test]
fn groups_that_are_empty_or_too_large_are_told() {
    let two = |group| steer("C_OP_SetPerChildControlPoint", vec![("m_nNumControlPoints", int(2))], group);
    let off = steer("C_OP_SetPerChildControlPoint", vec![("m_bDisableOperator", yes())], 5);
    let root = |children: &[&str]| system(vec![("m_Operators", typed_objects(vec![two(0), two(3), off.clone()]))], children);
    let files = |children: &[&str]| [("a.vpcf", root(children)), ("b.vpcf", system(vec![], &[])), ("g.vpcf", system(vec![("m_nGroupID", int(3))], &[]))];
    let few = check(&files(&["b.vpcf", "b.vpcf"]));
    assert_eq!(found(&few), [("a.vpcf", "m_Operators[1]".into(), &EffectRule::GroupEmpty { group: 3 })]);
    let more = check(&files(&["b.vpcf", "g.vpcf", "b.vpcf", "b.vpcf"]));
    let full = EffectRule::GroupFull { group: 0, children: vec![0, 2, 3], served: 2 };
    assert_eq!(found(&more), [("a.vpcf", "m_Operators[0]".into(), &full)]);
    assert!(more.is_clean());
    assert_eq!(more.new_since(&few).len(), 1);
    assert_eq!(more.new_since(&more), Vec::<&_>::new());
    let steering: Vec<_> = more.files[0].steering.iter().map(|s| (s.group, s.children.clone())).collect();
    assert_eq!(steering, [(Some(0), vec![0, 2, 3]), (Some(3), vec![1])]);
    assert_eq!((more.free_group(0), few.free_group(0)), (1, 1));
    // Nothing to steer is no problem.
    assert_eq!(check(&files(&[])).problems, []);
}

#[test]
fn what_a_replacement_plays_counts() {
    let r = check(&[
        ("a.vpcf", system(vec![], &["b.vpcf"])),
        ("b.vpcf", system(vec![("m_hReferenceReplacement", res("c.vpcf"))], &[])),
        ("c.vpcf", system(vec![], &["d.vpcf", "d.vpcf"])),
        ("d.vpcf", system(vec![], &[])),
    ]);
    assert_eq!((r.systems, r.depth, r.files.len()), (4, 3, 4));
}

#[test]
fn new_problems_are_told_from_old_ones_wherever_they_move() {
    use s2_particle::validate::validate;
    let bad = |n: i64| class("C_OP_NormalLock", vec![("m_nControlPointNumber", int(n))]);
    let of = |ops: Vec<Node>| validate(&system(vec![("m_Operators", typed_objects(ops))], &[]), None);
    let before = of(vec![bad(64)]);
    let after = of(vec![class("C_OP_Decay", vec![]), bad(64), bad(65), bad(64)]);
    let new = after.new_since(&before);
    assert_eq!(new.iter().map(|p| p.function()).collect::<Vec<_>>(), [Some((List::Operators, 2)), Some((List::Operators, 3))]);
}

#[test]
#[ignore = "reads the installed game"]
fn every_effect_of_the_game_passes() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    let mut files = HashMap::new();
    corpus.for_each(&filter, |item| {
        let p = ParticleFile::read(item.bytes).unwrap_or_else(|e| panic!("{}: {e}", item.path));
        files.insert(item.path.trim_end_matches("_c").to_owned(), p);
    });
    let children: HashSet<&str> = files.values().flat_map(|f| f.system().children()).filter_map(|c| c.name()).collect();
    let (mut all, mut roots, mut most, mut deepest) = (0usize, 0usize, (0, ""), 0);
    let mut rules: BTreeMap<String, usize> = BTreeMap::new();
    let mut dirty = Vec::new();
    for name in files.keys() {
        let r = validate_effect(name, |n| files.get(n).cloned().map(Ok), None).unwrap_or_else(|e| panic!("{name}: {e}"));
        all += 1;
        roots += usize::from(!children.contains(name.as_str()));
        most = most.max((r.systems, name));
        deepest = deepest.max(r.depth);
        for p in r.problems.iter().filter(|p| p.file == 0) {
            let rule = format!("{:?}", p.rule);
            *rules.entry(format!("{:?} {}", p.severity, rule.split(' ').next().unwrap_or(&rule))).or_default() += 1;
            println!("{:?} {name} {} {rule}", p.severity, p.path);
        }
        if !r.is_clean() {
            dirty.push(name);
        }
    }
    println!("{all} effects, {roots} of them no child of another; most systems {most:?}, deepest {deepest}; {rules:?}");
    assert_eq!((all, dirty), (files.len(), vec![]));
}
