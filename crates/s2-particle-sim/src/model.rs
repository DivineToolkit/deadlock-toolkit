//! What stands at a control point: some classes put particles on its hitboxes or bones and carry them along.

mod held;
mod pick;
mod skin;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use s2_particle::typed::Value;

use crate::math::{self, Vec3};
use crate::op::{Build, BuildError, StepCx};
use crate::point::{ControlPoints, Transform, POINTS};
use crate::report::Reason;
use crate::step::Sim;
use crate::tree::Parent;
use crate::value::LightStyle;
pub(crate) use held::Held;
#[doc(hidden)]
pub use held::Hold;
pub use held::{DrawnModels, HeldModel, HeldPoint};
#[doc(hidden)]
pub use pick::{Pick, Picked, Tries};
#[doc(hidden)]
pub use skin::Skin;

/// The most that a file of the game asks for.
const MOST_TRIES: i32 = 10;

/// What of a model does not change while it moves.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModelShape {
    /// In the model's order.
    pub bones: Vec<Bone>,
    pub hitbox_sets: Vec<HitboxSet>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    /// Where it is in the model when nothing moves it: with its parents, not relative to them.
    pub bind: Transform,
}

/// What of a model's sequence counts for the size of the model while it plays.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct ModelSequence {
    pub name: String,
    /// The activities it can stand for.
    pub activities: Vec<String>,
    /// The least and greatest corner of its box, in the model's own space.
    pub corners: [Vec3; 2],
}

impl ModelSequence {
    pub fn new(name: impl Into<String>, corners: [Vec3; 2]) -> ModelSequence {
        ModelSequence { name: name.into(), activities: Vec::new(), corners }
    }

    pub fn with_activity(mut self, activity: impl Into<String>) -> ModelSequence {
        self.activities.push(activity.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct HitboxSet {
    pub name: String,
    pub boxes: Vec<Hitbox>,
}

impl ModelShape {
    /// Those of a set; of `default` when there is none of that name.
    fn hitboxes(&self, set: &str) -> &[Hitbox] {
        let find = |name: &str| self.hitbox_sets.iter().find(|s| s.name.eq_ignore_ascii_case(name));
        find(set).or_else(|| find("default")).map_or(&[], |s| &s.boxes)
    }

    fn placed(&self, b: &Hitbox, pose: &Pose) -> Placed {
        let bone = self.bones.iter().position(|bone| bone.name.eq_ignore_ascii_case(&b.bone));
        Placed::of(b.shape.bounds(), bone.map_or(pose.place, |k| pose.bone(k)))
    }
}

/// A volume that moves with a bone, in that bone's space.
#[derive(Debug, Clone, PartialEq)]
pub struct Hitbox {
    pub bone: String,
    pub shape: HitboxShape,
}

/// A hitbox's form. The game's particles take each as the box around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HitboxShape {
    /// Its least and greatest corner.
    Box {
        mins: Vec3,
        maxs: Vec3,
    },
    Sphere {
        center: Vec3,
        radius: f32,
    },
    /// Everything within `radius` of the line between the ends.
    Capsule {
        ends: [Vec3; 2],
        radius: f32,
    },
}

impl HitboxShape {
    /// The engine's particles know only boxes (`3A0410`).
    fn bounds(self) -> [Vec3; 2] {
        let (a, b, r) = match self {
            HitboxShape::Box { mins, maxs } => return [mins, maxs],
            HitboxShape::Sphere { center, radius } => (center, center, radius),
            HitboxShape::Capsule { ends: [a, b], radius } => (a, b, radius),
        };
        [std::array::from_fn(|k| a[k].min(b[k]) - r), std::array::from_fn(|k| a[k].max(b[k]) + r)]
    }
}

/// Where a model and its bones are during a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Pose {
    /// Of the whole model.
    pub place: Transform,
    /// Of each bone, in the order of [`ModelShape::bones`] and in the space of the control points. One left out is at `place`.
    pub bones: Vec<Transform>,
    /// The box the game would cull the model by: least and greatest corner along the axes of the world, relative to the
    /// position of `place`. It stands in for the hitboxes of a model without any. When not given it is made from all
    /// hitboxes, which is not what the game has.
    pub bounds: Option<[Vec3; 2]>,
}

impl Pose {
    /// The model as it was built, put at a place.
    pub fn rest(shape: &ModelShape, place: Transform) -> Pose {
        Pose { place, bones: shape.bones.iter().map(|b| place.then(b.bind)).collect(), bounds: None }
    }

