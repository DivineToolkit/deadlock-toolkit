//! A particle file compiled into functions that run.

use std::borrow::Cow;

use s2_particle::typed::{Color, ObjectRef, Value, ValueError};
use s2_particle::{Child, Entry, Format, Function as Stored, List, ParticleFile, System, LATEST};

use crate::attribute::{Attribute, AttributeSet};
use crate::bounds::Reach;
use crate::draw::RendererSettings;
use crate::error::SimError;
use crate::gate::Gate;
use crate::math::{finite, Vec3};
use crate::model::Asks;
use crate::op::{Access, Build, BuildError, Built, ClassDef, Note, Role};
use crate::ops::REGISTRY;
use crate::report::{ChildReport, FunctionReport, Reason, State, SystemReport};
use crate::slots::Slots;
use crate::start::{self, Configuration, Start};
use crate::store::{Cell, Masks, MAX_PARTICLES};
use crate::tree::Events;
use crate::usage;
use crate::value::{input_reads, Setup};

/// The system's own fields.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Definition {
    pub behavior_version: i64,
    /// Limited to what the engine allows.
    pub max_particles: usize,
    pub initial_particles: usize,
    /// Red, green, blue and alpha, 0 to 1.
    pub color: [f32; 4],
    pub normal: Vec3,
    pub radius: f32,
    pub rotation: f32,
    pub rotation_speed: f32,
    pub lifespan: f32,
    pub sequence: [f32; 2],
    /// How far the effect has run before it first shows.
    pub pre_simulated: f32,
    pub stop_after: f32,
    pub max_step: f32,
    pub min_step: f32,
    pub max_sim_time: f32,
    pub min_sim_time: f32,
    pub min_frames: i32,
    pub(crate) unseen_before_sleep: f32,
    /// Added to the distance the effect is sorted by among others; see [`Sim::sort_distance`](crate::Sim::sort_distance).
    pub sort_bias: f32,
    /// The control point it is sorted by, in place of the middle of what it shows.
    pub sort_point: Option<usize>,
    /// By which operators of the parent pick their children.
    pub group: i32,
    /// The snapshot that comes with the effect, by the name of its file, and the control point it goes to.
    pub snapshot: Option<(String, usize)>,
    first_override: i32,
    pub(crate) hitboxes_or_bounds: bool,
    /// The model its renderers draw first; the inner is `None` when none of them names one.
    pub drawn_model: Option<Option<String>>,
    /// The first texture of each renderer of sprites, ropes or trails, in their order: where the sheet comes from.
    pub sheet_textures: Vec<String>,
    /// Added to the box round the particles; `None` for a system without one.
    pub(crate) margin: Option<[Vec3; 2]>,
}

