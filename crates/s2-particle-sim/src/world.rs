//! What is around an effect: some classes draw lines through the world to find the ground or a wall.

use std::fmt::Debug;
use std::sync::Arc;

use crate::math::{self, Quat, Vec3};
use crate::op::{Build, BuildError, StepCx};
use crate::step::Sim;

mod planes;

#[doc(hidden)]
pub use planes::{Again, Look, Plane, Planes};

/// The world a simulation plays in, set with [`Sim::set_world`]. What it does not answer is as in the
/// game outside its main world.
pub trait World: Debug + Send + Sync {
    /// What the line meets first; `None` when nothing.
    fn trace(&self, ray: &Ray) -> Option<Hit>;

    /// The names of a model's sequences, in the order that particles number them by; `None` when there is no such model.
    /// Asked once by each function that gives particles a sequence by its name, so set the world before the first step.
    fn sequences(&self, _model: &str) -> Option<Vec<String>> {
        None
    }

    /// The total time the sheet of a texture gives each of its sequences, by the sequence's number and 0 for a number it does
    /// not have; an empty list when the texture has no sheet. `None` says that nobody knows, and then
    /// [`Sim::remarks`] has [`Reason::SheetTimes`](crate::Reason::SheetTimes). Functions that set lifetimes by it ask until
    /// they get an answer, so set the world before the first step.
    fn sequence_times(&self, _texture: &str) -> Option<Vec<f32>> {
        None
    }

    /// The wind at a place, in units a second. The game has none outside its main world (client `186F530`).
    fn wind(&self, _at: Vec3) -> Vec3 {
        [0.0; 3]
    }

    /// The sum of the winds whose volumes the place is in; the same holds for it (client `186B030`).
    fn wind_in_volumes(&self, _at: Vec3) -> Vec3 {
        [0.0; 3]
    }

    /// How large the object of a control point is; 1 without one, and for a number below 0 (client `186E940`).
    fn object_scale(&self, _point: i32) -> f32 {
        1.0
    }

    /// Where the effect is seen from. Without a player the game answers the origin, looking along +X (client `186DD60`,
    /// `186DB20`).
    fn view(&self) -> View {
        View::default()
    }

    /// Whether the box from `min` to `max` can be seen. Without a player nothing is (client `1873B40`).
    fn is_in_sight(&self, _min: Vec3, _max: Vec3) -> bool {
        false
    }

    /// How much of a ball can be seen, from 0 to 1. The game asks the graphics card; nothing hides it unless told.
    fn visible_share(&self, _at: Vec3, _radius: f32) -> f32 {
        1.0
    }
}

/// A camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub eye: Vec3,
    /// Turns +X to where it looks, +Y to its left and +Z to its top.
    pub rotation: Quat,
}

impl Default for View {
    fn default() -> Self {
        View { eye: [0.0; 3], rotation: math::IDENTITY }
    }
}

/// A line and what it can meet.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Ray {
    pub start: Vec3,
    pub end: Vec3,
    /// The engine's bits of what stops it. Of their names only [`WATER`] is known.
    pub mask: u64,
    pub group: Group,
    pub set: TraceSet,
    /// The control point whose object it goes through.
    pub ignore: Option<usize>,
}

impl Ray {
    /// A line to ask a [`World`] with: an empty mask, no group, all objects and none left out. Set the other fields as needed.
    pub fn new(start: Vec3, end: Vec3) -> Ray {
        Ray { start, end, mask: 0, group: Group::None, set: TraceSet::All, ignore: None }
    }
}

/// The bits a class adds to [`Ray::mask`] when its lines stop at water.
pub const WATER: u64 = 0x18000;

/// `m_CollisionGroupName`; every other name counts as none (client `1869300`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Group {
    #[default]
    None,
    Debris,
    Interactive,
    Npc,
    Actor,
    Passable,
}

/// `m_nTraceSet`: the objects a line can meet, by how they move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum TraceSet {
    #[default]
    All,
    Static,
    StaticAndKeyframed,
    Dynamic,
}

/// Where a line ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// How far along the line, 0 to 1. Some classes go by this, others by the position.
    pub fraction: f32,
    pub position: Vec3,
    pub normal: Vec3,
    /// Whether the line starts inside of something.
    pub start_solid: bool,
    /// Whether it met the map and not an object in it.
    pub is_world: bool,
}

impl Hit {
    /// What the game answers for a line that meets nothing (client `187C97E`).
    fn miss(ray: &Ray) -> Hit {
        Hit { fraction: 1.0, position: ray.end, normal: math::unit(math::sub(ray.start, ray.end)), start_solid: false, is_world: true }
    }
}

/// A world with nothing in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Empty;

impl World for Empty {
    fn trace(&self, _: &Ray) -> Option<Hit> {
        None
    }
}

/// Endless flat ground, met from above and from below. At 0 it is what the game itself puts in place of the map for every
/// effect outside the main world, and what a simulation has unless told otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FlatGround {
    pub z: f32,
}

impl World for FlatGround {
    // Client `187C598`.
    fn trace(&self, ray: &Ray) -> Option<Hit> {
        let (from, to) = (ray.start[2] - self.z, ray.end[2] - self.z);
        // A line that starts on the ground goes on.
        if from == 0.0 || to * from > 0.0 || (to * from).is_nan() {
            return None;
        }
        let fraction = if from == to { f32::from(u8::from(-to >= 0.0)) } else { ((0.0 - from) / (to - from)).clamp(0.0, 1.0) };
        let position = math::add(math::scale(math::sub(ray.end, ray.start), fraction), ray.start);
        Some(Hit { fraction, position, normal: [0.0, 0.0, 1.0], start_solid: false, is_world: true })
    }
}