    fn bone(&self, k: usize) -> Transform {
        self.bones.get(k).map_or(self.place, |t| Transform { scale: t.scale.abs(), ..*t })
    }
}

impl Transform {
    /// The rows of its matrix (`369280`).
    pub fn matrix(&self) -> math::Matrix {
        let rows = math::to_rows(self.rotation);
        std::array::from_fn(|r| {
            let [x, y, z] = if self.scale == 1.0 { rows[r] } else { math::scale(rows[r], self.scale) };
            [x, y, z, self.position[r]]
        })
    }

    /// What undoes it.
    fn back(&self) -> Transform {
        let [x, y, z, w] = self.rotation;
        let turn = Transform { position: [0.0; 3], rotation: [-x, -y, -z, w], scale: if self.scale == 0.0 { 1.0 } else { 1.0 / self.scale } };
        Transform { position: turn.place(math::scale(self.position, -1.0)), ..turn }
    }

    /// Where a transform relative to this one is: a bone from its parent's place and its own.
    pub fn then(&self, inner: Transform) -> Transform {
        Transform { position: self.place(inner.position), rotation: math::product(self.rotation, inner.rotation), scale: self.scale * inner.scale }
    }

    /// The way back from [`place`](Transform::place) (client `187CA70`).
    pub fn relative(&self, v: Vec3) -> Vec3 {
        let [x, y, z, w] = self.rotation;
        math::rotate([-x, -y, -z, w], math::sub(v, self.position).map(|d| d / self.scale))
    }
}

/// A hitbox where it was at a moment, or a bone with a box round it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[doc(hidden)]
pub struct Placed {
    pub mins: Vec3,
    pub maxs: Vec3,
    pub transform: Transform,
    pub volume: f32,
}

impl Placed {
    /// A place in the box, 0 to 1 along each side.
    pub fn at(&self, relative: Vec3) -> Vec3 {
        self.transform.place(std::array::from_fn(|k| (self.maxs[k] - self.mins[k]) * relative[k] + self.mins[k]))
    }

    fn of([mins, maxs]: [Vec3; 2], transform: Transform) -> Placed {
        Placed { mins, maxs, transform, volume: ((maxs[1] - mins[1]) * (maxs[0] - mins[0])) * (maxs[2] - mins[2]) }
    }
}

/// The hitboxes of what stands at a control point, now and the time before when a class asked.
#[derive(Debug, Clone)]
#[doc(hidden)]
pub struct Hitboxes {
    pub now: Arc<[Placed]>,
    pub before: Arc<[Placed]>,
    pub time: f32,
    pub time_before: f32,
    /// The sum of the volumes; the number of hitboxes when the first class to ask had no use for them.
    pub volume: f32,
    /// Whether the only one is the box round the model, for want of hitboxes.
    pub is_bounds: bool,
}

impl Default for Hitboxes {
    fn default() -> Self {
        Hitboxes { now: Arc::new([]), before: Arc::new([]), time: -1.0, time_before: 0.0, volume: 0.0, is_bounds: false }
    }
}

impl Hitboxes {
    /// Whether there are any and as many as before, so that each has moved.
    pub fn have_moved(&self) -> bool {
        !self.now.is_empty() && self.now.len() == self.before.len()
    }
}

/// Which hitboxes a class asks for.
#[derive(Debug, Clone, PartialEq)]
#[doc(hidden)]
pub struct HitboxInput {
    /// `None` when the function names no model.
    point: Option<usize>,
    set: String,
    bones: bool,
    or_bounds: bool,
}

impl HitboxInput {
    /// Whether it asks for the bones instead.
    pub fn uses_bones(&self) -> bool {
        self.bones
    }
}

impl HitboxInput {
    /// Whether the answer would be the box round the model, for want of hitboxes.
    fn gets_bounds(&self, model: Option<&ModelShape>) -> bool {
        self.or_bounds && !self.bones && model.is_none_or(|m| m.hitboxes(&self.set).is_empty())
    }
}

/// What a function wants of the models.
#[derive(Debug, Clone, Default)]
pub(crate) struct Asks {
    hitboxes: Vec<HitboxInput>,
    /// Whether it gives particles one of them by [`StepCx::pick`].
    picks: bool,
}

/// What one system knows of the models.
#[derive(Debug, Clone, Default)]
pub(crate) struct Models {
    pub(crate) points: Standings,
    /// Of the models that renderers draw, by name.
    boxes: Arc<BTreeMap<String, [Vec3; 2]>>,
    sequences: Arc<BTreeMap<String, Vec<ModelSequence>>>,
    translucent: Arc<BTreeSet<String>>,
    /// By name; they belong to no model but are given the same way.
    styles: Arc<BTreeMap<String, LightStyle>>,
    /// Whether particles got a hitbox whose number the game leaves unset.
    pub(crate) unnumbered: bool,
}

/// By control point.
#[derive(Debug, Clone, Default)]
pub(crate) struct Standings(Vec<Standing>);

#[derive(Debug, Clone, Default)]
struct Standing {
    model: Option<Arc<ModelShape>>,
    pose: Option<Arc<Pose>>,
    hitboxes: Hitboxes,
    /// Set when a system above draws the model the point is on.
    given: Option<Given>,
}

/// What a system above has at a point that goes with a model it draws.
#[derive(Debug, Clone, Copy)]
struct Given {
    /// How many systems up it is.
    levels: usize,
    or_bounds: bool,
}

/// The time and place of a question, and who else can be asked.
struct Asker<'a> {
    now: f32,
    points: &'a ControlPoints,
    parent: Option<&'a mut Parent>,
}

