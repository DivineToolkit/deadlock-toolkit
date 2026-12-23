//! A whole effect: its file and all it starts, checked together.

use std::collections::HashMap;

use s2_kv3::{Path, Seg};

use super::{validate, Report, Severity};
use crate::typed::{FloatSource, ObjectRef, Value};
use crate::{Error, Function, ParticleFile, Result, System};

/// How deep children are followed. The game's deepest effect has 5 systems from top to bottom.
pub const MAX_EFFECT_DEPTH: usize = 64;

/// What is wrong between the files of an effect, with what a message needs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EffectRule {
    /// There is no file of this name: a child is left out, a substitute cannot take its place.
    Missing { name: String },
    /// The file is there and does not read.
    Unreadable { name: String, error: String },
    /// The files name each other in a circle: these, the first again after the last. The engine runs out of stack when
    /// it creates one of children; one through a fallback or replacement was not tried.
    Loop { files: Vec<String> },
    /// Nested past [`MAX_EFFECT_DEPTH`]; what is below is not checked.
    TooDeep { name: String },
    /// A function steers children of a group none of the children is in: it does nothing.
    GroupEmpty { group: i64 },
    /// A function steers only the first `served` children of a group, and the group has more.
    GroupFull { group: i64, children: Vec<usize>, served: usize },
}

/// One problem between files.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EffectProblem {
    pub severity: Severity,
    /// Position in [`EffectReport::files`].
    pub file: usize,
    /// Where in that file: the reference, or the function that steers.
    pub path: Path,
    pub rule: EffectRule,
}

/// One file of an effect, listed once however often it plays.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EffectFile {
    /// As first asked for.
    pub name: String,
    /// The file on its own.
    pub report: Report,
    /// Its functions that steer children by group.
    pub steering: Vec<Steering>,
    /// `m_nGroupID`: the group it is in as a child.
    pub group: i64,
}

/// A function that acts on the children of one group (`m_nChildGroupID`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Steering {
    pub path: Path,
    pub class: String,
    /// `None` when it is worked out while the effect plays.
    pub group: Option<i64>,
    /// Positions in `m_Children` it reaches. A child added to the group is reached too.
    pub children: Vec<usize>,
}

/// What [`validate_effect`] finds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct EffectReport {
    /// The effect first, then what it names, each file once.
    pub files: Vec<EffectFile>,
    /// Problems between files; those inside one are in its [`EffectFile::report`].
    pub problems: Vec<EffectProblem>,
    /// Systems that play, the effect itself and repeated children counted.
    pub systems: u64,
    /// Systems from the effect down to its deepest child.
    pub depth: usize,
}

impl EffectReport {
    /// No error in or between the files.
    pub fn is_clean(&self) -> bool {
        self.problems.iter().all(|p| p.severity != Severity::Error) && self.files.iter().all(|f| f.report.is_clean())
    }

    /// The problems between files that `before` does not have, such as those a change made.
    pub fn new_since<'a>(&'a self, before: &EffectReport) -> Vec<&'a EffectProblem> {
        let name = |r: &EffectReport, p: &EffectProblem| r.files.get(p.file).map(|f| key(&f.name));
        let mut old: Vec<_> = before.problems.iter().map(|p| (name(before, p), &p.rule)).collect();
        let is_new = |p: &&EffectProblem| {
            let this = (name(self, p), &p.rule);
            old.iter().position(|o| *o == this).map(|i| old.swap_remove(i)).is_none()
        };
        self.problems.iter().filter(is_new).collect()
    }

    /// The smallest group from 1 on that no function of this file steers and none of its children is in.
    pub fn free_group(&self, file: usize) -> i64 {
        let steering = self.files.get(file).into_iter().flat_map(|f| &f.steering).filter_map(|s| s.group);
        let taken: Vec<i64> = steering.chain(self.files.iter().map(|f| f.group)).collect();
        (1..).find(|g| !taken.contains(g)).unwrap_or(1)
    }
}

/// Checks the effect `name` and every particle file it names: children, fallbacks and replacements. `load` gives the
/// file of a name as stored, `None` when there is none, and is asked once for each. `exists` answers for all other
/// resources; without it they are not checked. Errs only when the effect's own file is missing or does not read.
///
/// Children that are turned off are not followed.
pub fn validate_effect(name: &str, load: impl FnMut(&str) -> Option<Result<ParticleFile>>, exists: Option<&dyn Fn(&str) -> bool>) -> Result<EffectReport> {
    let mut walk = Walk { load, exists, known: HashMap::new(), nodes: Vec::new(), stack: Vec::new(), report: EffectReport::default() };
    let first = match walk.file(name) {
        Ok(Some(i)) => i,
        Ok(None) => return Err(Error::NoFile(name.to_owned())),
        Err(e) => return Err(e),
    };
    walk.follow(first);
    walk.steering();
    (walk.report.systems, walk.report.depth) = walk.size(first, &mut HashMap::new());
    Ok(walk.report)
}

