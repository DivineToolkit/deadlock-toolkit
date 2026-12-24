//! Where the control points of an effect start when nothing but its files is known.

use s2_particle::typed::{ObjectRef, Value};

use crate::error::SimError;
use crate::math::{self, finite, Vec3};
use crate::point::{ControlPoint, POINTS};
use crate::program::Program;
use crate::usage::{PointKind, PointUse};

/// What a control point is attached to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Anchor {
    /// Nothing: its place is in the scene.
    Scene,
    /// The model's own place.
    Model,
    RootBone,
    /// An attachment of the model by name; the model's own place when it has none of this name.
    Attachment(String),
    Eyes,
    /// A point above the model.
    Overhead,
    /// The middle of the model.
    Center,
    /// The camera.
    Camera,
    /// The water at the model.
    Water,
    /// Where the model's health bar is.
    HealthBar,
    /// Something only the game knows, by its `ParticleAttachment_t`.
    Game(i64),
}

impl Anchor {
    // Client `1819CF220`
    fn new(kind: i64, attachment: &str) -> Anchor {
        match kind {
            2 | 8 => Anchor::Scene,
            4 | 5 if !attachment.is_empty() => Anchor::Attachment(attachment.to_owned()),
            6 => Anchor::Eyes,
            7 => Anchor::Overhead,
            9 => Anchor::RootBone,
            11 => Anchor::Camera,
            12 => Anchor::Water,
            13 => Anchor::Center,
            15 => Anchor::HealthBar,
            0 | 1 | 3 | 4 | 5 | 10 => Anchor::Model,
            other => Anchor::Game(other),
        }
    }
}

/// How a file attaches one control point.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Driver {
    pub point: usize,
    pub anchor: Anchor,
    /// Whether the point goes on following what it is attached to.
    pub follows: bool,
    pub offset: Vec3,
    /// Pitch, yaw and roll in degrees.
    pub angles: Vec3,
    /// Whose model it is: `parent`, `self_with_wearables`, or the effect's owner for all else.
    pub entity: String,
}

/// A named set of control points in a file, `preview` or `game` mostly.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Configuration {
    pub name: String,
    pub drivers: Vec<Driver>,
    /// The model and its sequence the effect was made on; empty when none is named.
    pub model: String,
    pub sequence: String,
}

/// Where a starting point comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Origin {
    /// A configuration of the file.
    File,
    /// Point 0 when no configuration has it: the game attaches it to what the effect plays on.
    Default,
    /// The effect reads it and neither sets it nor says what it is. Leave it unset, as the game does.
    Unknown,
}

/// A control point as it starts.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct StartPoint {
    pub point: usize,
    pub origin: Origin,
    pub anchor: Anchor,
    pub follows: bool,
    pub entity: String,
    /// Relative to the anchor; [`StartPoint::at`] puts it there.
    pub place: ControlPoint,
    /// Pitch, yaw and roll of `place`, in degrees.
    pub angles: Vec3,
    /// What the functions that read it take it for, each once. Empty when none does.
    pub kinds: Vec<PointKind>,
}

impl StartPoint {
    /// Whether it gives numbers, such as a radius or a color, and is no place in the scene.
    pub fn is_value(&self) -> bool {
        let numbers = |k: &PointKind| !k.is_place() && !matches!(k, PointKind::Snapshot | PointKind::Model);
        self.point != 0 && self.anchor == Anchor::Scene && !self.kinds.is_empty() && self.kinds.iter().all(numbers)
    }

    /// The point when what it is attached to is at `anchor`.
    pub fn at(&self, anchor: &ControlPoint) -> ControlPoint {
        let [x, y, z] = self.place.position;
        let turned = |[x, y, z]: Vec3| math::add(math::add(math::scale(anchor.forward, x), math::scale(anchor.left, y)), math::scale(anchor.up, z));
        match self.anchor {
            Anchor::Scene => self.place,
            Anchor::RootBone => *anchor,
            Anchor::Overhead | Anchor::Center | Anchor::HealthBar => ControlPoint { position: math::add(anchor.position, self.place.position), ..*anchor },
            Anchor::Water => ControlPoint { position: math::add(anchor.position, [0.0, 0.0, z]), ..*anchor },
            _ => ControlPoint {
                position: math::add(anchor.position, turned([x, y, z])),
                forward: turned(self.place.forward),
                left: turned(self.place.left),
                up: turned(self.place.up),
            },
        }
    }
}

/// The control points an effect starts with.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Start {
    /// The configuration they are from, by its place in the file.
    pub configuration: Option<usize>,
    /// By number, those with a value or read by the effect.
    pub points: Vec<StartPoint>,
}

pub(crate) fn configurations(system: ObjectRef<'_>) -> Result<Vec<Configuration>, SimError> {
    system.objects("m_controlPointConfigurations")?.into_iter().map(configuration).collect()
}

fn configuration(o: ObjectRef<'_>) -> Result<Configuration, SimError> {
    let preview = o.object("m_previewState")?;
    Ok(Configuration {
        name: text(o, "m_name")?,
        drivers: o.objects("m_drivers")?.into_iter().map(driver).filter_map(Result::transpose).collect::<Result<_, _>>()?,
        model: text(preview, "m_previewModel")?,
        sequence: text(preview, "m_sequenceName")?,
    })
}

