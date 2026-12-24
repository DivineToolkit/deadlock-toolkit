//! An effect with everything it starts: which systems it has, and how a simulation of all of them begins.

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;

use s2_kv3::Path;
use s2_particle::snapshot::Snapshot;
use s2_particle::typed::Value;
use s2_particle::{Child as Stored, List, ParticleFile};

use crate::error::SimError;
use crate::op::ClassDef;
use crate::ops::REGISTRY;
use crate::program::{latest, without, Program};
use crate::report::Reason;
use crate::start::{self, Start};
use crate::step::{Options, Seed, Sim};
use crate::tables::Tables;
use crate::tree::{Child, Place};
use crate::usage::PointKind;

/// How far [`Effect::load`] goes. The engine has no such limits. Change the fields of the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct EffectLimits {
    pub max_systems: usize,
    /// Systems from the effect down to its deepest child.
    pub max_depth: usize,
}

impl Default for EffectLimits {
    fn default() -> Self {
        EffectLimits { max_systems: 256, max_depth: 32 }
    }
}

/// One system of an effect.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct EffectSystem {
    /// What the parent asked for; another file than `name` when a replacement or fallback plays.
    pub asked_as: String,
    /// The file that plays, by the name it was asked for.
    pub name: String,
    pub program: Arc<Program>,
    /// Position in [`Effect::systems`]; `None` for the effect itself.
    pub parent: Option<usize>,
    /// Position in the parent's `m_Children`.
    pub child: usize,
    /// Seconds after the parent's own start; not used by one only for the endcap.
    pub delay: f32,
    /// Starts only when its parent is stopped with an endcap.
    pub endcap_only: bool,
    /// What creation goes through, those that do not play included: they count for the seeds.
    children: Vec<Option<usize>>,
    snapshot: Option<Arc<Snapshot>>,
}

/// An effect and everything it starts, compiled.
#[derive(Debug, Clone)]
pub struct Effect {
    systems: Vec<EffectSystem>,
    missing: Vec<String>,
}

impl Effect {
    /// Compiles the effect `name` and its children. `load` gives the file of a name as it stands in the files, and is
    /// asked once for each. A child it does not have, or that cannot be read, is left out and named in
    /// [`missing`](Effect::missing).
    ///
    /// As in the engine another file can take a system's place: its `m_hReferenceReplacement`, and its `m_hFallback` when
    /// `m_nFallbackMaxCount` is 0 or less, which by the default settings of the game counts as reached.
    pub fn load(name: &str, load: impl FnMut(&str) -> Option<ParticleFile>, limits: EffectLimits) -> Result<Effect, SimError> {
        Effect::load_with(name, load, limits, REGISTRY)
    }

    /// The same with these classes.
    pub fn load_with(name: &str, load: impl FnMut(&str) -> Option<ParticleFile>, limits: EffectLimits, registry: &[&ClassDef]) -> Result<Effect, SimError> {
        Loader { load, limits, registry, off: &[], files: HashMap::new(), effect: Effect { systems: Vec::new(), missing: Vec::new() } }.load(name)
    }

    /// The effect with functions turned off: by position in [`systems`](Effect::systems), list and position in the list.
    /// A file that plays twice loses them only where they are named. See [`Program::build_without`].
    pub fn load_without(
        name: &str,
        load: impl FnMut(&str) -> Option<ParticleFile>,
        limits: EffectLimits,
        off: &[(usize, List, usize)],
    ) -> Result<Effect, SimError> {
        let effect = Effect { systems: Vec::new(), missing: Vec::new() };
        let effect = Loader { load, limits, registry: REGISTRY, off, files: HashMap::new(), effect }.load(name)?;
        match off.iter().find(|(system, ..)| *system >= effect.systems.len()) {
            Some((system, ..)) => Err(SimError::NoSystem(*system)),
            None => Ok(effect),
        }
    }

