#![cfg(feature = "schema")]

mod common;

use std::collections::BTreeMap;

use common::*;
use s2_kv3::{Guid, Node, Val, Version, WireType};
use s2_particle::validate::{validate, Rule, Severity};
use s2_particle::{Format, ParticleFile};
use s2_testkit::{Corpus, Filter};

fn rules(root: Node, format: Format) -> Vec<(Rule, String)> {
    let p = ParticleFile::read(&file(root, Version::V5, format)).unwrap_or_else(|e| panic!("{e}"));
    validate(&p, None).problems.into_iter().map(|p| (p.rule, p.path.to_string())).collect()
}

fn ops(items: Vec<Node>) -> Node {
    definition(vec![("m_nBehaviorVersion", int(12)), ("m_Operators", typed_objects(items))])
}

#[test]
fn a_clean_file_has_no_problem() {
    let p = ParticleFile::read(&file(sample(), Version::V5, Format::CURRENT)).unwrap();
    assert_eq!(validate(&p, Some(&|_: &str| true)).problems, []);
}

#[test]
fn what_fails_the_whole_file_is_an_error() {
    assert_eq!(rules(ops(vec![class("C_OP_NotAClass", vec![])]), Format::CURRENT), [(Rule::UnknownClass, "m_Operators[0]".into())]);
    assert_eq!(rules(ops(vec![class("CParticleFunctionOperator", vec![])]), Format::CURRENT), [(Rule::UnknownClass, "m_Operators[0]".into())]);
    let unflagged = class("C_OP_RenderSprites", vec![("m_vecTexturesInput", typed_objects(vec![obj(vec![("m_hTexture", s("a.vtex"))])]))]);
    let root = definition(vec![("m_Renderers", typed_objects(vec![unflagged]))]);
    assert_eq!(rules(root, Format::CURRENT), [(Rule::Unflagged, "m_Renderers[0].m_vecTexturesInput[0].m_hTexture".into())]);
    assert_eq!(rules(sample(), Format::Unknown(Guid::GENERIC)), [(Rule::UnknownFormat, String::new())]);
    assert_eq!(rules(sample(), Format::Vpcf(60)), [(Rule::Unconvertible, String::new())]);
}

#[test]
fn what_the_engine_drops_is_an_error() {
    // Behavior 12 drops the old path initializer; a renderer in the operators is not run.
    let root = definition(vec![
        ("m_nBehaviorVersion", int(12)),
        ("m_Initializers", typed_objects(vec![class("C_INIT_CreateSequentialPath", vec![])])),
        ("m_Operators", typed_objects(vec![class("C_OP_RenderSprites", vec![])])),
    ]);
    assert_eq!(rules(root, Format::CURRENT), [(Rule::VersionGate, "m_Initializers[0]".into()), (Rule::WrongList, "m_Operators[0]".into())]);
    let disabled = ops(vec![class("C_OP_Decay", vec![("m_bDisableOperator", Node::new(WireType::True, Val::None))])]);
    let p = ParticleFile::read(&file(disabled, Version::V5, Format::CURRENT)).unwrap();
    let r = validate(&p, None);
    assert_eq!((r.problems[0].rule, r.problems[0].severity, r.is_clean()), (Rule::Disabled, Severity::Warning, true));
}

#[test]
fn control_points_and_misread_values() {
    let root = ops(vec![
        class("C_OP_NormalLock", vec![("m_nControlPointNumber", int(64))]),
        class(
            "C_OP_SetFloat",
            vec![
                ("m_nSetMethod", s("NOT_A_METHOD")),
                ("m_flOpStrength", obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(-2))])),
            ],
        ),
        class("C_OP_Decay", vec![("m_flEndCPGrowthTime", dbl(1.0))]),
    ]);
    let got = rules(root, Format::CURRENT);
    assert_eq!(
        got,
        [
            (Rule::ControlPoint, "m_Operators[0].m_nControlPointNumber".into()),
            (Rule::Misread, "m_Operators[1].m_nSetMethod".into()),
            (Rule::NegativeControlPoint, "m_Operators[1].m_flOpStrength.m_nControlPoint".into()),
            (Rule::UnknownField, "m_Operators[2].m_flEndCPGrowthTime".into()),
        ]
    );
}