impl Standings {
    fn at(&mut self, point: usize) -> Option<&mut Standing> {
        if point >= POINTS {
            return None;
        }
        if self.0.len() <= point {
            self.0.resize_with(point + 1, Standing::default);
        }
        self.0.get_mut(point)
    }

    /// What is there at this time. The first to ask at a time decides for all, be it from a system below (`4EB80`).
    fn ask(&mut self, point: usize, input: &HitboxInput, volume: bool, asker: Asker<'_>) -> Option<&Hitboxes> {
        let standing = self.at(point)?;
        if standing.hitboxes.time != asker.now {
            let above = standing.given.zip(asker.parent).and_then(|(given, parent)| {
                let input = HitboxInput { or_bounds: given.or_bounds, ..input.clone() };
                Some(Arc::clone(&parent.ask(given.levels, point, &input)?.now))
            });
            match above {
                Some(found) => standing.take(found, asker.now),
                None => standing.refresh(input, volume, asker.now, Transform { scale: 1.0, ..asker.points.get(point).transform() }),
            }
        }
        Some(&standing.hitboxes)
    }
}

impl Parent {
    fn ask(&mut self, levels: usize, point: usize, input: &HitboxInput) -> Option<&Hitboxes> {
        if levels > 1 {
            return self.parent.as_deref_mut()?.ask(levels - 1, point, input);
        }
        self.standings.ask(point, input, false, Asker { now: self.time.current, points: &self.points, parent: self.parent.as_deref_mut() })
    }
}

impl Models {
    fn at(&mut self, point: usize) -> Option<&mut Standing> {
        self.points.at(point)
    }

    /// The box of a model a renderer draws.
    pub(crate) fn size(&self, name: &str) -> Option<[Vec3; 2]> {
        self.boxes.get(name).copied()
    }

    pub(crate) fn sequences(&self, name: &str) -> &[ModelSequence] {
        self.sequences.get(name).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn style(&self, name: &str) -> Option<&LightStyle> {
        self.styles.get(name)
    }

    pub(crate) fn is_translucent(&self, name: &str) -> bool {
        self.translucent.contains(name)
    }

    pub(crate) fn has(&self, point: Option<usize>) -> bool {
        point.and_then(|p| self.points.0.get(p)).is_some_and(|s| s.model.is_some())
    }
}

/// Round a bone, each way.
const BONE: f32 = 8.0;

impl Standing {
    /// Has what the system above found. The engine leaves the volume at 0.
    fn take(&mut self, found: Arc<[Placed]>, now: f32) {
        let h = &mut self.hitboxes;
        (h.is_bounds, h.volume) = (false, 0.0);
        h.before = std::mem::replace(&mut h.now, found);
        (h.time_before, h.time) = (h.time, now);
    }

    /// Asks anew when the time is another than at the last question (`4EB80`).
    fn refresh(&mut self, input: &HitboxInput, volume: bool, now: f32, at: Transform) {
        let new: Arc<[Placed]> = self.fill(input, volume, at).into();
        let is_bounds = input.gets_bounds(self.model.as_deref());
        let h = &mut self.hitboxes;
        h.is_bounds = is_bounds;
        h.volume = new.iter().fold(0.0, |all, b| b.volume + all);
        h.before = std::mem::replace(&mut h.now, new);
        (h.time_before, h.time) = (h.time, now);
    }

