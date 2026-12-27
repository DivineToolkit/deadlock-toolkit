//! What a program can and cannot run, by name.

use std::fmt;

use s2_kv3::Path;
use s2_particle::List;

use crate::attribute::Attribute;
use crate::usage::PointUse;

/// One thing that is not run as in the game.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// This crate has no such class.
    Class,
    /// The engine drops the function on load: a class of another list, or not for this behavior version.
    Dropped,
    /// The field is set to something this crate does not run.
    Field { field: String },
    /// The field's value is of a kind this crate does not evaluate.
    Kind { field: String, kind: String },
    /// Not proven from the engine's code.
    Unproven(&'static str),
    /// The value of the field is evaluated by an unproven rule.
    UnprovenInput { field: String, why: &'static str },
    /// An initializer's input reads an attribute nothing stores. For later particles the engine then reads past the
    /// default, whatever its memory holds there; here it stays the default.
    Unstored(Attribute),
    /// Chosen by numbers the game draws from a stream that everything shares.
    Random { what: &'static str },
    /// Control points go with the models that the system draws. The caller, who has them, says where they are in
    /// [`Sim::step_with`](crate::Sim::step_with). Some emitters simulate a system anew when it is started or stopped; nobody
    /// is asked in those frames, so they leave this too.
    DrawnModel,
    /// On a model without hitboxes, or with none at the point, the game leaves the hitbox of these particles unset, and
    /// what follows hitboxes may leave them behind. Here it is the first, and they follow.
    /// [`Sim::unnumbered_points`](crate::Sim::unnumbered_points) tells beforehand where that can be.
    Unnumbered,
    /// The middle of the system hangs on the size of the models it draws. The caller, who has them, gives it with
    /// [`Sim::set_model_box`](crate::Sim::set_model_box).
    ModelBox,
    /// A light flickers by a light style of the game. The caller, who has the file, gives it with
    /// [`Sim::set_light_style`](crate::Sim::set_light_style).
    LightStyle,
    /// Particles live as long as the sheet of the texture they are drawn with, and
    /// [`World::sequence_times`](crate::world::World::sequence_times) gave no answer for it, so their lifetimes stay as they were.
    SheetTimes,
    /// It draws nothing, and what it does instead is not passed on.
    Unseen(&'static str),
    /// The field cannot be read.
    Unreadable(String),
}

impl Reason {
    pub(crate) fn inside(self, at: &str) -> Reason {
        match self {
            Reason::Field { field } => Reason::Field { field: format!("{at}.{field}") },
            Reason::Kind { field, kind } => Reason::Kind { field: format!("{at}.{field}"), kind },
            Reason::UnprovenInput { field, why } => Reason::UnprovenInput { field: format!("{at}.{field}"), why },
            other => other,
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reason::Class => f.write_str("the class is not implemented"),
            Reason::Dropped => f.write_str("the engine drops the function on load"),
            Reason::Field { field } => write!(f, "{field} is set and not run"),
            Reason::Kind { field, kind } => write!(f, "{field} is a {kind}, which is not evaluated"),
            Reason::Unproven(what) => write!(f, "not proven: {what}"),
            Reason::UnprovenInput { field, why } => write!(f, "{field} is not proven: {why}"),
            Reason::Unstored(a) => write!(f, "an input reads {a}, which nothing stores, and the engine reads past its memory"),
            Reason::Random { what } => write!(f, "{what} is chosen by random numbers of the game's own"),
            Reason::DrawnModel => f.write_str("control points go with the models it draws, which have to be given"),
            Reason::Unnumbered => f.write_str("on a model without hitboxes the game leaves open whether the particles follow it"),
            Reason::ModelBox => f.write_str("the size of the models it draws has to be given"),
            Reason::LightStyle => f.write_str("the light style by which it flickers has to be given"),
            Reason::SheetTimes => f.write_str("the times of the sheets it draws with have to be given"),
            Reason::Unseen(what) => write!(f, "draws nothing, but {what}"),
            Reason::Unreadable(why) => f.write_str(why),
        }
    }
}

/// How a function runs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum State {
    Implemented,
    /// Runs, with these differences.
    Approximate(Vec<Reason>),
    /// Does not run; the rest of the system does. With [`Reason::Dropped`] it does not run in the game either.
    Missing(Reason),
}

impl State {
    /// Adds a difference to a function that runs.
    pub(crate) fn differs(&mut self, reason: Reason) {
        match self {
            State::Implemented => *self = State::Approximate(vec![reason]),
            State::Approximate(all) => all.push(reason),
            State::Missing(_) => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FunctionReport {
    /// Where the function is in the file.
    pub path: Path,
    pub class: String,
    pub state: State,
    /// Why its results can differ from the game's in the last digits. This does not make it approximate.
    pub rounding: Vec<&'static str>,
    /// Off in the file, so the engine never runs it either.
    pub disabled: bool,
    /// Set to run only once the system is stopped. Classes that wait for the stop by themselves are not marked.
    pub endcap_only: bool,
    /// The control points it reads and sets, also when it does not run here.
    pub points: Vec<PointUse>,
}

impl FunctionReport {
    /// Whether the engine runs it, whatever this crate does.
    pub(crate) fn runs(&self) -> bool {
        !self.disabled && self.state != State::Missing(Reason::Dropped)
    }

    pub(crate) fn place(&self) -> (List, usize) {
        List::at(&self.path).unwrap_or((List::PreEmission, usize::MAX))
    }
}

/// A system the file names as a child. Only an [`Effect`](crate::Effect) plays it with its parent.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChildReport {
    pub name: String,
    /// Starts only when its parent is stopped and plays the endcap: see [`Sim::stop_now`](crate::Sim::stop_now).
    pub endcap_only: bool,
}

/// What a system's program runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SystemReport {
    /// Every function of the file, in engine order.
    pub functions: Vec<FunctionReport>,
    /// What the system itself asks for beyond its functions.
    pub system: Vec<Reason>,
    pub children: Vec<ChildReport>,
    /// The control points the system itself names, beyond its functions.
    pub points: Vec<PointUse>,
}

impl SystemReport {
    /// Whether everything the engine would run runs as in the game. The numbers are the game's only with its tables too:
    /// [`Sim::is_exact`](crate::Sim::is_exact). Exact means the same rules: the functions of [`rounding`](Self::rounding)
    /// can still differ in the last digits.
    pub fn is_exact(&self) -> bool {
        self.system.is_empty() && self.runs_exactly()
    }

    /// The same without what the system asks for beyond its functions.
    pub(crate) fn runs_exactly(&self) -> bool {
        self.active().all(|f| f.state == State::Implemented)
    }

    /// The functions the engine would run and this program does not.
    pub fn missing(&self) -> impl Iterator<Item = &FunctionReport> {
        self.active().filter(|f| matches!(f.state, State::Missing(_)))
    }

    /// The functions that run and whose results can differ from the game's in the last digits.
    pub fn rounding(&self) -> impl Iterator<Item = &FunctionReport> {
        self.active().filter(|f| !f.rounding.is_empty())
    }

    /// Every use of a control point by the system and the functions the engine would run.
    pub fn points(&self) -> impl Iterator<Item = &PointUse> {
        self.points.iter().chain(self.active().flat_map(|f| &f.points))
    }

    fn active(&self) -> impl Iterator<Item = &FunctionReport> {
        self.functions.iter().filter(|f| f.runs())
    }
}