#[test]
fn references_are_checked_against_the_callers_resolver() {
    let p = ParticleFile::read(&file(sample(), Version::V5, Format::CURRENT)).unwrap();
    let r = validate(&p, Some(&|name: &str| name.ends_with(".vtex")));
    let got: Vec<_> = r.problems.iter().map(|p| (p.rule, p.path.to_string())).collect();
    assert_eq!(got, [(Rule::Unresolved, "m_Children[0].m_ChildRef".to_owned())]);
}

#[test]
fn an_older_file_is_checked_as_converted() {
    // The 64 to 65 step consumes the stale keys: no warning for them after converting.
    let spiral = class("C_INIT_CreateSpiralSphere", vec![("m_nDensity", int(3)), ("m_nControlPointNumber", int(2))]);
    let root = definition(vec![("m_nBehaviorVersion", int(12)), ("m_Initializers", typed_objects(vec![spiral]))]);
    assert_eq!(rules(root.clone(), Format::Vpcf(64)), []);
    assert_eq!(rules(root, Format::CURRENT).len(), 2);
}

#[test]
#[ignore = "reads the installed game"]
fn the_games_own_files_have_no_error() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    let mut names = std::collections::BTreeSet::new();
    corpus.for_each(&filter, |item| {
        names.insert(item.path.trim_end_matches("_c").to_owned());
    });
    let mut by_rule: BTreeMap<String, usize> = BTreeMap::new();
    let mut examples: BTreeMap<String, String> = BTreeMap::new();
    let mut files = 0usize;
    corpus.for_each(&filter, |item| {
        let Ok(p) = ParticleFile::read(item.bytes) else { return };
        files += 1;
        // Particle references resolve against the game's particle files; others are not checked here.
        let resolve = |name: &str| !name.ends_with(".vpcf") || names.contains(name);
        for problem in validate(&p, Some(&resolve)).problems {
            let key = format!("{:?} {:?} {}", problem.severity, problem.rule, problem.message.split(':').next().unwrap_or(""));
            *by_rule.entry(key.clone()).or_default() += 1;
            examples.entry(key).or_insert_with(|| format!("{} {}", item.path, problem));
        }
    });
    println!("{files} files");
    for (k, n) in &by_rule {
        println!("{n:7} {k}\n          e.g. {}", examples[k]);
    }
    let errors: usize = by_rule.iter().filter(|(k, _)| k.starts_with("Error")).map(|(_, n)| n).sum();
    assert_eq!(errors, 0, "the game's own files have errors");
}

#[test]
fn a_gpu_system_drops_functions_without_a_gpu_version() {
    let system = |gpu: bool, op: &str| {
        let mut members = vec![("m_nBehaviorVersion", int(12)), ("m_Operators", typed_objects(vec![class(op, vec![])]))];
        if gpu {
            members.push(("m_bIsGPUParticleSystem", Node::new(WireType::True, Val::None)));
        }
        rules(definition(members), Format::CURRENT)
    };
    assert_eq!(system(true, "C_OP_AlphaDecay"), [(Rule::NotGpu, "m_Operators[0]".into())]);
    assert_eq!(system(true, "C_OP_Decay"), []);
    assert_eq!(system(false, "C_OP_AlphaDecay"), []);
}

#[test]
fn the_disabled_rule_starts_at_behavior_version_5() {
    let at = |version: i64| {
        let off = class("C_OP_Decay", vec![("m_bDisableOperator", Node::new(WireType::True, Val::None))]);
        rules(definition(vec![("m_nBehaviorVersion", int(version)), ("m_Operators", typed_objects(vec![off]))]), Format::CURRENT)
    };
    assert_eq!(at(5), [(Rule::Disabled, "m_Operators[0]".into())]);
    assert_eq!(at(4), []);
}

#[test]
fn control_point_63_is_the_last_one() {
    assert_eq!(rules(ops(vec![class("C_OP_NormalLock", vec![("m_nControlPointNumber", int(63))])]), Format::CURRENT), []);
}