/// Names of one file differ at most in case and slashes.
fn key(name: &str) -> String {
    name.to_lowercase().replace('\\', "/")
}

struct Node {
    file: ParticleFile,
    /// Every name of a particle file in it, and the file; those of children that are off left out.
    links: Vec<(Path, String, Option<usize>)>,
    followed: bool,
}

impl Node {
    fn link(&self, path: &Path) -> Option<usize> {
        self.links.iter().find(|(p, ..)| p == path).and_then(|l| l.2)
    }

    fn named(&self, field: &str) -> Option<usize> {
        self.link(&Path::root().key(field))
    }

    /// The children that are on: position in the list and file.
    fn children(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.links.iter().filter_map(|(p, _, to)| Some((child_of(p)?, (*to)?)))
    }
}

/// The child whose reference this is.
fn child_of(path: &Path) -> Option<usize> {
    match path.segs() {
        [Seg::Key(list), Seg::Index(i), Seg::Key(k)] if list == "m_Children" && k == "m_ChildRef" => Some(*i),
        _ => None,
    }
}

struct Walk<'a, F> {
    load: F,
    exists: Option<&'a dyn Fn(&str) -> bool>,
    known: HashMap<String, Option<usize>>,
    /// As in the report's files.
    nodes: Vec<Node>,
    stack: Vec<usize>,
    report: EffectReport,
}

impl<F: FnMut(&str) -> Option<Result<ParticleFile>>> Walk<'_, F> {
    fn file(&mut self, name: &str) -> Result<Option<usize>> {
        if let Some(known) = self.known.get(&key(name)) {
            return Ok(*known);
        }
        self.known.insert(key(name), None);
        let Some(file) = (self.load)(name) else { return Ok(None) };
        let mut file = file?;
        // Particle files are followed, not asked for here.
        let exists = self.exists;
        let resolve = move |n: &str| is_particle(n) || exists.is_none_or(|e| e(n));
        let report = validate(&file, exists.is_some().then_some(&resolve as &dyn Fn(&str) -> bool));
        // One that has no conversion says so in its report.
        let _ = file.upgrade();
        let group = file.system().get("m_nGroupID").and_then(|n| n.as_i64()).unwrap_or(0);
        let i = self.nodes.len();
        self.known.insert(key(name), Some(i));
        self.nodes.push(Node { file, links: Vec::new(), followed: false });
        self.report.files.push(EffectFile { name: name.to_owned(), report, steering: Vec::new(), group });
        Ok(Some(i))
    }

    fn problem(&mut self, severity: Severity, file: usize, path: Path, rule: EffectRule) {
        self.report.problems.push(EffectProblem { severity, file, path, rule });
    }

    fn follow(&mut self, i: usize) {
        let Some(node) = self.nodes.get_mut(i).filter(|n| !n.followed) else { return };
        node.followed = true;
        let names = names(&node.file.system());
        self.stack.push(i);
        for (path, name, off) in names {
            let to = match self.file(&name) {
                Ok(to) => to,
                Err(e) => {
                    self.problem(if off { Severity::Warning } else { Severity::Error }, i, path, EffectRule::Unreadable { name, error: e.to_string() });
                    continue;
                }
            };
            match to {
                None => self.problem(if off { Severity::Warning } else { Severity::Error }, i, path.clone(), EffectRule::Missing { name: name.clone() }),
                Some(_) if off => continue,
                Some(to) => {
                    if let Some(at) = self.stack.iter().position(|s| *s == to) {
                        let files = self.stack.iter().skip(at).filter_map(|s| self.report.files.get(*s)).map(|f| f.name.clone()).collect();
                        self.problem(Severity::Error, i, path, EffectRule::Loop { files });
                        continue;
                    }
                    if self.stack.len() >= MAX_EFFECT_DEPTH {
                        self.problem(Severity::Error, i, path, EffectRule::TooDeep { name });
                        continue;
                    }
                    self.follow(to);
                }
            }
            if let Some(node) = self.nodes.get_mut(i) {
                node.links.push((path, name, to));
            }
        }
        self.stack.pop();
    }

    /// The file that plays where this one is named: as in the engine its replacement, or its fallback when that has no
    /// count to reach.
    fn plays(&self, i: usize) -> usize {
        let mut at = self.nodes.get(i).and_then(|n| n.named("m_hReferenceReplacement")).unwrap_or(i);
        for _ in 0..MAX_EFFECT_DEPTH {
            let reached = |n: &&Node| n.file.system().get("m_nFallbackMaxCount").and_then(|c| c.as_i64()).unwrap_or(-1) <= 0;
            match self.nodes.get(at).filter(reached).and_then(|n| n.named("m_hFallback")) {
                Some(other) => at = other,
                None => break,
            }
        }
        at
    }

    /// How many systems play for a file, and how deep. No circle is among the links.
    fn size(&self, i: usize, known: &mut HashMap<usize, (u64, usize)>) -> (u64, usize) {
        let i = self.plays(i);
        if let Some(known) = known.get(&i) {
            return *known;
        }
        let (mut systems, mut depth) = (1u64, 1);
        for (_, child) in self.nodes.get(i).into_iter().flat_map(Node::children) {
            let below = self.size(child, known);
            (systems, depth) = (systems.saturating_add(below.0), depth.max(below.1 + 1));
        }
        known.insert(i, (systems, depth));
        (systems, depth)
    }

    fn steering(&mut self) {
        let mut found = Vec::new();
        for (i, node) in self.nodes.iter().enumerate() {
            let children: Vec<(usize, i64)> = node.children().filter_map(|(at, to)| Some((at, self.report.files.get(self.plays(to))?.group))).collect();
            let system = node.file.system();
            for f in system.all_functions().into_iter().filter(|f| !is_off(f, &system)) {
                if let Some((group, served)) = f.typed().ok().and_then(group_of) {
                    let children = children.iter().filter(|c| group.is_none_or(|g| g == c.1)).map(|c| c.0).collect();
                    found.push((i, Steering { path: f.path(), class: f.class().to_owned(), group, children }, served));
                }
            }
        }
        for (i, s, served) in found {
            // A system without children is often one that had some; what steers them does no harm.
            let alone = self.nodes.get(i).is_none_or(|n| n.children().next().is_none());
            if let Some(group) = s.group.filter(|_| !alone) {
                if s.children.is_empty() {
                    self.problem(Severity::Warning, i, s.path.clone(), EffectRule::GroupEmpty { group });
                } else if let Some(served) = served.filter(|n| *n < s.children.len()) {
                    self.problem(Severity::Warning, i, s.path.clone(), EffectRule::GroupFull { group, children: s.children.clone(), served });
                }
            }
            if let Some(f) = self.report.files.get_mut(i) {
                f.steering.push(s);
            }
        }
    }
}