    /// What the engine asks for at a new time; `at` is the control point's own place.
    fn fill(&self, input: &HitboxInput, volume: bool, at: Transform) -> Vec<Placed> {
        let bone = |t: Transform| Placed { volume: 0.0, ..Placed::of([[-BONE; 3], [BONE; 3]], t) };
        let Some(model) = self.model.as_deref() else {
            // What the game answers for a point without an object (client `1869560`, `186A950`).
            return match input {
                HitboxInput { bones: true, .. } => vec![bone(at)],
                HitboxInput { or_bounds: true, .. } => vec![self.bounds(at)],
                _ => Vec::new(),
            };
        };
        let pose = self.pose(model, at);
        if input.bones {
            // `4E750`
            return if model.bones.is_empty() { vec![bone(pose.place)] } else { (0..model.bones.len()).map(|k| bone(pose.bone(k))).collect() };
        }
        let mut all: Vec<Placed> = model.hitboxes(&input.set).iter().map(|b| model.placed(b, &pose)).collect();
        if model.bones.is_empty() {
            // `4DB40`
            all.truncate(1);
        }
        if all.is_empty() && input.or_bounds {
            return vec![self.bounds(at)];
        }
        if !volume {
            all.iter_mut().for_each(|b| b.volume = 1.0);
        }
        all
    }

    fn pose(&self, model: &ModelShape, at: Transform) -> Cow<'_, Pose> {
        self.pose.as_deref().map_or_else(|| Cow::Owned(Pose::rest(model, at)), Cow::Borrowed)
    }

    /// The box round the model, along the axes of the world.
    fn bounds(&self, at: Transform) -> Placed {
        let Some(model) = self.model.as_deref() else { return Placed::of([[0.0; 3]; 2], Transform::IDENTITY) };
        let pose = self.pose(model, at);
        let position = pose.place.position;
        let bounds = pose.bounds.unwrap_or_else(|| around(model.hitbox_sets.iter().flat_map(|s| &s.boxes).map(|b| model.placed(b, &pose)), position));
        Placed::of(bounds, Transform { position, ..Transform::IDENTITY })
    }
}

/// The box round some others, relative to a position.
fn around(boxes: impl Iterator<Item = Placed>, from: Vec3) -> [Vec3; 2] {
    let corners = boxes.flat_map(|b| (0..8u8).map(move |c| b.at([c & 1, c >> 1 & 1, c >> 2].map(f32::from))));
    let all = corners.map(|c| math::sub(c, from));
    let both = all.map(|c| [c, c]).reduce(|[a, b], [c, d]| [std::array::from_fn(|k| a[k].min(c[k])), std::array::from_fn(|k| b[k].max(d[k]))]);
    both.unwrap_or([[0.0; 3]; 2])
}

impl Sim {
    /// Puts a model at a control point, or takes it away, for this system and all below it; false past the last point.
    /// Without a pose it stands as it was built where the control point is, which is not something the game does.
    ///
    /// At a point that an operator puts on a model the system draws, the systems below know only that one: this model is
    /// for the system itself, and all they get of it are its hitboxes, while [`step_with`](Sim::step_with) has no answer.
    pub fn set_model(&mut self, point: usize, model: Option<Arc<ModelShape>>) -> bool {
        self.cx.each_child(|c| _ = c.set_model(point, model.clone()));
        let Some(at) = self.cx.models.at(point) else { return false };
        at.pose = at.pose.take().filter(|_| model.is_some());
        at.model = model;
        true
    }