impl Definition {
    pub(crate) fn read(o: ObjectRef<'_>) -> Result<Definition, SimError> {
        let float = |name: &str| match o.effective(name)?.value() {
            Some(Value::Float(v)) => Ok::<f32, SimError>(finite(*v)),
            _ => Ok(0.0),
        };
        let int = |name: &str| match o.effective(name)?.value() {
            Some(Value::Int(v)) => Ok::<i32, SimError>((*v).clamp(i32::MIN.into(), i32::MAX.into()) as i32),
            _ => Ok(0),
        };
        let vector = |name: &str| match o.effective(name)?.value() {
            Some(Value::Vector(v)) => Ok::<Vec3, SimError>(v.map(finite)),
            _ => Ok([0.0; 3]),
        };
        let color = match o.effective("m_ConstantColor")?.value() {
            Some(Value::Color(c)) => *c,
            _ => Color::rgb(255, 255, 255),
        };
        let [r, g, b] = color.rgb;
        let normal = match o.effective("m_ConstantNormal")?.value() {
            Some(Value::Vector(v)) => v.map(finite),
            _ => [0.0, 0.0, 1.0],
        };
        // The engine limits both ends, so 0 means one particle.
        let max_particles = int("m_nMaxParticles")?.clamp(1, MAX_PARTICLES as i32) as usize;
        Ok(Definition {
            behavior_version: int("m_nBehaviorVersion")?.into(),
            max_particles,
            initial_particles: (int("m_nInitialParticles")?.max(0) as usize).min(max_particles),
            color: [r, g, b, color.a()].map(|c| f32::from(c) / 255.0),
            normal,
            radius: float("m_flConstantRadius")?,
            rotation: float("m_flConstantRotation")?,
            rotation_speed: float("m_flConstantRotationSpeed")?,
            lifespan: float("m_flConstantLifespan")?,
            sequence: [int("m_nConstantSequenceNumber")? as f32, int("m_nConstantSequenceNumber1")? as f32],
            pre_simulated: float("m_flPreSimulationTime")?,
            stop_after: float("m_flStopSimulationAfterTime")?,
            max_step: Some(float("m_flMaximumTimeStep")?).filter(|s| *s > 0.0).unwrap_or(0.1),
            min_step: float("m_flMinimumTimeStep")?,
            max_sim_time: float("m_flMaximumSimTime")?,
            min_sim_time: float("m_flMinimumSimTime")?,
            min_frames: int("m_nMinimumFrames")?,
            unseen_before_sleep: float("m_flNoDrawTimeToGoToSleep")?,
            sort_bias: float("m_flDepthSortBias")?,
            sort_point: match o.effective("m_nSortOverridePositionCP")?.value() {
                Some(Value::Int(point)) => usize::try_from(*point).ok(),
                _ => None,
            },
            group: int("m_nGroupID")?,
            snapshot: match o.effective("m_hSnapshot")?.value() {
                Some(Value::Resource(s)) if !s.is_empty() => usize::try_from(int("m_nSnapshotControlPoint")?).ok().map(|p| (s.clone(), p)),
                _ => None,
            },
            first_override: int("m_nFirstMultipleOverride_BackwardCompat")?,
            hitboxes_or_bounds: !matches!(o.effective("m_bShouldHitboxesFallbackToRenderBounds")?.value(), Some(Value::Bool(false))),
            drawn_model: None,
            sheet_textures: Vec::new(),
            margin: match o.effective("m_bInfiniteBounds")?.value() {
                Some(Value::Bool(true)) => None,
                _ => Some([vector("m_BoundingBoxMin")?, vector("m_BoundingBoxMax")?]),
            },
        })
    }

    /// The value of an attribute nothing sets (`3B520`).
    pub(crate) fn default(&self, a: Attribute) -> Cell {
        let [r, g, b, alpha] = self.color;
        match a {
            Attribute::LIFETIME => Cell::Float(self.lifespan),
            Attribute::RADIUS => Cell::Float(self.radius),
            Attribute::ROTATION => Cell::Float(self.rotation),
            Attribute::ROTATION_SPEED => Cell::Float(self.rotation_speed),
            Attribute::TINT => Cell::Vector([r, g, b]),
            Attribute::ALPHA => Cell::Float(alpha),
            Attribute::SEQUENCE => Cell::Float(self.sequence[0]),
            Attribute::SEQUENCE1 => Cell::Float(self.sequence[1]),
            Attribute::TRAIL_LENGTH => Cell::Float(0.1),
            Attribute::NORMAL => Cell::Vector(self.normal),
            Attribute::ALPHA2 | Attribute::GLOW_ALPHA | Attribute::FORCE_SCALE | Attribute::EXTRA_DATA1 | Attribute::EXTRA_DATA2 => Cell::Float(1.0),
            Attribute::GLOW => Cell::Vector([1.0; 3]),
            Attribute::PARENT_INDEX => Cell::Int(0xBF80_0000_u32 as i32),
            Attribute::PARENT_ID => Cell::Int(0xCF00_0000_u32 as i32),
            _ => match a.kind() {
                crate::attribute::AttributeKind::Float => Cell::Float(0.0),
                crate::attribute::AttributeKind::Vector => Cell::Vector([0.0; 3]),
                _ => Cell::Int(0),
            },
        }
    }
}

