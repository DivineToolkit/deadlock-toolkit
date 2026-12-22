//! Functions turned off for a look at the rest.

mod common;

use std::sync::Arc;

use common::*;
use s2_particle::typed::ValueError;
use s2_particle::{List, ParticleFile};
use s2_particle_sim::{Attribute, Effect, EffectLimits, Options, Program, Sim, SimError, Tables};

const NO_SIZE: (List, usize) = (List::Initializers, 0);

fn two_sizes() -> ParticleFile {
    let inits = vec![init(Attribute::RADIUS, uniform(1.0, 9.0)), init(Attribute::ALPHA, uniform(0.0, 1.0))];
    effect(vec![("m_Emitters", arr(vec![burst(3.0)])), ("m_Initializers", arr(inits))])
}

fn disabled(p: &Program) -> Vec<bool> {
    p.report().functions.iter().map(|f| f.disabled).collect()
}

#[test]
fn a_function_turned_off_does_not_run() {
    let run = |p| Sim::new(Arc::new(p), Arc::new(Tables::substitute()), Options::seeded(1)).unwrap();
    let p = Program::build_without(&two_sizes(), &[NO_SIZE]).unwrap();
    assert_eq!(disabled(&p), [false, true, false]);
    let radius = p.definition().radius;
    let mut sim = run(p);
    sim.step(0.1);
    assert_eq!(sim.count(), 3);
    assert!((0..3).all(|i| sim.particles().float(Attribute::RADIUS, i) == radius));
    let mut none = run(Program::build_without(&two_sizes(), &[(List::Emitters, 0)]).unwrap());
    none.step(0.1);
    assert_eq!(none.count(), 0);
}

#[test]
fn what_is_not_there_cannot_be_turned_off() {
    let missing = Program::build_without(&two_sizes(), &[(List::Operators, 7)]);
    assert!(matches!(missing, Err(SimError::Value(ValueError::NoFunction { list: List::Operators, index: 7 }))));
}

#[test]
fn a_file_that_plays_twice_loses_it_once() {
    let child = || obj(vec![("m_ChildRef", res("child"))]);
    let files = [("parent", effect(vec![("m_Children", arr(vec![child(), child()]))])), ("child", two_sizes())];
    let load = |off: &[(usize, List, usize)]| {
        let mut asked = 0;
        let find = |name: &str| {
            asked += 1;
            files.iter().find(|(n, _)| *n == name).map(|(_, f)| f.clone())
        };
        Effect::load_without("parent", find, EffectLimits::default(), off).map(|e| (e, asked))
    };
    let (e, asked) = load(&[(2, List::Initializers, 1)]).unwrap();
    assert_eq!(e.systems().iter().map(|s| disabled(&s.program)).collect::<Vec<_>>(), [vec![], vec![false; 3], vec![false, false, true]]);
    assert_eq!(asked, 2);
    assert_eq!(e.systems()[2].asked_as, "child");
    assert!(matches!(load(&[(3, List::Initializers, 0)]), Err(SimError::NoSystem(3))));
}
