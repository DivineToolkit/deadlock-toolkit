//! What the systems of one effect know of each other.

use std::ops::BitOr;

use crate::math::{Quat, Vec3};
use crate::model::Standings;
use crate::op::StepCx;
use crate::point::{ControlPoint, ControlPoints};
use crate::step::{Sim, Stop, Time};
use crate::store::Particles;

/// What can happen to a particle of the parent that makes a child emit; the engine's `EventTypeSelection_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Events(u32);

impl Events {
    pub const NONE: Events = Events(0);
    pub const SPAWNED: Events = Events(1);
    pub const KILLED: Events = Events(2);
    pub const COLLISION: Events = Events(4);
    pub const FIRST_COLLISION: Events = Events(8);
    /// Stuck where it met something.
    pub const COLLISION_STOPPED: Events = Events(16);
    pub const KILLED_ON_COLLISION: Events = Events(32);
    /// Removed by one of the classes that cull, which raise it besides killing.
    pub const CULLED: Events = Events(1024);
    /// Born with a lifetime of 0 or less.
    pub const CULLED_ON_SPAWN: Events = Events(2048);

    /// The events of a field that holds them. One that nothing raises never happens, nor does what stands for 0.
    pub fn from_bits(bits: i64) -> Events {
        Events(if bits == 0 { 1 << 31 } else { bits as u32 })
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn has_any(self, other: Events) -> bool {
        self.0 & other.0 != 0
    }
}

impl BitOr for Events {
    type Output = Events;

    fn bitor(self, other: Events) -> Events {
        Events(self.0 | other.0)
    }
}

/// Where a system is in its effect.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Place {
    /// Its position in [`Effect::systems`](crate::Effect::systems).
    pub(crate) system: usize,
    pub(crate) endcap_only: bool,
    pub(crate) delay: f32,
}

/// The system above, as a child sees it while it runs itself.
#[derive(Debug, Clone)]
pub struct Parent {
    particles: Particles,
    pub(crate) points: ControlPoints,
    pub(crate) time: Time,
    pub(crate) standings: Standings,
    pub(crate) parent: Option<Box<Parent>>,
    children: Vec<Child>,
}

impl Parent {
    pub fn particles(&self) -> &Particles {
        &self.particles
    }

    pub fn points(&self) -> &ControlPoints {
        &self.points
    }

    pub fn time(&self) -> &Time {
        &self.time
    }

    /// The system above that one.
    pub fn parent(&self) -> Option<&Parent> {
        self.parent.as_deref()
    }

    /// The other children of the parent, in its order.
    pub fn peers(&self) -> impl Iterator<Item = &Sim> {
        self.children.iter().filter_map(Child::sim)
    }
}

/// A child in its parent's list.
#[derive(Debug, Clone)]
pub(crate) struct Child(Option<Box<Sim>>);

impl Child {
    pub(crate) fn new(sim: Sim) -> Child {
        Child(Some(Box::new(sim)))
    }

    /// `None` only while the child runs.
    pub(crate) fn sim(&self) -> Option<&Sim> {
        self.0.as_deref()
    }

    fn sim_mut(&mut self) -> Option<&mut Sim> {
        self.0.as_deref_mut()
    }
}

/// Changes one control point of a system and of all below it, each at its own time.
type Change<'a> = &'a dyn Fn(&mut ControlPoints, f32) -> bool;

impl StepCx {
    /// The system above; `None` for one that plays on its own.
    pub fn parent(&self) -> Option<&Parent> {
        self.parent.as_deref()
    }

    /// The parent's particles this emission answers, while it does so; they still have all their values.
    pub fn event(&self) -> &[usize] {
        &self.event
    }

    /// How many particles an emitter makes for each of them, by which initializers find the one a new particle is for.
    pub fn per_event(&self) -> f32 {
        self.per_event
    }

    /// Set by an emitter that answers events, before it creates.
    pub fn set_per_event(&mut self, n: f32) {
        self.per_event = n;
    }

    /// Whether this system starts only when its parent is stopped with an endcap.
    pub fn is_endcap_only(&self) -> bool {
        self.endcap_only
    }

    /// The systems below, in the file's order. Operators pick them by [`Sim::group`].
    pub fn children(&self) -> impl Iterator<Item = &Sim> {
        self.children.iter().filter_map(Child::sim)
    }

    pub(crate) fn children_mut(&mut self) -> impl Iterator<Item = &mut Sim> {
        self.children.iter_mut().filter_map(Child::sim_mut)
    }

    /// Runs `f` on child `k`, which sees this system as its parent meanwhile.
    pub(crate) fn with_child<T>(&mut self, k: usize, f: impl FnOnce(&mut Sim) -> T) -> Option<T> {
        let mut child = self.children.get_mut(k)?.0.take()?;
        child.cx.planes = std::mem::take(&mut self.planes);
        child.cx.parent = Some(Box::new(Parent {
            particles: std::mem::take(&mut self.particles),
            points: std::mem::replace(&mut self.points, ControlPoints::none()),
            time: self.time,
            standings: std::mem::take(&mut self.models.points),
            parent: self.parent.take(),
            children: std::mem::take(&mut self.children),
        }));
        let out = f(&mut child);
        self.planes = std::mem::take(&mut child.cx.planes);
        if let Some(parent) = child.cx.parent.take() {
            let Parent { particles, points, standings, parent, children, time: _ } = *parent;
            (self.particles, self.points, self.parent, self.children) = (particles, points, parent, children);
            self.models.points = standings;
        }
        if let Some(slot) = self.children.get_mut(k) {
            slot.0 = Some(child);
        }
        Some(out)
    }