pub(crate) struct Function {
    pub(crate) list: List,
    /// Position in the file's list.
    pub(crate) index: usize,
    pub(crate) gate: Gate,
    /// `None` when the class cannot run; the function still takes its turn, as salts and ids depend on it.
    pub(crate) built: Option<Built>,
    pub(crate) reads: AttributeSet,
    pub(crate) writes: AttributeSet,
    /// See [`Access::live`].
    pub(crate) live: AttributeSet,
    /// The emitter this one is, or the one an initializer belongs to; -1 for any.
    pub(crate) emitter: i32,
    pub(crate) run_once: bool,
    /// The attributes its inputs point at when it is an initializer.
    plain: AttributeSet,
    pub(crate) asks: Asks,
    /// How many random integers this function and those before it keep.
    pub(crate) slots: usize,
}

impl Function {
    /// The events of the parent's particles this emitter answers.
    pub(crate) fn events(&self) -> Events {
        match self.built.as_ref().map(|b| &b.role) {
            Some(Role::Emitter(e)) => e.answers(),
            _ => Events::NONE,
        }
    }
}

/// One particle system, ready to simulate.
pub struct Program {
    pub(crate) definition: Definition,
    pub(crate) functions: Vec<Function>,
    pub(crate) masks: Masks,
    /// Bit by control point: read as a number, not a place.
    pub(crate) values: u64,
    pub(crate) keep_order: bool,
    /// The events of its parent's particles that make it emit.
    pub(crate) events: Events,
    /// Whether its parent's particles must have ids.
    pub(crate) parent_ids: bool,
    /// Whether a function asks for the box round the particles.
    pub(crate) asks_bounds: bool,
    /// The last renderer's that has one.
    pub(crate) reach: Option<Reach>,
    /// Whether children without a delay miss the first frame (`38B80`, slot 37).
    pub(crate) delays_children: bool,
    configurations: Vec<Configuration>,
    report: SystemReport,
}

impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Program").field("definition", &self.definition).field("report", &self.report).finish_non_exhaustive()
    }
}

/// The file in the format the engine converts it to on load.
pub(crate) fn latest(file: &ParticleFile) -> Result<Cow<'_, ParticleFile>, SimError> {
    if file.format() == Format::Vpcf(LATEST) {
        return Ok(Cow::Borrowed(file));
    }
    let mut file = file.clone();
    file.upgrade()?;
    Ok(Cow::Owned(file))
}

