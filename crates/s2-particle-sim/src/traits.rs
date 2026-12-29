//! What a system does, read from its file: what it emits, where, what it draws and what it takes from its surroundings.

use s2_kv3::Path;
use s2_particle::schema::schema;
use s2_particle::typed::{FloatMap, FloatSource, ObjectRef, Value};
use s2_particle::{Function, List, ParticleFile};

use crate::attribute::{Attribute, AttributeSet};
use crate::draw::BlendMode;
use crate::error::SimError;
use crate::program::{latest, Program};
use crate::report::{FunctionReport, Reason, State};
use crate::usage::PointKind;

/// A number a file gives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Amount {
    Fixed(f64),
    /// Drawn at random between the two.
    Between(f64, f64),
    /// Worked out while the effect plays: from a control point, a snapshot, a curve, the age.
    Varies,
}

impl Amount {
    /// With the strength of its function, which has no effect below 0.
    fn at_strength(self, strength: Amount) -> Amount {
        match (self, strength) {
            (_, Amount::Fixed(1.0)) => self,
            (Amount::Fixed(v), Amount::Fixed(s)) => Amount::Fixed(v * s.max(0.0)),
            (Amount::Between(a, b), Amount::Fixed(s)) => Amount::Between(a * s.max(0.0), b * s.max(0.0)),
            _ => Amount::Varies,
        }
    }
}

/// When and how much an emitter gives.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum EmitKind {
    /// So many at once.
    Burst { count: Amount },
    /// So many each second for so long; a duration of 0 has no end.
    Stream { rate: Amount, duration: Amount },
    /// Tops up to so many.
    Maintain { count: Amount, duration: Amount },
    /// A class whose fields are not read here.
    Other,
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Emits {
    pub path: Path,
    pub class: String,
    pub kind: EmitKind,
    pub start: Amount,
    /// It gives nothing, or another amount, without the particles of a parent.
    pub by_parent: bool,
}

/// Where particles are born.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Shape {
    /// Where nothing places them, or in a sphere without a size.
    Point,
    Sphere,
    Box,
    Ring,
    Cone,
    Grid,
    /// Along a line through control points.
    Path,
    /// On the bones or hitboxes of a model.
    Model,
    /// At the particles of the parent.
    Parent,
    /// At the points of a snapshot.
    Snapshot,
    Other,
}

/// What a renderer draws, or does instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum DrawKind {
    Sprites,
    /// One band through all particles: beams as well.
    Ropes,
    /// A streak behind each particle.
    Trails,
    Models,
    /// A material laid on surfaces.
    Decals,
    Lights,
    /// The look of the model the effect is on.
    ModelLook,
    /// Shakes or turns the view.
    Screen,
    Sound,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Draws {
    pub path: Path,
    pub class: String,
    pub kind: DrawKind,
    /// For sprites, ropes and trails.
    pub blend: Option<BlendMode>,
    /// The textures, materials and models it names, each once, in the file's order.
    pub resources: Vec<String>,
}

/// A function that depends on a model: with other bones or hitboxes it does something else.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelUse {
    pub path: Path,
    pub class: String,
    /// The control points the model is at.
    pub points: Vec<usize>,
    /// The hitbox set it asks for by name; empty for the usual one.
    pub hitbox_set: String,
    pub bones: bool,
}

/// A function that acts on systems above this one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Outward {
    pub path: Path,
    pub class: String,
    /// The control points it sets there.
    pub points: Vec<usize>,
    /// In the topmost system; otherwise in the parent.
    pub root: bool,
}

/// What a system does. Functions the engine does not run are left out.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Traits {
    pub max_particles: usize,
    /// There before anything is emitted.
    pub initial_particles: usize,
    /// `m_nGroupID`, by which functions of a parent pick their children.
    pub group: i32,
    /// Seconds a particle lives; it stays longer when nothing kills it.
    pub lifetime: Amount,
    pub emits: Vec<Emits>,
    /// The initializers that place particles, in order: the last one counts most.
    pub places: Vec<(Path, Shape)>,
    pub draws: Vec<Draws>,
    /// The functions that read the parent's particles. Under another parent they do something else, without one nothing.
    pub parent: Vec<Path>,
    pub models: Vec<ModelUse>,
    pub outward: Vec<Outward>,
    /// What is given to new particles.
    pub born_with: AttributeSet,
    /// What changes while they live. Nothing of a class this crate does not have: see `complete`.
    pub changes: AttributeSet,
    /// Whether this crate has every class that writes them, so that the two sets are complete.
    pub complete: bool,
}