    /// Reads the snapshots its systems come with. `load` gives the one of a name and is asked once for each; those it does
    /// not have are named in [`missing`](Effect::missing). Without them, what starts from a snapshot does not start.
    #[must_use]
    pub fn with_snapshots(mut self, mut load: impl FnMut(&str) -> Option<Arc<Snapshot>>) -> Effect {
        let mut known: HashMap<String, Option<Arc<Snapshot>>> = HashMap::new();
        for system in &mut self.systems {
            let Some((name, _)) = &system.program.definition().snapshot else { continue };
            system.snapshot = match known.get(name) {
                Some(s) => s.clone(),
                None => {
                    let snapshot = load(name);
                    if snapshot.is_none() {
                        self.missing.push(name.clone());
                    }
                    known.entry(name.clone()).or_insert(snapshot).clone()
                }
            };
        }
        self
    }

    /// The effect first, then its children, each followed by its own.
    pub fn systems(&self) -> &[EffectSystem] {
        &self.systems
    }

    /// Children and snapshots there is no file for, or none that can be read.
    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    /// What system `i` asks for beyond its functions and does not get, now that its children play.
    pub fn reasons(&self, i: usize) -> impl Iterator<Item = &Reason> {
        const PLAYED: [&str; 3] = ["m_Children", "m_hFallback", "m_hReferenceReplacement"];
        let system = self.systems.get(i);
        let has_snapshot = system.is_some_and(|s| s.snapshot.is_some());
        let done = move |field: &str| PLAYED.contains(&field) || has_snapshot && field == "m_hSnapshot";
        let reasons = system.map(|s| &s.program.report().system);
        reasons.into_iter().flatten().filter(move |r| !matches!(r, Reason::Field { field } if done(field)))
    }

    /// Whether every system runs as in the game; see [`Sim::is_exact`] for the tables, and
    /// [`SystemReport::rounding`](crate::SystemReport::rounding) for the last digits.
    pub fn is_exact(&self) -> bool {
        self.missing.is_empty() && self.systems.iter().enumerate().all(|(i, s)| s.program.report().runs_exactly() && self.reasons(i).next().is_none())
    }

    /// The control points a player without the game starts the effect with, from the configuration of this name in the
    /// effect's own file: else `game`, else `preview`, as the game picks. Without a name it is `preview`.
    ///
    /// Set them with [`Sim::set_point`] before the first step, except those of [`Origin::Unknown`](crate::Origin::Unknown).
    pub fn start(&self, configuration: Option<&str>) -> Start {
        let systems: Vec<_> = self.systems.iter().map(|s| (&*s.program, s.parent)).collect();
        start::start(&systems, configuration)
    }

    /// Which control points systems set for their children, and for which of them. A point a system sets for itself
    /// reaches all systems below it too and is not listed: `reads` and `sets` of the reports tell.
    pub fn child_points(&self) -> Vec<ChildPoint> {
        let mut out = Vec::new();
        for (system, s) in self.systems.iter().enumerate() {
            let children = || self.systems.iter().enumerate().filter(move |(_, c)| c.parent == Some(system));
            for f in s.program.report().functions.iter().filter(|f| !f.disabled) {
                for u in f.points.iter().filter(|u| u.of_children && u.sets) {
                    let of_group = children().filter(|(_, c)| u.group.is_none_or(|g| g == c.program.definition().group));
                    out.extend(of_group.take(u.at_most.unwrap_or(usize::MAX)).map(|(child, _)| ChildPoint {
                        system,
                        function: f.path.clone(),
                        child,
                        point: u.point,
                        kind: u.kind,
                    }));
                }
            }
        }
        out
    }

    /// A simulation of the whole effect. [`Sim::systems`] gives each system in the order of [`systems`](Effect::systems).
    pub fn play(&self, tables: Arc<Tables>, options: Options) -> Result<Sim, SimError> {
        self.create(0, &tables, options, options.seed)
    }