    pub(crate) fn each_child(&mut self, mut f: impl FnMut(&mut Sim)) {
        for k in 0..self.children.len() {
            self.with_child(k, &mut f);
        }
    }

    /// After particles were removed, children that keep the parent's id of theirs look for its new place (`3712C`).
    pub(crate) fn tell_places(&mut self) {
        for child in self.children.iter_mut().filter_map(Child::sim_mut) {
            child.cx.particles.follow(&self.particles);
        }
    }

    // `360E0`, `3E9D0`
    fn change_points(&mut self, change: Change<'_>) -> bool {
        self.children.iter_mut().filter_map(Child::sim_mut).for_each(|c| _ = c.cx.change_points(change));
        change(&mut self.points, self.time.current)
    }

    /// Moves a control point of this system and of all below it; false past the last one.
    pub fn set_point(&mut self, index: usize, point: ControlPoint) -> bool {
        self.change_points(&|points, now| points.set(index, point, now))
    }

    /// Moves a control point and leaves its axes alone.
    pub fn place_point(&mut self, index: usize, position: Vec3) -> bool {
        self.change_points(&|points, now| points.place(index, position, now))
    }

    /// Moves a control point along one axis (`279700`): `value` gives the new number from the one there. The engine takes a
    /// fourth component, reads 0 for it and only counts the point as moved.
    pub fn place_point_component(&mut self, index: usize, component: usize, value: impl FnOnce(f32) -> f32) -> bool {
        let mut position = self.points.get(index).position;
        match position.get_mut(component) {
            Some(c) => *c = value(*c),
            None if component == 3 => {}
            None => return false,
        }
        self.place_point(index, position)
    }

    /// Turns a control point where it is.
    pub fn turn_point(&mut self, index: usize, rotation: Quat) -> bool {
        self.change_points(&|points, now| points.turn(index, rotation, now))
    }

    /// Gives a control point its three axes as they are, not through a rotation.
    pub fn orient_point(&mut self, index: usize, axes: [Vec3; 3]) -> bool {
        self.change_points(&|points, now| points.orient(index, axes, now))
    }

    /// Moves a control point of the parent, or with `root` of the topmost system, and so of all below it, this system
    /// among them. Without a parent it is the system's own.
    pub fn place_point_above(&mut self, root: bool, index: usize, position: Vec3) -> bool {
        self.change_points_above(root, &|points, now| points.place(index, position, now))
    }

    /// The same for the axes.
    pub fn turn_point_above(&mut self, root: bool, index: usize, rotation: Quat) -> bool {
        self.change_points_above(root, &|points, now| points.turn(index, rotation, now))
    }

    /// The same for three axes given as they are.
    pub fn orient_point_above(&mut self, root: bool, index: usize, axes: [Vec3; 3]) -> bool {
        self.change_points_above(root, &|points, now| points.orient(index, axes, now))
    }

    fn change_points_above(&mut self, root: bool, change: Change<'_>) -> bool {
        let mut above = self.parent.as_deref_mut();
        while let Some(p) = above {
            change(&mut p.points, p.time.current);
            p.children.iter_mut().filter_map(Child::sim_mut).for_each(|c| _ = c.cx.change_points(change));
            above = p.parent.as_deref_mut().filter(|_| root);
        }
        self.change_points(change)
    }

    /// Moves a control point of child `k`, in the order of [`children`](StepCx::children), and of all below it.
    pub fn place_child_point(&mut self, k: usize, index: usize, position: Vec3) -> bool {
        self.child_mut(k).is_some_and(|c| c.cx.place_point(index, position))
    }

    /// Gives a control point of child `k` a position and axes.
    pub fn set_child_point(&mut self, k: usize, index: usize, point: ControlPoint) -> bool {
        self.child_mut(k).is_some_and(|c| c.cx.set_point(index, point))
    }

    fn child_mut(&mut self, k: usize) -> Option<&mut Sim> {
        self.children.get_mut(k).and_then(Child::sim_mut)
    }

    /// Puts child `k` to sleep: it does nothing until it is woken, and counts as finished if its emitters do
    /// (`18028AB70`). What it had stays.
    pub fn put_child_to_sleep(&mut self, k: usize) {
        if let Some(c) = self.child_mut(k) {
            c.sleep();
        }
    }

    /// Sets the time of child `k` to 0, which wakes it.
    pub fn wake_child(&mut self, k: usize) {
        if let Some(c) = self.child_mut(k) {
            c.cx.time.current = 0.0;
        }
    }

    /// Makes the functions of child `k` and of all below it begin anew; time and particles stay (`3FCF0`, mode 0).
    pub fn restart_child(&mut self, k: usize) {
        self.with_child(k, Sim::restart_functions);
    }

    /// Lets the emitters of child `k` and of all below it emit again, out of a stop (`4C7B0`).
    pub fn start_child(&mut self, k: usize) {
        self.with_child(k, |c| c.start_emitters(false));
    }

    /// Freezes the system after this step and all below it now, until they are stopped or start anew (`47010`).
    pub fn freeze(&mut self) {
        self.freezes = true;
        self.each_child(Sim::freeze);
    }

    /// Stops child `k` at once.
    pub fn stop_child(&mut self, k: usize, stop: Stop) {
        self.with_child(k, |c| c.stop_now(stop));
    }
}