impl Traits {
    /// Reads them from a file; an older one is converted first, as the engine does.
    pub fn read(file: &ParticleFile) -> Result<Traits, SimError> {
        let file = latest(file)?;
        let program = Program::build(&file)?;
        let system = file.system();
        let d = program.definition();
        let mut t = Traits {
            max_particles: d.max_particles,
            initial_particles: d.initial_particles,
            group: d.group,
            lifetime: Amount::Fixed(d.lifespan.into()),
            emits: Vec::new(),
            places: Vec::new(),
            draws: Vec::new(),
            parent: Vec::new(),
            models: Vec::new(),
            outward: Vec::new(),
            born_with: AttributeSet::EMPTY,
            changes: AttributeSet::EMPTY,
            complete: true,
        };
        let references = system.references();
        // Both go through the lists in the same order.
        let stored = system.all_functions();
        for (f, report) in stored.iter().zip(&program.report().functions) {
            debug_assert_eq!(f.path(), report.path);
            if report.disabled || report.state == State::Missing(Reason::Dropped) {
                continue;
            }
            // The others write no values of particles.
            let writes = matches!(f.list, List::Emitters | List::Initializers | List::Operators | List::Constraints);
            t.complete &= !writes || !matches!(report.state, State::Missing(_));
            let Ok(o) = f.typed() else { continue };
            t.add(f, o, report);
            if f.list == List::Renderers {
                let at = f.path();
                let inside = references.iter().filter(|r| r.path.segs().starts_with(at.segs()) && !r.name.is_empty());
                let mut resources: Vec<String> = Vec::new();
                for r in inside {
                    if !resources.iter().any(|n| n == r.name) {
                        resources.push(r.name.to_owned());
                    }
                }
                t.draws.push(Draws { path: at, class: f.class().to_owned(), kind: draw_kind(f.class()), blend: blend(o), resources });
            }
        }
        for f in &program.functions {
            match f.list {
                List::Emitters | List::Initializers => t.born_with |= f.writes,
                _ => t.changes |= f.writes,
            }
        }
        Ok(t)
    }

    /// Where most particles are born. An offset given after it does not count.
    pub fn shape(&self) -> Shape {
        self.places.last().map_or(Shape::Point, |p| p.1)
    }

    /// Whether particles can leave the place they were born at; always true when not `complete`.
    pub fn moves(&self) -> bool {
        !self.complete || self.changes.contains(Attribute::POSITION)
    }

    /// Whether it emits without an end.
    pub fn is_endless(&self) -> bool {
        self.emits.iter().any(|e| {
            let (EmitKind::Stream { duration, .. } | EmitKind::Maintain { duration, .. }) = e.kind else { return false };
            matches!(duration, Amount::Fixed(d) if d <= 0.0)
        })
    }

    /// Whether it shows nothing by itself, and is there for what it does to others.
    pub fn is_helper(&self) -> bool {
        !self.draws.iter().any(|d| !matches!(d.kind, DrawKind::Other | DrawKind::Sound | DrawKind::Screen))
    }

    fn add(&mut self, f: &Function<'_>, o: ObjectRef<'_>, report: &FunctionReport) {
        let (path, class) = (f.path(), f.class());
        let points = |kind: fn(PointKind) -> bool| {
            let mut all: Vec<usize> = report.points.iter().filter(|u| kind(u.kind)).map(|u| u.point).collect();
            all.dedup();
            all
        };
        let mut by_parent = reads_parent(class, o);
        if f.list == List::Emitters {
            let e = emits(path.clone(), class, o);
            by_parent |= e.by_parent;
            self.emits.push(e);
        }
        if by_parent {
            self.parent.push(path.clone());
        }
        if f.list == List::Initializers {
            if let Some(shape) = shape(class, o) {
                self.places.push((path.clone(), shape));
            }
            if class == "C_INIT_InitFloat" && value(o, "m_nOutputField") == Some(Value::Int(Attribute::LIFETIME.index() as i64)) {
                self.lifetime = amount(o, "m_InputValue");
            }
        }
        let hitboxes = schema().field(o.class().name, "m_HitboxSetName").is_some();
        let at = points(|k| k == PointKind::Model);
        if hitboxes || !at.is_empty() {
            let hitbox_set = if hitboxes { text(o, "m_HitboxSetName") } else { String::new() };
            self.models.push(ModelUse { path: path.clone(), class: class.to_owned(), points: at, hitbox_set, bones: is(o, "m_bUseBones") });
        }
        if let mode @ (1 | 2) = choice(o, "m_nSetParent") {
            let mut set: Vec<usize> = report.points.iter().filter(|u| u.sets && !u.of_children).map(|u| u.point).collect();
            set.dedup();
            self.outward.push(Outward { path, class: class.to_owned(), points: set, root: mode == 2 });
        }
    }
}