fn driver(o: ObjectRef<'_>) -> Result<Option<Driver>, SimError> {
    let int = |name: &str| match o.effective(name)?.value() {
        Some(Value::Int(v)) => Ok::<i64, SimError>(*v),
        Some(Value::Enum(e)) => Ok(e.value),
        _ => Ok(0),
    };
    let vector = |name: &str| match o.effective(name)?.value() {
        Some(Value::Vector(v)) => Ok::<Vec3, SimError>(v.map(finite)),
        _ => Ok([0.0; 3]),
    };
    let kind = int("m_iAttachType")?;
    let Some(point) = usize::try_from(int("m_iControlPoint")?).ok().filter(|p| *p < POINTS) else { return Ok(None) };
    Ok(Some(Driver {
        point,
        anchor: Anchor::new(kind, &text(o, "m_attachmentName")?),
        // The others are placed once.
        follows: !matches!(kind, 0 | 2 | 4 | 8),
        offset: vector("m_vecOffset")?,
        angles: vector("m_angOffset")?,
        entity: text(o, "m_entityName")?,
    }))
}

fn text(o: ObjectRef<'_>, name: &str) -> Result<String, SimError> {
    Ok(match o.effective(name)?.value() {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    })
}

/// The configuration of a name, else `game`, else `preview`, as the game picks; without a name `preview`, else `game`.
fn pick(all: &[Configuration], name: Option<&str>) -> Option<usize> {
    let order = match name {
        Some(name) => [name, "game", "preview"],
        None => ["preview", "preview", "game"],
    };
    order.into_iter().find_map(|n| all.iter().position(|c| c.name.eq_ignore_ascii_case(n)))
}

/// A program and the place of its parent among those before it.
pub(crate) type System<'a> = (&'a Program, Option<usize>);

pub(crate) fn start(systems: &[System<'_>], name: Option<&str>) -> Start {
    let configurations = systems.first().map_or(&[][..], |(p, _)| p.configurations());
    let configuration = pick(configurations, name);
    let mut points: [Option<StartPoint>; POINTS] = std::array::from_fn(|_| None);
    // Of two for one point the later counts.
    for d in configuration.and_then(|i| configurations.get(i)).iter().flat_map(|c| &c.drivers) {
        let Some(point) = points.get_mut(d.point) else { continue };
        let place = ControlPoint::at(d.offset).turned(math::from_angles(d.angles));
        *point = Some(StartPoint {
            anchor: d.anchor.clone(),
            follows: d.follows,
            entity: d.entity.clone(),
            place,
            angles: d.angles,
            ..point_of(d.point, Origin::File)
        });
    }
    if let [first @ None, ..] = &mut points {
        *first = Some(StartPoint { anchor: Anchor::Model, follows: true, ..point_of(0, Origin::Default) });
    }
    let mut set: Vec<[Parts; POINTS]> = Vec::with_capacity(systems.len());
    for (program, parent) in systems {
        let above = parent.and_then(|p| Some((set.get(p)?, systems.get(p)?)));
        let mut own = above.map_or([Parts::default(); POINTS], |(set, _)| *set);
        let from_above =
            above.into_iter().flat_map(|(_, (p, _))| p.report().points()).filter(|u| u.of_children && u.group.is_none_or(|g| g == program.definition().group));
        for u in from_above.chain(program.report().points().filter(|u| !u.of_children)).filter(|u| u.sets) {
            if let Some(parts) = own.get_mut(u.point) {
                parts.add(u);
            }
        }
        for u in program.report().points().filter(|u| u.reads && !u.of_children) {
            let (Some(point), Some(parts)) = (points.get_mut(u.point), own.get(u.point)) else { continue };
            // What an effect sets itself is not open, and what reads and sets one is a setter.
            if point.is_none() && (u.sets || parts.cover(u)) {
                continue;
            }
            let kinds = &mut point.get_or_insert_with(|| point_of(u.point, Origin::Unknown)).kinds;
            if !kinds.contains(&u.kind) {
                kinds.push(u.kind);
            }
        }
        set.push(own);
    }
    Start { configuration, points: points.into_iter().flatten().collect() }
}

fn point_of(point: usize, origin: Origin) -> StartPoint {
    StartPoint {
        point,
        origin,
        anchor: Anchor::Scene,
        follows: false,
        entity: String::new(),
        place: ControlPoint::default(),
        angles: [0.0; 3],
        kinds: Vec::new(),
    }
}

/// What of a point the effect sets by itself.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Parts {
    position: [bool; 3],
    axes: bool,
    carried: bool,
}

impl Parts {
    pub(crate) fn add(&mut self, u: &PointUse) {
        match (u.component, u.kind) {
            (Some(c), _) => self.position.iter_mut().skip(c).take(1).for_each(|p| *p = true),
            (None, PointKind::Snapshot | PointKind::Model) => self.carried = true,
            (None, PointKind::Orientation) => self.axes = true,
            (None, kind) => {
                self.position = [true; 3];
                self.axes |= kind == PointKind::Placement;
            }
        }
    }

    pub(crate) fn cover(&self, u: &PointUse) -> bool {
        match (u.component, u.kind) {
            (Some(c), _) => self.position.get(c).copied().unwrap_or(false),
            (None, PointKind::Snapshot | PointKind::Model) => self.carried,
            (None, PointKind::Orientation) => self.axes,
            _ => self.position == [true; 3],
        }
    }

    /// What of the point a use takes that is not here; [`cover`](Self::cover) is content with the position of a place.
    pub(crate) fn missing(&self, u: &PointUse) -> Option<PointKind> {
        match (self.cover(u), u.component, u.kind) {
            (false, None, PointKind::Placement) if self.axes => Some(PointKind::Position),
            (false, ..) => Some(u.kind),
            (true, None, PointKind::Placement) if !self.axes => Some(PointKind::Orientation),
            _ => None,
        }
    }
}