    // `38B80`
    fn create(&self, i: usize, tables: &Arc<Tables>, options: Options, seed: Seed) -> Result<Sim, SimError> {
        let Some(system) = self.systems.get(i) else { return Err(SimError::NoFile(String::new())) };
        let (mut seed, mut children) = (seed, Vec::new());
        for entry in &system.children {
            seed = next_seed(seed);
            let Some(below) = entry else { continue };
            let own = match (seed, options.seed) {
                // Each system has its own address; numbers that follow the effect's stand for them.
                (Seed::Unseeded(_), Seed::Unseeded(n)) => Seed::Unseeded(n.wrapping_add((*below as u32).wrapping_mul(APART))),
                (seed, _) => seed,
            };
            let mut child = self.create(*below, tables, options, own)?;
            let ahead = (children.len() + 1).wrapping_mul(child.program().definition().max_particles);
            child.cx.random.reserve(ahead);
            children.push(Child::new(child));
        }
        let place = Place { system: i, endcap_only: system.endcap_only, delay: system.delay };
        let mut sim = Sim::with_children(Arc::clone(&system.program), Arc::clone(tables), Options { seed, ..options }, place, children)?;
        sim.cx.time.current = if system.endcap_only {
            f32::MIN
        } else if system.parent.is_some_and(|p| system.delay == 0.0 && self.systems.get(p).is_some_and(|p| p.program.delays_children)) {
            -f32::EPSILON
        } else {
            0.0 - system.delay
        };
        // The children have theirs by now, and lose it to the parent's at the same point.
        if let (Some(snapshot), Some((_, point))) = (&system.snapshot, &system.program.definition().snapshot) {
            sim.set_snapshot(*point, Some(Arc::clone(snapshot)));
        }
        Ok(sim)
    }
}

/// Between the numbers of unseeded systems; odd, so that 4096 of them start at different places of the table.
const APART: u32 = 2819;

fn next_seed(seed: Seed) -> Seed {
    match seed {
        Seed::Explicit(s) => NonZeroU32::new(s.get().wrapping_add(129)).map_or(Seed::Unseeded(0), Seed::Explicit),
        seed => seed,
    }
}

/// A file, compiled, and what it names.
struct Loaded {
    program: Arc<Program>,
    children: Vec<Entry>,
    replacement: Option<String>,
    fallback: Option<String>,
    /// Kept only when functions may be turned off.
    source: Option<ParticleFile>,
}

struct Entry {
    name: String,
    child: usize,
    delay: f32,
    endcap_only: bool,
    disabled: bool,
}

/// A control point one system sets for one of its children.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChildPoint {
    /// Positions in [`Effect::systems`], as is `child`.
    pub system: usize,
    /// The function that sets it: `m_Operators[2]`.
    pub function: Path,
    pub child: usize,
    pub point: usize,
    pub kind: PointKind,
}

struct Loader<'a, F> {
    load: F,
    limits: EffectLimits,
    registry: &'a [&'a ClassDef],
    off: &'a [(usize, List, usize)],
    files: HashMap<String, Option<Rc<Loaded>>>,
    effect: Effect,
}