impl Sim {
    /// Puts this system and all below it in a world, from the next line a class draws on; before the first step to have it
    /// from the start. A new simulation is above [`FlatGround`] at 0.
    pub fn set_world(&mut self, world: Arc<dyn World>) {
        self.cx.each_child(|c| c.set_world(Arc::clone(&world)));
        self.cx.world = world;
    }
}

impl StepCx {
    /// Where a line ends; one that meets nothing has a fraction of 1 and ends at its end.
    pub fn trace(&self, ray: &Ray) -> Hit {
        self.world.trace(ray).unwrap_or_else(|| Hit::miss(ray))
    }

    /// What a model's sequences are called; see [`World::sequences`].
    pub fn sequences(&self, model: &str) -> Option<Vec<String>> {
        self.world.sequences(model)
    }

    /// How long the sequences of a texture's sheet take; see [`World::sequence_times`].
    pub fn sequence_times(&mut self, texture: &str) -> Option<Vec<f32>> {
        let times = self.world.sequence_times(texture);
        self.untimed |= times.is_none();
        times
    }

    /// See [`World::wind`].
    pub fn wind(&self, at: Vec3) -> Vec3 {
        self.world.wind(at)
    }

    /// See [`World::wind_in_volumes`].
    pub fn wind_in_volumes(&self, at: Vec3) -> Vec3 {
        self.world.wind_in_volumes(at)
    }

    /// See [`World::object_scale`].
    pub fn object_scale(&self, point: i32) -> f32 {
        self.world.object_scale(point)
    }

    /// See [`World::view`].
    pub fn view(&self) -> View {
        self.world.view()
    }

    /// Whether the [box](StepCx::bounds) round the system can be seen. The class must ask for that box.
    pub fn is_in_sight(&self) -> bool {
        let [min, max] = self.bounds;
        self.world.is_in_sight(min, max)
    }

    /// The planes of one kind, 0 to 2, that the topmost system keeps for all below it (+216).
    pub fn planes(&mut self, kind: usize) -> &mut Planes {
        &mut self.planes[kind.min(2)]
    }
}

impl Build<'_> {
    /// What the lines of a class meet, by its fields and its own mask. The class fills in where each starts and ends.
    /// `ignore` is the number of a control point, or -1.
    pub fn ray(&mut self, mask: u64, ignore: i32) -> Result<Ray, BuildError> {
        let name = self.text("m_CollisionGroupName")?;
        let named =
            [("DEBRIS", Group::Debris), ("INTERACTIVE", Group::Interactive), ("NPC", Group::Npc), ("ACTOR", Group::Actor), ("PASSABLE", Group::Passable)];
        let group = named.into_iter().find(|(n, _)| name.eq_ignore_ascii_case(n)).map_or(Group::None, |(_, g)| g);
        let set = match self.choice("m_nTraceSet")? {
            1 => TraceSet::Static,
            2 => TraceSet::StaticAndKeyframed,
            3 => TraceSet::Dynamic,
            _ => TraceSet::All,
        };
        Ok(Ray { mask, group, set, ignore: usize::try_from(ignore).ok(), ..Ray::new([0.0; 3], [0.0; 3]) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn met(z: f32, start: Vec3, end: Vec3) -> Option<(f32, Vec3)> {
        FlatGround { z }.trace(&Ray::new(start, end)).map(|h| (h.fraction, h.position))
    }

    // Client 187C598
    #[test]
    fn the_ground_stops_what_crosses_it_from_either_side() {
        assert_eq!(met(0.0, [1.0, 2.0, 30.0], [5.0, 2.0, -10.0]), Some((0.75, [4.0, 2.0, 0.0])));
        assert_eq!(met(0.0, [0.0, 0.0, -10.0], [0.0, 0.0, 30.0]), Some((0.25, [0.0; 3])));
        assert_eq!(met(20.0, [0.0, 0.0, 30.0], [0.0, 0.0, -10.0]), Some((0.25, [0.0, 0.0, 20.0])));
        // To the ground is far enough; from the ground, or beside it, nothing is met.
        assert_eq!(met(0.0, [0.0, 0.0, 8.0], [4.0, 0.0, 0.0]), Some((1.0, [4.0, 0.0, 0.0])));
        assert_eq!(met(0.0, [0.0; 3], [0.0, 0.0, -10.0]), None);
        assert_eq!(met(0.0, [0.0, 0.0, 8.0], [0.0, 0.0, 1.0]), None);
        assert_eq!(met(0.0, [0.0, 0.0, f32::NAN], [0.0, 0.0, 1.0]), None);
    }

    // Client 187C97E
    #[test]
    fn a_line_that_meets_nothing_ends_at_its_end() {
        let miss = Hit::miss(&Ray::new([0.0, 0.0, 50.0], [0.0, 0.0, 10.0]));
        assert_eq!((miss.fraction, miss.position, miss.normal), (1.0, [0.0, 0.0, 10.0], [0.0, 0.0, 1.0]));
        assert!(!miss.start_solid);
    }
}
