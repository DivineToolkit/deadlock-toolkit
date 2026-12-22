//! An effect with everything it starts: which systems it has, and how a simulation of all of them begins.

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;

use s2_particle::typed::Value;
use s2_particle::{Child as Stored, ParticleFile};

use crate::error::SimError;
use crate::op::ClassDef;
use crate::ops::REGISTRY;
use crate::program::{latest, Program};
use crate::report::Reason;
use crate::start::{self, Start};
use crate::step::{Options, Seed, Sim};
use crate::tables::Tables;
use crate::tree::{Child, Place};

/// How far [`Effect::load`] goes. The engine has no such limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
}

/// An effect and everything it starts, compiled.
#[derive(Debug, Clone)]
pub struct Effect {
    systems: Vec<EffectSystem>,
    missing: Vec<String>,
}

impl Effect {
    /// Compiles the effect `name` and its children. `load` gives the file of a name as it stands in the files, and is
    /// asked once for each. A child it does not have is left out and named in [`missing`](Effect::missing).
    ///
    /// As in the engine another file can take a system's place: its `m_hReferenceReplacement`, and its `m_hFallback` when
    /// `m_nFallbackMaxCount` is 0 or less, which by the default settings of the game counts as reached.
    pub fn load(name: &str, load: impl FnMut(&str) -> Option<ParticleFile>, limits: EffectLimits) -> Result<Effect, SimError> {
        Effect::load_with(name, load, limits, REGISTRY)
    }

    /// The same with these classes.
    pub fn load_with(name: &str, load: impl FnMut(&str) -> Option<ParticleFile>, limits: EffectLimits, registry: &[&ClassDef]) -> Result<Effect, SimError> {
        let mut loader = Loader { load, limits, registry, files: HashMap::new(), effect: Effect { systems: Vec::new(), missing: Vec::new() } };
        match loader.add(name, None, 1)? {
            Some(_) => Ok(loader.effect),
            None => Err(SimError::NoFile(name.to_owned())),
        }
    }

    /// The effect first, then its children, each followed by its own.
    pub fn systems(&self) -> &[EffectSystem] {
        &self.systems
    }

    /// Children there is no file for.
    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    /// What system `i` asks for beyond its functions and does not get, now that its children play.
    pub fn reasons(&self, i: usize) -> impl Iterator<Item = &Reason> {
        const PLAYED: [&str; 3] = ["m_Children", "m_hFallback", "m_hReferenceReplacement"];
        let reasons = self.systems.get(i).map(|s| &s.program.report().system);
        reasons.into_iter().flatten().filter(|r| !matches!(r, Reason::Field { field } if PLAYED.contains(&field.as_str())))
    }

    /// Whether every system runs as in the game; see [`Sim::is_exact`] for the tables.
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
        let place = Place { system: i, endcap_only: system.endcap_only };
        let mut sim = Sim::with_children(Arc::clone(&system.program), Arc::clone(tables), Options { seed, ..options }, place, children)?;
        sim.cx.time.current = if system.endcap_only {
            f32::MIN
        } else if system.parent.is_some_and(|p| system.delay == 0.0 && self.systems.get(p).is_some_and(|p| p.program.delays_children)) {
            -f32::EPSILON
        } else {
            0.0 - system.delay
        };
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
}

struct Entry {
    name: String,
    child: usize,
    delay: f32,
    endcap_only: bool,
    disabled: bool,
}

struct Loader<'a, F> {
    load: F,
    limits: EffectLimits,
    registry: &'a [&'a ClassDef],
    files: HashMap<String, Option<Rc<Loaded>>>,
    effect: Effect,
}

impl<F: FnMut(&str) -> Option<ParticleFile>> Loader<'_, F> {
    fn file(&mut self, name: &str) -> Result<Option<Rc<Loaded>>, SimError> {
        if let Some(known) = self.files.get(name) {
            return Ok(known.clone());
        }
        let loaded = (self.load)(name).map(|f| read(&f, self.registry)).transpose()?.map(Rc::new);
        self.files.insert(name.to_owned(), loaded.clone());
        Ok(loaded)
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
        let Some((name, file)) = self.resolve(name)? else {
            if !self.effect.missing.iter().any(|m| m == name) {
                self.effect.missing.push(name.to_owned());
            }
            return Ok(None);
        };
        let at = self.effect.systems.len();
        if at >= self.limits.max_systems {
            return Err(SimError::TooManySystems(self.limits.max_systems));
        }
        self.effect.systems.push(EffectSystem {
            name,
            program: Arc::clone(&file.program),
            parent: below.map(|(parent, _)| parent),
            child: below.map_or(0, |(_, e)| e.child),
            delay: below.map_or(0.0, |(_, e)| e.delay),
            endcap_only: below.is_some_and(|(_, e)| e.endcap_only),
            children: Vec::new(),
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

fn read(file: &ParticleFile, registry: &[&ClassDef]) -> Result<Loaded, SimError> {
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
    Ok(Loaded { children, replacement: named("m_hReferenceReplacement"), fallback: named("m_hFallback").filter(|_| reached), program: Arc::new(program) })
}

fn is_disabled(c: &Stored<'_>) -> bool {
    c.get("m_bDisableChild").and_then(|n| n.as_bool()).unwrap_or(false)
}

fn entry(c: Stored<'_>) -> Option<Entry> {
    let name = c.name().filter(|n| !n.is_empty())?.to_owned();
    Some(Entry { name, child: c.index, delay: crate::math::finite(c.delay()), endcap_only: c.end_cap(), disabled: is_disabled(&c) })
}