impl<F: FnMut(&str) -> Option<ParticleFile>> Loader<'_, F> {
    fn load(mut self, name: &str) -> Result<Effect, SimError> {
        match self.add(name, None, 1)? {
            Some(_) => Ok(self.effect),
            None => Err(SimError::NoFile(name.to_owned())),
        }
    }

    fn file(&mut self, name: &str) -> Result<Option<Rc<Loaded>>, SimError> {
        if let Some(known) = self.files.get(name) {
            return Ok(known.clone());
        }
        let loaded = (self.load)(name).map(|f| read(&f, self.registry, !self.off.is_empty()).map(Rc::new)).transpose();
        self.files.insert(name.to_owned(), loaded.as_ref().map_or(None, Clone::clone));
        loaded
    }

    /// What plays for a name, and its own name.
    fn resolve(&mut self, name: &str) -> Result<Option<(String, Rc<Loaded>)>, SimError> {
        let Some(first) = self.file(name)? else { return Ok(None) };
        let (mut name, mut found) = (name.to_owned(), first);
        if let Some(other) = found.replacement.clone().filter(|n| *n != name) {
            let Some(file) = self.file(&other)? else { return Ok(None) };
            (name, found) = (other, file);
        }
        for _ in 0..self.limits.max_depth {
            let Some(other) = found.fallback.clone() else { break };
            let Some(file) = self.file(&other)? else { return Ok(None) };
            (name, found) = (other, file);
        }
        Ok(Some((name, found)))
    }

    fn add(&mut self, name: &str, below: Option<(usize, &Entry)>, depth: usize) -> Result<Option<usize>, SimError> {
        if depth > self.limits.max_depth {
            return Err(SimError::TooDeep(self.limits.max_depth));
        }
        let asked_as = name.to_owned();
        let found = match self.resolve(name) {
            // Only the effect itself has to be readable.
            Err(_) if below.is_some() => None,
            found => found?,
        };
        let Some((name, file)) = found else {
            if !self.effect.missing.iter().any(|m| m == name) {
                self.effect.missing.push(name.to_owned());
            }
            return Ok(None);
        };
        let at = self.effect.systems.len();
        if at >= self.limits.max_systems {
            return Err(SimError::TooManySystems(self.limits.max_systems));
        }
        let mut off = self.off.iter().filter(|(system, ..)| *system == at).map(|(_, list, index)| (*list, *index)).peekable();
        let program = match &file.source {
            Some(source) if off.peek().is_some() => Arc::new(Program::build_with(&without(source, off)?, self.registry)?),
            _ => Arc::clone(&file.program),
        };
        self.effect.systems.push(EffectSystem {
            asked_as,
            name,
            program,
            parent: below.map(|(parent, _)| parent),
            child: below.map_or(0, |(_, e)| e.child),
            delay: below.map_or(0.0, |(_, e)| e.delay),
            endcap_only: below.is_some_and(|(_, e)| e.endcap_only),
            children: Vec::new(),
            snapshot: None,
        });
        let mut children = Vec::with_capacity(file.children.len());
        for e in &file.children {
            children.push(if e.disabled { None } else { self.add(&e.name, Some((at, e)), depth + 1)? });
        }
        if let Some(system) = self.effect.systems.get_mut(at) {
            system.children = children;
        }
        Ok(Some(at))
    }
}

fn read(file: &ParticleFile, registry: &[&ClassDef], keep: bool) -> Result<Loaded, SimError> {
    let file = latest(file)?;
    let program = Program::build_with(&file, registry)?;
    let system = file.system();
    let object = system.typed()?;
    let named = |field: &str| match object.get(field) {
        Ok(Some(Value::Resource(name))) if !name.is_empty() => Some(name),
        _ => None,
    };
    let reached = !matches!(object.effective("m_nFallbackMaxCount")?.value(), Some(Value::Int(n)) if *n > 0);
    // From version 5 on the engine removes the disabled ones on load (`ACA90`).
    let kept = |c: &Stored<'_>| program.definition().behavior_version < 5 || !is_disabled(c);
    let children = system.children().into_iter().filter(kept).filter_map(entry).collect();
    let (replacement, fallback) = (named("m_hReferenceReplacement"), named("m_hFallback").filter(|_| reached));
    Ok(Loaded { children, replacement, fallback, program: Arc::new(program), source: keep.then(|| file.into_owned()) })
}

fn is_disabled(c: &Stored<'_>) -> bool {
    c.get("m_bDisableChild").and_then(|n| n.as_bool()).unwrap_or(false)
}

fn entry(c: Stored<'_>) -> Option<Entry> {
    let name = c.name().filter(|n| !n.is_empty())?.to_owned();
    Some(Entry { name, child: c.index, delay: crate::math::finite(c.delay()), endcap_only: c.end_cap(), disabled: is_disabled(&c) })
}