    /// The control points at which this system can come to [`Reason::Unnumbered`] with the models it has now, told without
    /// playing: where it puts particles on a model that has no hitboxes for it, or on none, and something follows them.
    /// When it is empty that remark never comes; ask again after a model changed. Ask each of [`Sim::systems`]. A
    /// point can be among them although its particles are never made, and one that got a better model stays among them
    /// until a function asks for its hitboxes again.
    ///
    /// What [`step_with`](Sim::step_with) is answered changes models too. In a frame of several steps one without hitboxes
    /// can come to a point the system itself holds, and the next step make particles on it: that is told only afterwards.
    pub fn unnumbered_points(&self) -> Vec<usize> {
        if !self.program().follows_hitboxes() {
            return Vec::new();
        }
        let running = || self.program().functions.iter().filter(|f| f.built.is_some() && !f.gate.is_disabled()).map(|f| &f.asks);
        let picked = |point| running().any(|a| a.picks && a.hitboxes.iter().any(|h| h.point == Some(point)));
        // Whoever asks first decides for the others, so each of them counts.
        let unset = |point: usize| {
            let standing = self.cx.models.points.0.get(point);
            let model = standing.and_then(|s| s.model.as_deref());
            let asks = || running().flat_map(|a| &a.hitboxes).any(|h| h.point == Some(point) && h.gets_bounds(model));
            // The last answer stays through a restart until the time is another.
            standing.is_some_and(|s| s.hitboxes.is_bounds) || standing.is_none_or(|s| s.given.is_none()) && asks()
        };
        (0..POINTS).filter(|p| picked(*p) && unset(*p)).collect()
    }

    /// Says how large a model is that the system or one below it draws, by its name in
    /// [`ModelSettings::models`](crate::draw::ModelSettings::models): the least and greatest corner of all its meshes, in its
    /// own space. Only what asks for the middle of the system reads it.
    pub fn set_model_box(&mut self, name: &str, corners: [Vec3; 2]) {
        self.cx.each_child(|c| c.set_model_box(name, corners));
        Arc::make_mut(&mut self.cx.models.boxes).insert(name.to_owned(), corners);
    }

    /// Gives one of the game's light styles, for the lights here and below that name it in
    /// [`OmniSettings::style`](crate::draw::OmniSettings::style). Without it they shine evenly.
    pub fn set_light_style(&mut self, name: &str, style: LightStyle) {
        self.cx.each_child(|c| c.set_light_style(name, style.clone()));
        Arc::make_mut(&mut self.cx.models.styles).insert(name.to_owned(), style);
    }

    /// Gives the sequences of such a model, all and in its order. While it is animated the box of the one that plays counts
    /// and not that of the meshes. Of several with the activity a renderer names the first counts, where the game's
    /// client picks one. Give none for a model that has neither skinned meshes nor flexes its animations drive
    /// (`FLAG_HAS_SKINNED_MESHES`, `FLAG_ANIMATION_DRIVEN_FLEXES`): the game counts it as one without. A model with
    /// sequences can have a turn among the renderers; see [`ModelBatch::in_turn`](crate::draw::ModelBatch::in_turn).
    pub fn set_model_sequences(&mut self, name: &str, sequences: Vec<ModelSequence>) {
        self.cx.each_child(|c| c.set_model_sequences(name, sequences.clone()));
        Arc::make_mut(&mut self.cx.models.sequences).insert(name.to_owned(), sequences);
    }

    /// Says whether the game counts such a model as translucent. Its loader does when a mesh the model shows by default, of
    /// whatever level of detail, has a draw call whose material, the model's own, is translucent (`FLAG_TRANSLUCENT`,
    /// meshsystem `1BB40`, `27210`). It is when the shader sets the attribute `translucent`, always or by a feature, and not
    /// `overlay`, which takes it back. Not a full list: `pbr.vfx` sets it with `F_TRANSLUCENT`, `F_CLOAK` or `F_GLASS`,
    /// `generic.vfx` with `F_TRANSLUCENT`, `cosmic_veil.vfx` always. Adding light or testing alpha alone is not enough.
    /// Only [`ModelBatch::in_turn`](crate::draw::ModelBatch::in_turn) and what follows from it read this.
    pub fn set_model_translucent(&mut self, name: &str, translucent: bool) {
        self.cx.each_child(|c| c.set_model_translucent(name, translucent));
        let all = Arc::make_mut(&mut self.cx.models.translucent);
        _ = if translucent { all.insert(name.to_owned()) } else { all.remove(name) };
    }

    /// Moves the model at a control point from the next frame on, below this system too; false past the last point. The
    /// control point itself stays: move it with [`set_point`](Sim::set_point).
    pub fn set_pose(&mut self, point: usize, pose: Arc<Pose>) -> bool {
        self.cx.each_child(|c| _ = c.set_pose(point, Arc::clone(&pose)));
        self.cx.models.at(point).map(|at| at.pose = Some(pose)).is_some()
    }
}