fn value(o: ObjectRef<'_>, name: &str) -> Option<Value> {
    o.field(name).ok()?;
    o.effective(name).ok()?.value().cloned()
}

fn is(o: ObjectRef<'_>, name: &str) -> bool {
    value(o, name) == Some(Value::Bool(true))
}

fn choice(o: ObjectRef<'_>, name: &str) -> i64 {
    match value(o, name) {
        Some(Value::Enum(e)) => e.value,
        _ => 0,
    }
}

fn text(o: ObjectRef<'_>, name: &str) -> String {
    match value(o, name) {
        Some(Value::String(s)) => s,
        _ => String::new(),
    }
}

fn amount(o: ObjectRef<'_>, name: &str) -> Amount {
    let f = match value(o, name) {
        Some(Value::FloatInput(f)) => f,
        Some(Value::Float(v)) => return Amount::Fixed(v),
        Some(Value::Int(v)) => return Amount::Fixed(v as f64),
        _ => return Amount::Varies,
    };
    let factor = match f.map {
        FloatMap::Direct => 1.0,
        FloatMap::Mult { factor } => factor,
        _ if matches!(f.source, FloatSource::Literal(_)) => 1.0,
        _ => return Amount::Varies,
    };
    match f.source {
        // A stored number has no map.
        FloatSource::Literal(v) => Amount::Fixed(v),
        FloatSource::Random { min, max, sign_flip, .. } | FloatSource::RandomBiased { min, max, sign_flip, .. } => {
            let (a, b) = (min * factor, max * factor);
            let (low, high) = (a.min(b), a.max(b));
            if sign_flip {
                let most = low.abs().max(high.abs());
                Amount::Between(-most, most)
            } else if low == high {
                Amount::Fixed(low)
            } else {
                Amount::Between(low, high)
            }
        }
        _ => Amount::Varies,
    }
}

fn emits(path: Path, class: &str, o: ObjectRef<'_>) -> Emits {
    let nonzero = |name: &str, none: f64| amount(o, name) != Amount::Fixed(none);
    let strong = |name: &str| amount(o, name).at_strength(amount(o, "m_flOpStrength"));
    // The entries of a snapshot count then.
    let by_snapshot = matches!(value(o, "m_nSnapshotControlPoint"), Some(Value::Int(0..)));
    let unless = |is: bool, a: Amount| if is { Amount::Varies } else { a };
    let (kind, by_parent) = match class {
        "C_OP_InstantaneousEmitter" => {
            let scaled = !matches!(amount(o, "m_flParentParticleScale"), Amount::Fixed(v) if v <= 0.0);
            let answers = nonzero("m_flInitFromKilledParentParticles", 0.0);
            let from_entries = by_snapshot && !answers;
            (EmitKind::Burst { count: unless(from_entries, strong("m_nParticlesToEmit")) }, answers || scaled && !from_entries)
        }
        "C_OP_ContinuousEmitter" => (
            EmitKind::Stream {
                rate: unless(by_snapshot && !is(o, "m_bInitFromKilledParentParticles"), strong("m_flEmitRate")),
                duration: amount(o, "m_flEmissionDuration"),
            },
            is(o, "m_bInitFromKilledParentParticles") || nonzero("m_flScalePerParentParticle", 0.0),
        ),
        "C_OP_NoiseEmitter" => (EmitKind::Stream { rate: Amount::Varies, duration: amount(o, "m_flEmissionDuration") }, false),
        "C_OP_MaintainEmitter" => (
            EmitKind::Maintain {
                count: unless(by_snapshot, amount(o, "m_nParticlesToMaintain").at_strength(amount(o, "m_flScale"))),
                duration: amount(o, "m_flEmissionDuration"),
            },
            false,
        ),
        _ => (EmitKind::Other, false),
    };
    Emits { path, class: class.to_owned(), kind, start: amount(o, "m_flStartTime"), by_parent }
}

/// Whether a function other than an emitter reads the particles of the parent.
fn reads_parent(class: &str, o: ObjectRef<'_>) -> bool {
    match class {
        "C_INIT_CreateFromParentParticles"
        | "C_INIT_InheritFromParentParticles"
        | "C_INIT_InitFromParentKilled"
        | "C_OP_CollideWithParentParticles"
        | "C_OP_ConnectParentParticleToNearest"
        | "C_OP_EnableChildrenFromParentParticleCount"
        | "C_OP_InheritFromParentParticles"
        | "C_OP_InheritFromParentParticlesV2"
        | "C_OP_ParentVortices"
        | "C_OP_PinRopeSegmentParticleToParent" => true,
        "C_OP_RemapDensityToVector" => is(o, "m_bUseParentDensity"),
        _ => false,
    }
}