/// The file, in the latest format, with functions turned off as `m_bDisableOperator` does.
pub(crate) fn without(file: &ParticleFile, off: impl IntoIterator<Item = (List, usize)>) -> Result<ParticleFile, SimError> {
    let mut file = latest(file)?.into_owned();
    for (list, index) in off {
        match file.function_mut(list, index) {
            Ok(mut f) => f.set("m_bDisableOperator", &Value::Bool(true))?,
            // The engine drops it anyway.
            Err(ValueError::UnknownClass(_)) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(file)
}

/// Each renderer is asked in turn until one names a model (slot 58).
fn drawn_model(system: &System<'_>, version: i64) -> Option<Option<String>> {
    let name = |o: ObjectRef<'_>, field: &str| match o.effective(field).ok()?.value() {
        Some(Value::Resource(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    let mut models = system.functions(List::Renderers).into_iter().filter_map(Entry::function).filter(|f| version < 5 || !is_disabled(f)).map(|f| {
        let o = f.typed().ok()?;
        match f.class() {
            "C_OP_RenderModels" => name(*o.objects("m_ModelList").ok()?.first()?, "m_model"),
            "C_OP_RenderSimpleModelCollection" => name(o, "m_hModel"),
            _ => None,
        }
    });
    let first = models.next()?;
    Some(first.or_else(|| models.flatten().next()))
}

/// What each renderer would take a sheet from (slot 34, `2CA910`).
fn sheet_textures(system: &System<'_>, version: i64) -> Vec<String> {
    let first = |f: &Stored<'_>| {
        if !matches!(f.class(), "C_OP_RenderSprites" | "C_OP_RenderRopes" | "C_OP_RenderTrails") {
            return None;
        }
        let is = |o: ObjectRef<'_>, field: &str| matches!(o.effective(field).ok()?.value(), Some(Value::Bool(true))).then_some(());
        let entry = f.typed().ok()?.objects("m_vecTexturesInput").ok()?.into_iter().find(|o| is(*o, "m_bEnabled").is_some())?;
        match entry.effective("m_hTexture").ok()?.value() {
            Some(Value::Resource(s)) if !s.is_empty() && is(entry, "m_bReplaceTextureWithGradient").is_none() => Some(s.clone()),
            _ => None,
        }
    };
    let renderers = system.functions(List::Renderers).into_iter().filter_map(Entry::function);
    renderers.filter(|f| version < 5 || !is_disabled(f)).filter_map(|f| first(&f)).collect()
}

impl Program {
    /// Compiles a file with every class this crate has. An older file is converted first, as the engine does. What
    /// cannot run is in the report; the rest runs without it.
    pub fn build(file: &ParticleFile) -> Result<Program, SimError> {
        Program::build_with(file, REGISTRY)
    }

    /// The same with other classes.
    pub fn build_with(file: &ParticleFile, registry: &[&ClassDef]) -> Result<Program, SimError> {
        Program::compile(&latest(file)?.system(), registry)
    }

    /// The same with functions turned off, by list and position in it. The rest plays as the game plays it with their
    /// `m_bDisableOperator` set: from behavior version 5 on they are left out on load, and what comes after them draws
    /// other random numbers.
    pub fn build_without(file: &ParticleFile, off: &[(List, usize)]) -> Result<Program, SimError> {
        Program::build(&without(file, off.iter().copied())?)
    }

    fn compile(system: &System<'_>, registry: &[&ClassDef]) -> Result<Program, SimError> {
        let object = system.typed()?;
        let mut definition = Definition::read(object)?;
        definition.drawn_model = drawn_model(system, definition.behavior_version);
        definition.sheet_textures = sheet_textures(system, definition.behavior_version);
        let child = |c: Child<'_>| ChildReport { name: c.name().unwrap_or_default().to_owned(), endcap_only: c.end_cap() };
        let mut report = SystemReport {
            functions: Vec::new(),
            system: system_reasons(system, object),
            children: system.children().into_iter().map(child).collect(),
            points: usage::of_system(object),
        };
        let (mut functions, mut slots, mut models, mut keep_order, mut parent_ids, mut delays_children) = (Vec::new(), 0, 0, false, false, false);
        let mut places = Vec::new();
        let mut bounds = (false, None);
        let mut values = 0;
        for stored in List::ALL.into_iter().flat_map(|l| system.functions(l)).filter_map(Entry::function) {
            let same = |f: &&FunctionReport| f.class == stored.class() && !f.disabled && !matches!(f.state, State::Missing(Reason::Dropped));
            let before = report.functions.iter().filter(same).count() as u32;
            let (function, state, access) = compile_function(&stored, &definition, registry, &mut slots, &mut models, before);
            // From version 5 on the engine removes disabled functions on load.
            let disabled = function.as_ref().map_or(is_disabled(&stored), |f| f.gate.is_disabled());
            let endcap_only = function.as_ref().is_some_and(|f| f.gate.is_endcap_only());
            let points = stored.typed().map_or_else(|_| Vec::new(), |o| usage::of_function(o, definition.behavior_version));
            // Below version 5 a disabled function is still there to be asked.
            if !disabled || definition.behavior_version < 5 {
                values |= points.iter().filter(|u| u.value && !u.of_children).fold(0, |all, u| all | 1 << u.point);
            }
            let rounding = if matches!(state, State::Missing(_)) { Vec::new() } else { rounding(stored.class(), registry) };
            report.functions.push(FunctionReport { path: stored.path(), class: stored.class().to_owned(), state, rounding, disabled, endcap_only, points });
            if let Some(f) = function {
                keep_order |= access.keep_order;
                parent_ids |= access.parent_ids;
                bounds = (bounds.0 | access.bounds, access.reach.or(bounds.1));
                delays_children |= stored.class() == "C_OP_SetControlPointsToModelParticles";
                functions.push((f, access));
                places.push(report.functions.len() - 1);
            }
        }
        let masks = masks(&functions);
        let functions: Vec<Function> = functions.into_iter().map(|(f, _)| f).collect();
        for (f, place) in functions.iter().zip(places) {
            // The default is 24 numbers long, one for each particle.
            let unstored = if definition.max_particles > 24 { f.plain & !(masks.live | masks.written) } else { AttributeSet::EMPTY };
            if let Some(r) = report.functions.get_mut(place) {
                unstored.iter().for_each(|a| r.state.differs(Reason::Unstored(a)));
            }
        }
        let (asks_bounds, reach) = bounds;
        let events = functions.iter().map(Function::events).fold(Events::NONE, |a, b| a | b);
        Ok(Program {
            definition,
            functions,
            masks,
            values,
            keep_order,
            events,
            parent_ids,
            asks_bounds,
            reach,
            delays_children,
            configurations: start::configurations(object)?,
            report,
        })
    }

    pub fn definition(&self) -> &Definition {
        &self.definition
    }

    pub fn report(&self) -> &SystemReport {
        &self.report
    }

    /// The sets of control points the file has by name.
    pub fn configurations(&self) -> &[Configuration] {
        &self.configurations
    }

    /// The control points this system starts with when it plays alone; see [`Effect::start`](crate::Effect::start).
    pub fn start(&self, configuration: Option<&str>) -> Start {
        start::start(&[(self, None)], configuration)
    }

    /// The renderers that run, by position in `m_Renderers`, with what does not change while the effect plays.
    pub fn renderers(&self) -> impl Iterator<Item = (usize, RendererSettings)> + '_ {
        self.functions.iter().filter_map(|f| match f.built.as_ref().map(|b| &b.role) {
            Some(Role::Renderer(r)) => Some((f.index, r.settings())),
            _ => None,
        })
    }

    /// Whether something reads the hitboxes that particles were given.
    pub(crate) fn follows_hitboxes(&self) -> bool {
        self.functions.iter().any(|f| f.list != List::Initializers && f.reads.contains(Attribute::HITBOX))
    }

    pub(crate) fn list(&self, list: List) -> impl Iterator<Item = (usize, &Function)> {
        self.functions.iter().enumerate().filter(move |(_, f)| f.list == list)
    }

    /// Whether an initializer of an old system is skipped because it sets nothing new.
    pub(crate) fn is_overridden(&self, f: &Function, pending: AttributeSet) -> bool {
        // A negative limit, the default, means every initializer (`1A380`).
        let below = usize::try_from(self.definition.first_override).map_or(true, |limit| f.index < limit);
        self.definition.behavior_version < 6 && below && (f.writes & pending).is_empty()
    }
}

/// Classes that always keep the particles in the order of their birth (slot 17). Those that do not run here still do.
const KEEP_ORDER: [&str; 11] = [
    "C_OP_DecayClampCount",
    "C_OP_DecayMaintainCount",
    "C_OP_RemapParticleCountOnScalarEndCap",
    "C_OP_RemapParticleCountToScalar",
    "C_OP_RenderCables",
    "C_OP_RenderRopes",
    "C_OP_RenderSound",
    "C_OP_RenderDeferredLight",
    "C_OP_RenderStandardLight",
    "C_OP_RenderVolumetricEmitter",
    "C_OP_SetControlPointsToParticle",
];

fn is_disabled(f: &Stored<'_>) -> bool {
    f.get("m_bDisableOperator").and_then(|n| n.as_bool()).unwrap_or(false)
}

fn rounding(class: &str, registry: &[&ClassDef]) -> Vec<&'static str> {
    let notes = registry.iter().find(|d| d.name == class).map_or(&[][..], |d| d.notes);
    let why = |n: &Note| match n {
        Note::Rounding(why) => Some(*why),
        Note::Unproven(_) => None,
    };
    notes.iter().filter_map(why).collect()
}

fn compile_function(
    stored: &Stored<'_>,
    definition: &Definition,
    registry: &[&ClassDef],
    slots: &mut usize,
    models: &mut usize,
    before: u32,
) -> (Option<Function>, State, Access) {
    let version = definition.behavior_version;
    let object = match stored.typed() {
        Ok(o) => o,
        Err(e) => return (None, State::Missing(Reason::Unreadable(e.to_string())), Access::default()),
    };
    let class = object.class();
    let gated = class.min_version.is_some_and(|v| version < v.into()) || class.max_version.is_some_and(|v| version > v.into());
    if gated || !class.is_function() || class.list != Some(stored.list) {
        return (None, State::Missing(Reason::Dropped), Access::default());
    }
    let mut next = *slots;
    let own = Slots::assign(object, &mut next);
    let hidden = if own.hidden { Attribute::ID.set() } else { AttributeSet::EMPTY };
    let mut b = Build::new(object, definition, Setup::new(stored.list, version, next), own, *models);
    b.before = before;
    let gate = Gate::read(&mut b);
    let (emitter, run_once) = common(&mut b, stored.list);
    let def = registry.iter().find(|d| d.name == class.name);
    let built = match (def, &gate) {
        (None, _) => Err(BuildError(Reason::Class)),
        (_, Err(e)) => Err(e.clone()),
        (Some(d), Ok(_)) => (d.build)(&mut b),
    };
    let built = built.and_then(|f| if f.fits(stored.list) { Ok(f) } else { Err(BuildError(Reason::Class)) });
    let gate = gate.unwrap_or_else(|_| Gate::open(is_disabled(stored)));
    let (built, state, access) = match built {
        Ok(f) => {
            b.check_unread();
            let unproven = def.iter().flat_map(|d| d.notes).filter_map(|n| match n {
                Note::Unproven(what) => Some(Reason::Unproven(what)),
                Note::Rounding(_) => None,
            });
            let reasons: Vec<Reason> = std::mem::take(&mut b.reasons).into_iter().chain(unproven).collect();
            let mut access = f.access;
            access.reads |= b.setup.reads | hidden;
            access.initial |= b.setup.initial;
            (Some(f), if reasons.is_empty() { State::Implemented } else { State::Approximate(reasons) }, access)
        }
        Err(e) => {
            // A class that does not run still makes the engine fill what its inputs read, new ids for one.
            let (reads, initial) = input_reads(object, Setup::new(stored.list, version, 0));
            let keep_order = KEEP_ORDER.contains(&class.name);
            (None, State::Missing(e.0), Access { reads: reads | hidden, initial, keep_order, ..Access::default() })
        }
    };
    if gate.is_disabled() && version >= 5 {
        return (None, state, Access::default());
    }
    (*slots, *models) = (next, b.models);
    let function = Function {
        list: stored.list,
        index: stored.index,
        gate,
        built,
        reads: access.reads,
        writes: access.writes,
        live: access.live,
        emitter,
        run_once,
        plain: b.setup.plain,
        asks: b.asks,
        slots: *slots,
    };
    (Some(function), state, access)
}

/// The fields a list's base class adds.
fn common(b: &mut Build<'_>, list: List) -> (i32, bool) {
    match list {
        List::PreEmission => (-1, b.bool("m_bRunOnce").unwrap_or(false)),
        List::Emitters => (b.int_or("m_nEmitterIndex", -1).unwrap_or(-1), false),
        List::Initializers => (b.int_or("m_nAssociatedEmitterIndex", -1).unwrap_or(-1), false),
        _ => (-1, false),
    }
}

// `AC230`
fn masks(functions: &[(Function, Access)]) -> Masks {
    let mut m = Masks::default();
    for (f, access) in functions {
        match f.list {
            List::Emitters | List::Initializers => m.live |= access.writes,
            _ => {
                m.written |= access.writes;
                m.initial |= access.initial;
                m.live |= access.live;
            }
        }
        if (access.reads | access.initial).contains(Attribute::ID) {
            m.live |= Attribute::ID.set();
            m.initial |= Attribute::ID.set();
        }
    }
    m
}

fn system_reasons(system: &System<'_>, o: ObjectRef<'_>) -> Vec<Reason> {
    let mut out = Vec::new();
    let mut field = |name: &str, set: bool| {
        if set {
            out.push(Reason::Field { field: name.to_owned() });
        }
    };
    field("m_Children", !system.children().is_empty());
    for name in ["m_hSnapshot", "m_hFallback", "m_hReferenceReplacement"] {
        field(name, matches!(o.get(name), Ok(Some(Value::Resource(s))) if !s.is_empty()));
    }
    field("m_bIsGPUParticleSystem", matches!(o.get("m_bIsGPUParticleSystem"), Ok(Some(Value::Bool(true)))));
    out
}