impl StepCx {
    /// The hitboxes at this time of the step; `None` when the function names no model. The first class to ask at a time
    /// decides for all of the system which set, hitboxes or bones, and `volume`: whether they are weighed by it (`4EB80`).
    pub fn hitboxes(&mut self, input: &HitboxInput, volume: bool) -> Option<Hitboxes> {
        let point = input.point?;
        let asker = Asker { now: self.time.current, points: &self.points, parent: self.parent.as_deref_mut() };
        self.models.points.ask(point, input, volume, asker).cloned()
    }

    /// A place for a new particle; see [`Pick::pick`]. The game never sets the number of the box round a model, so
    /// particles name any hitbox there; here it is the first, and [`Sim::remarks`] tells.
    pub fn pick(&mut self, pick: &Pick, hitboxes: &Hitboxes, number: &mut i32) -> Picked {
        self.models.unnumbered |= hitboxes.is_bounds;
        pick.pick(hitboxes, &mut self.random, number)
    }

    /// The least and greatest corner of the box round the model of `input`, in the world; `None` without a model.
    pub fn model_bounds(&mut self, input: &HitboxInput) -> Option<[Vec3; 2]> {
        let point = input.point?;
        let at = self.points.get(point).transform();
        let standing = self.models.at(point).filter(|s| s.model.is_some())?;
        let b = standing.bounds(Transform { scale: 1.0, ..at });
        Some([math::add(b.mins, b.transform.position), math::add(b.maxs, b.transform.position)])
    }

    /// Whether a control point has a model.
    pub fn has_model(&self, point: Option<usize>) -> bool {
        self.models.has(point)
    }
}