fn is_particle(name: &str) -> bool {
    key(name).ends_with(".vpcf")
}

/// Every particle file a system names, and whether it is that of a child that is off.
fn names(system: &System<'_>) -> Vec<(Path, String, bool)> {
    let children = system.children();
    let drops = system.behavior_version() >= 5;
    let off = |path: &Path| {
        let child = child_of(path).and_then(|i| children.get(i));
        drops && child.and_then(|c| c.get("m_bDisableChild")).and_then(|n| n.as_bool()).unwrap_or(false)
    };
    let references = system.references().into_iter().filter(|r| is_particle(r.name));
    references.map(|r| (r.path.clone(), r.name.to_owned(), off(&r.path))).collect()
}

fn is_off(f: &Function<'_>, system: &System<'_>) -> bool {
    system.behavior_version() >= 5 && f.get("m_bDisableOperator").and_then(|n| n.as_bool()).unwrap_or(false)
}

/// The group a function steers, and how many of it at most.
fn group_of(o: ObjectRef<'_>) -> Option<(Option<i64>, Option<usize>)> {
    let value = |name: &str| o.effective(name).ok()?.value().cloned();
    let group = match value("m_nChildGroupID")? {
        Value::Int(g) => Some(g),
        Value::FloatInput(f) => match f.source {
            FloatSource::Literal(v) => Some(v as i64),
            _ => None,
        },
        _ => return None,
    };
    let counts = match o.class().name {
        "C_OP_SetPerChildControlPoint" | "C_OP_SetPerChildControlPointFromAttribute" => value("m_bNumBasedOnParticleCount") != Some(Value::Bool(true)),
        "C_OP_SetParentControlPointsToChildCP" => true,
        _ => false,
    };
    let served = match value("m_nNumControlPoints") {
        Some(Value::Int(n)) if counts => Some(usize::try_from(n).unwrap_or(0)),
        _ => None,
    };
    Some((group, served))
}