/// Where an initializer places particles; `None` for one that does not.
fn shape(class: &str, o: ObjectRef<'_>) -> Option<Shape> {
    let writes_position = || value(o, "m_nFieldOutput").or_else(|| value(o, "m_nOutputField")) == Some(Value::Int(0));
    Some(match class {
        "C_INIT_CreateWithinSphereTransform" if amount(o, "m_fRadiusMax") == Amount::Fixed(0.0) && amount(o, "m_fRadiusMin") == Amount::Fixed(0.0) => {
            Shape::Point
        }
        "C_INIT_CreateWithinSphereTransform" | "C_INIT_CreateSpiralSphere" => Shape::Sphere,
        "C_INIT_CreateWithinBox" => Shape::Box,
        "C_INIT_RingWave" | "C_INIT_CreateInEpitrochoid" => Shape::Ring,
        "C_INIT_CreateWithinCone" => Shape::Cone,
        "C_INIT_CreateOnGrid" => Shape::Grid,
        "C_INIT_CreateAlongPath" | "C_INIT_CreateSequentialPath" | "C_INIT_CreateSequentialPathV2" | "C_INIT_MoveBetweenPoints" => Shape::Path,
        "C_INIT_CreateOnModel" | "C_INIT_CreateOnModelAtHeight" => Shape::Model,
        "C_INIT_CreateFromParentParticles" => Shape::Parent,
        "C_INIT_InheritFromParentParticles" if writes_position() => Shape::Parent,
        "C_INIT_InitFromCPSnapshot" if writes_position() => Shape::Snapshot,
        "C_INIT_InitSkinnedPositionFromCPSnapshot" => Shape::Snapshot,
        "C_INIT_CreateFromCPs"
        | "C_INIT_CreateFromPlaneCache"
        | "C_INIT_CreatePhyllotaxis"
        | "C_INIT_CreateWithinCapsuleTransform"
        | "C_INIT_PointList"
        | "C_INIT_ChaoticAttractor" => Shape::Other,
        _ => return None,
    })
}

fn draw_kind(class: &str) -> DrawKind {
    match class {
        "C_OP_RenderSprites" | "C_OP_RenderPoints" => DrawKind::Sprites,
        "C_OP_RenderRopes" | "C_OP_RenderCables" => DrawKind::Ropes,
        "C_OP_RenderTrails" => DrawKind::Trails,
        "C_OP_RenderModels" | "C_OP_RenderSimpleModelCollection" | "C_OP_RenderBlobs" | "C_OP_RenderAsModels" => DrawKind::Models,
        "C_OP_RenderProjected" | "C_OP_GameDecalRenderer" => DrawKind::Decals,
        "C_OP_RenderStandardLight"
        | "C_OP_RenderOmni2Light"
        | "C_OP_RenderDeferredLight"
        | "C_OP_RenderLightBeam"
        | "C_OP_RenderLights"
        | "C_OP_RenderVolumetricEmitter" => DrawKind::Lights,
        "C_OP_RenderStatusEffect" | "C_OP_RenderStatusEffectCitadel" | "C_OP_RenderStatusEffectTf" | "C_OP_RenderMaterialProxy" => DrawKind::ModelLook,
        "C_OP_RenderScreenShake" | "C_OP_RenderScreenVelocityRotate" | "C_OP_RenderPostProcessing" => DrawKind::Screen,
        "C_OP_RenderSound" => DrawKind::Sound,
        _ => DrawKind::Other,
    }
}

fn blend(o: ObjectRef<'_>) -> Option<BlendMode> {
    schema().derives_from(o.class().name, "CBaseRendererSource2").then(|| match choice(o, "m_nOutputBlendMode") {
        1 => BlendMode::Add,
        2 => BlendMode::BlendAdd,
        3 => BlendMode::HalfBlendAdd,
        4 => BlendMode::NegHalfBlendAdd,
        // The engine turns it into the plain mode when it loads.
        5 if matches!(amount(o, "m_flOverbrightFactor"), Amount::Fixed(v) if v > 1.0) => BlendMode::Alpha,
        5 => BlendMode::Mod2x,
        6 => BlendMode::Lighten,
        _ => BlendMode::Alpha,
    })
}