impl Build<'_> {
    /// The hitboxes of the model at a control point, by the class's `m_HitboxSetName` and `m_bUseBones`.
    pub fn hitboxes(&mut self, point: Option<usize>) -> Result<HitboxInput, BuildError> {
        let (set, bones) = (self.text("m_HitboxSetName")?, self.bool("m_bUseBones")?);
        let input = HitboxInput { point, set, bones, or_bounds: self.definition().hitboxes_or_bounds };
        self.asks.hitboxes.push(input.clone());
        Ok(input)
    }

    /// How often a class tries to find a place inside the model. Each particle takes as long as it has tries. No class can
    /// call [`StepCx::pick`] without it: [`Sim::unnumbered_points`] knows them by that.
    pub fn tries(&mut self) -> Result<Tries, BuildError> {
        self.asks.picks = true;
        let tries = self.int("m_nForceInModel")?;
        if !(0..=MOST_TRIES).contains(&tries) {
            return Err(BuildError(Reason::Field { field: format!("m_nForceInModel = {tries}") }));
        }
        Ok(Tries(tries))
    }

    /// The control point whose model an input names. A model by name does not run.
    pub fn model_input(&mut self, field: &str) -> Result<Option<usize>, BuildError> {
        match self.value(field)? {
            Some(Value::Model(m)) => match m.kind.value {
                0 => Ok(None),
                3 => Ok(usize::try_from(m.control_point).ok().filter(|p| *p < POINTS)),
                v => Err(BuildError(Reason::Kind { field: field.to_owned(), kind: m.kind.name.map_or_else(|| format!("model type {v}"), str::to_owned) })),
            },
            Some(_) => Err(self.shape(field)),
            None => Err(self.no_default(field)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::point::ControlPoint;

    const QUARTER: f32 = std::f32::consts::FRAC_1_SQRT_2;

    fn at(position: Vec3) -> Transform {
        Transform { position, ..Transform::IDENTITY }
    }

    fn cube(bone: &str, half: f32) -> Hitbox {
        Hitbox { bone: bone.into(), shape: HitboxShape::Box { mins: [-half; 3], maxs: [half; 3] } }
    }

    fn model() -> Arc<ModelShape> {
        let bone = |name: &str, p| Bone { name: name.into(), bind: at(p) };
        let set = |name: &str, boxes| HitboxSet { name: name.into(), boxes };
        Arc::new(ModelShape {
            bones: vec![bone("root", [0.0; 3]), bone("head", [0.0, 0.0, 60.0])],
            hitbox_sets: vec![set("default", vec![cube("root", 1.0), cube("Head", 2.0)]), set("hand", vec![cube("tail", 3.0)]), set("none", vec![])],
        })
    }

    fn ask(set: &str, bones: bool, or_bounds: bool) -> HitboxInput {
        HitboxInput { point: Some(0), set: set.into(), bones, or_bounds }
    }

    #[test]
    fn round_volumes_become_boxes() {
        assert_eq!(HitboxShape::Sphere { center: [1.0, 2.0, 3.0], radius: 2.0 }.bounds(), [[-1.0, 0.0, 1.0], [3.0, 4.0, 5.0]]);
        let capsule = HitboxShape::Capsule { ends: [[4.0, 0.0, 0.0], [0.0, 8.0, 0.0]], radius: 1.0 };
        assert_eq!(capsule.bounds(), [[-1.0, -1.0, -1.0], [5.0, 9.0, 1.0]]);
    }

    #[test]
    fn a_point_without_a_model_answers_like_the_game() {
        let none = Standing::default();
        let here = at([5.0, 6.0, 7.0]);
        assert!(none.fill(&ask("default", false, false), true, here).is_empty());
        let bounds = none.fill(&ask("default", false, true), true, here);
        assert_eq!((bounds.len(), bounds[0].at([1.0; 3])), (1, [0.0; 3]));
        let bone = none.fill(&ask("default", true, true), true, here);
        assert_eq!((bone.len(), bone[0].at([0.0, 0.5, 1.0])), (1, [-3.0, 6.0, 15.0]));
    }

    #[test]
    fn hitboxes_follow_their_bones() {
        // A quarter turn about z at 100 along x.
        let place = Transform { position: [100.0, 0.0, 0.0], rotation: [0.0, 0.0, QUARTER, QUARTER], scale: 2.0 };
        let shape = model();
        let standing = Standing { pose: Some(Arc::new(Pose::rest(&shape, place))), model: Some(shape), ..Standing::default() };
        let all = standing.fill(&ask("DEFAULT", false, true), true, Transform::IDENTITY);
        assert_eq!(all.iter().map(|b| b.volume).collect::<Vec<_>>(), [8.0, 64.0]);
        assert_eq!(all[1].transform.position, [100.0, 0.0, 120.0]);
        let corner = all[1].at([1.0, 0.5, 0.5]);
        assert!(math::sub(corner, [100.0, 4.0, 120.0]).iter().all(|d| d.abs() < 1e-4), "{corner:?}");
    }

    #[test]
    fn sets_and_bones_that_are_missing_have_a_stand_in() {
        let place = at([10.0, 0.0, 0.0]);
        let standing = Standing { model: Some(model()), ..Standing::default() };
        assert_eq!(standing.fill(&ask("no such", false, true), false, place).len(), 2);
        assert_eq!(standing.fill(&ask("hand", false, true), false, place)[0].transform, place);
        assert!(standing.fill(&ask("none", false, false), false, place).is_empty());
        // All hitboxes: 3 each way round the root, and up to 62.
        let bounds = standing.fill(&ask("none", false, true), false, place);
        assert_eq!((bounds[0].mins, bounds[0].maxs, bounds[0].transform), ([-3.0; 3], [3.0, 3.0, 62.0], place));
    }

    // 4DB40
    #[test]
    fn a_model_without_bones_has_one_hitbox() {
        let shape = ModelShape { bones: Vec::new(), ..(*model()).clone() };
        let standing = Standing { model: Some(Arc::new(shape)), ..Standing::default() };
        let all = standing.fill(&ask("default", false, true), true, Transform::IDENTITY);
        assert_eq!(all.iter().map(|b| b.volume).collect::<Vec<_>>(), [8.0]);
    }

    #[test]
    fn the_first_to_ask_at_a_time_decides() {
        let mut standings = Standings(vec![Standing { model: Some(model()), ..Standing::default() }]);
        let mut ask_at = |set: &str, volume, now, x| {
            let mut points = ControlPoints::default();
            points.set(0, ControlPoint::at([x, 0.0, 0.0]), now);
            standings.ask(0, &ask(set, false, true), volume, Asker { now, points: &points, parent: None }).cloned().unwrap_or_default()
        };
        let h = ask_at("default", true, 0.0, 1.0);
        assert!((h.volume, h.time_before) == (72.0, -1.0) && !h.have_moved());
        let h = ask_at("hand", false, 0.0, 2.0);
        assert_eq!((h.now.len(), h.volume), (2, 72.0));
        let h = ask_at("default", false, 0.5, 3.0);
        assert!(h.have_moved());
        assert_eq!((h.before[0].transform.position[0], h.now[0].transform.position[0], h.volume), (1.0, 3.0, 2.0));
    }
}
