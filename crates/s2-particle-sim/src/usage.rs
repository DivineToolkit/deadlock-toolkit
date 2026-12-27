//! Which control points a function reads and sets, and what they are to it.
//!
//! Every class of the engine answers this itself (slot 14 of a function, slot 1 of an input). Functions this crate cannot
//! run are reported like the others.

mod classes;

use s2_particle::schema::{schema, DefaultValue, Type};
use s2_particle::typed::{Effective, FloatSource, ObjectRef, Value, VecInput};

use crate::attribute::Attribute;
use crate::math::Vec3;
use crate::point::POINTS;
use crate::slots::{each_input, Input};

/// What a control point is to the field that names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum PointKind {
    /// Numbers without a further meaning.
    Value,
    Position,
    Orientation,
    /// Position and orientation.
    Placement,
    Direction,
    /// Red, green and blue, mostly 0 to 255: the scale of the input that reads it says.
    Color,
    Scale,
    Velocity,
    /// The point carries a particle snapshot.
    Snapshot,
    /// The point carries a model or what has one.
    Model,
}

impl PointKind {
    /// Whether the point is somewhere, not a value given through a point.
    pub fn is_place(self) -> bool {
        matches!(self, PointKind::Position | PointKind::Orientation | PointKind::Placement)
    }

    /// What the engine puts forward for a point nobody set (`394DD0`).
    pub fn usual(self) -> Vec3 {
        match self {
            PointKind::Direction => [0.0, 0.0, 1.0],
            PointKind::Color => [255.0; 3],
            PointKind::Scale | PointKind::Velocity => [1.0; 3],
            _ => [0.0; 3],
        }
    }

    /// What the value of an attribute is (`394CE0`).
    fn of(a: i64) -> PointKind {
        match Attribute::new(a) {
            Some(Attribute::POSITION | Attribute::PREVIOUS_POSITION) => PointKind::Position,
            Some(Attribute::TINT | Attribute::GLOW) => PointKind::Color,
            Some(Attribute::NORMAL) => PointKind::Direction,
            _ => match a {
                24 | 25 | 28 | 29 | 31 | 32 | 35..=37 => PointKind::Model,
                _ => PointKind::Value,
            },
        }
    }
}

/// One use of a control point by a field.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PointUse {
    pub point: usize,
    /// 0 to 2 when only one number of its position counts.
    pub component: Option<usize>,
    pub kind: PointKind,
    pub reads: bool,
    pub sets: bool,
    /// The point is one of the children's, not the system's own.
    pub of_children: bool,
    /// The only children it is for: those of this `m_nGroupID`.
    pub group: Option<i32>,
    /// The number of those that get it, the first in the file's order.
    pub at_most: Option<usize>,
    /// The field, with those it is inside of: `m_InputValue`, `m_PathParams.m_nStartControlPointNumber`.
    pub field: String,
    /// The engine counts it as a value; inputs always name places to it.
    pub(crate) value: bool,
    /// What it sets it sets in every step, not only once or when something else is so.
    pub(crate) steady: bool,
}

#[derive(Debug, Clone, Copy)]
struct Does {
    reads: bool,
    sets: bool,
    of_children: bool,
}

const READS: Does = Does { reads: true, sets: false, of_children: false };

struct Found<'a> {
    object: ObjectRef<'a>,
    uses: Vec<PointUse>,
}

impl Found<'_> {
    fn value(&self, field: &str) -> Option<Value> {
        let mut object = self.object;
        let mut names = field.split('.').peekable();
        loop {
            let name = names.next()?;
            if names.peek().is_none() {
                debug_assert!(object.field(name).is_ok(), "{} has no {name}", object.class().name);
                return effective(object, name);
            }
            object = object.object(name).ok()?;
        }
    }

    fn int(&self, field: &str) -> i64 {
        match self.value(field) {
            Some(Value::Int(v)) => v,
            Some(Value::Enum(e)) => e.value,
            _ => -1,
        }
    }

    fn is(&self, field: &str) -> bool {
        matches!(self.value(field), Some(Value::Bool(true)))
    }

    fn float(&self, field: &str) -> f64 {
        match self.value(field) {
            Some(Value::Float(v)) => v,
            _ => 0.0,
        }
    }

    // `394DD0`, `394ED0`
    fn add(&mut self, field: &str, point: i64, component: Option<i64>, kind: PointKind, does: Does) {
        let Ok(point) = usize::try_from(point) else { return };
        let Does { reads, sets, of_children } = does;
        let (component, sets) = match component.map(usize::try_from) {
            None => (None, sets),
            Some(Ok(c)) if c < 3 => (Some(c), sets),
            // It reads something, but not the number it names.
            Some(Ok(_)) if reads => (None, false),
            Some(_) => return,
        };
        let point = point.min(POINTS - 1);
        let new = PointUse {
            point,
            component,
            kind,
            reads,
            sets,
            of_children,
            group: None,
            at_most: None,
            field: field.to_owned(),
            value: !kind.is_place(),
            steady: true,
        };
        if !self.uses.contains(&new) {
            self.uses.push(new);
        }
    }

    fn whole(&mut self, field: &str, kind: PointKind, does: Does) {
        self.add(field, self.int(field), None, kind, does);
    }

    fn part(&mut self, field: &str, component: &str, kind: PointKind, does: Does) {
        self.add(field, self.int(field), Some(self.int(component)), kind, does);
    }

    /// A part of which a negative component is read too, unlike others where it stands for none.
    fn any_part(&mut self, field: &str, component: &str, kind: PointKind, does: Does) {
        self.add(field, self.int(field), Some(self.int(component)).filter(|c| *c >= 0), kind, does);
    }

    fn range(&mut self, field: &str, points: std::ops::Range<i64>, kind: PointKind, does: Does) {
        for p in points.start.max(0)..points.end.min(POINTS as i64) {
            self.add(field, p, None, kind, does);
        }
    }

    /// An input names places to the engine whatever it takes from them; what it takes is worth more to a page.
    fn input(&mut self, field: &str, point: i64, component: Option<i64>, kind: PointKind) {
        let before = self.uses.len();
        self.add(field, point, component, kind, READS);
        self.uses.iter_mut().skip(before).for_each(|u| u.value = kind == PointKind::Model);
    }

    // `38CA00`
    fn float_input(&mut self, field: &str, source: &FloatSource, per_particle: bool) {
        match source {
            FloatSource::ControlPoint { control_point, component } => self.input(field, *control_point, Some(*component).filter(|c| *c >= 0), PointKind::Value),
            FloatSource::ControlPointChangeAge { control_point }
            | FloatSource::ControlPointSpeed { control_point }
            | FloatSource::ControlPointDistance { control_point } => self.input(field, *control_point, None, PointKind::Position),
            // One per particle starts from the particle instead.
            FloatSource::Noise(n) if !per_particle => self.input(field, n.control_point, None, PointKind::Position),
            _ => {}
        }
    }

    // `3960E0`
    fn vector_input(&mut self, field: &str, input: &VecInput, value: PointKind) {
        match input {
            VecInput::ControlPoint { control_point, .. } => self.input(field, *control_point, None, value),
            VecInput::ControlPointRelativePosition { control_point, .. } => self.input(field, *control_point, None, PointKind::Placement),
            VecInput::ControlPointRelativeDir { control_point, .. } => self.input(field, *control_point, None, PointKind::Orientation),
            VecInput::ControlPointDelta { control_point, delta_control_point } => {
                self.input(field, *control_point, None, PointKind::Position);
                self.input(field, *delta_control_point, None, PointKind::Position);
            }
            VecInput::Components(all) => all.iter().for_each(|f| self.float_input(field, &f.source, false)),
            VecInput::Gradient { input, .. } | VecInput::InterpClamped { input, .. } | VecInput::InterpOpen { input, .. } => {
                self.float_input(field, &input.source, false);
            }
            _ => {}
        }
    }

    fn inputs(&mut self) {
        let writes = output(self.object);
        let mut all = Vec::new();
        each_input(self.object, &mut |i| {
            if let Input::Field { path, object, name } = i {
                all.push((path, object, name));
            }
        });
        for (path, object, name) in all {
            match effective(object, name) {
                Some(Value::FloatInput(f)) => {
                    let ty = object.field(name).ok().map(|f| f.field.ty);
                    self.float_input(&path, &f.source, matches!(ty, Some(Type::FloatInput("CPerParticleFloatInput"))));
                }
                Some(Value::VecInput(v)) => {
                    let kind = if is_color(object, name) { PointKind::Color } else { writes.unwrap_or(PointKind::Position) };
                    self.vector_input(&path, &v, kind);
                }
                // `396F70`
                Some(Value::Transform(t)) => {
                    let kind = if t.use_orientation { PointKind::Placement } else { PointKind::Position };
                    let last = match t.kind.value {
                        2 => t.control_point,
                        3 => t.range_max.max(t.control_point),
                        _ => continue,
                    };
                    for p in t.control_point.max(0)..=last.min(POINTS as i64 - 1) {
                        self.input(&path, p, None, kind);
                    }
                }
                // `393920`
                Some(Value::Model(m)) if m.kind.value == 3 => self.input(&path, m.control_point, None, PointKind::Model),
                _ => {}
            }
        }
    }
}

fn effective(object: ObjectRef<'_>, name: &str) -> Option<Value> {
    // Nothing but a transform reads a control point by default, and defaults take long to make.
    let f = object.field(name).ok()?;
    if f.node.is_none() && f.field.default.is_none() && matches!(f.field.ty, Type::FloatInput(_) | Type::VecInput(_) | Type::ModelInput) {
        return None;
    }
    object.effective(name).ok()?.value().cloned()
}

/// Whether a vector input is a color by default.
fn is_color(object: ObjectRef<'_>, name: &str) -> bool {
    let default = object.field(name).ok().and_then(|f| f.field.default);
    // The default of the sprite renderers' own is not known.
    name == "m_vecColorScale" || matches!(default, Some(DefaultValue::Members(m)) if m.contains(&("m_nType", DefaultValue::Str("PVEC_TYPE_LITERAL_COLOR"))))
}

/// What the attribute a function writes is.
fn output(object: ObjectRef<'_>) -> Option<PointKind> {
    let field = ["m_nOutputField", "m_nFieldOutput"].into_iter().find(|f| object.field(f).is_ok_and(|f| f.field.ty == Type::AttributeIndex))?;
    match object.effective(field).ok()? {
        Effective::Stored(Value::Int(a)) | Effective::Default(Value::Int(a), _) => Some(PointKind::of(a)),
        _ => None,
    }
}

/// The control points of one function, those of its inputs last.
pub(crate) fn of_function(object: ObjectRef<'_>, behavior_version: i64) -> Vec<PointUse> {
    let mut found = Found { object, uses: Vec::new() };
    classes::add(&mut found, behavior_version);
    found.inputs();
    let group = object.field("m_nChildGroupID").is_ok().then(|| found.int("m_nChildGroupID") as i32);
    let at_most = match object.class().name {
        "C_OP_SetPerChildControlPoint" | "C_OP_SetPerChildControlPointFromAttribute" if !found.is("m_bNumBasedOnParticleCount") => Some("m_nNumControlPoints"),
        "C_OP_SetParentControlPointsToChildCP" => Some("m_nNumControlPoints"),
        _ => None,
    }
    .map(|field| found.int(field).max(0) as usize);
    for u in found.uses.iter_mut().filter(|u| u.of_children) {
        (u.group, u.at_most) = (group, at_most);
    }
    let sometimes = matches!(object.class().name, "C_OP_SetControlPointToImpactPoint" | "C_OP_SetControlPointOrientationToCPVelocity");
    let once = ["m_bSetOnce", "m_bRunOnce"].into_iter().any(|name| object.field(name).is_ok() && found.is(name));
    found.uses.iter_mut().for_each(|u| u.steady = !sometimes && !once);
    found.uses
}

/// The control points the definition itself names.
pub(crate) fn of_system(object: ObjectRef<'_>) -> Vec<PointUse> {
    let mut found = Found { object, uses: Vec::new() };
    if found.float("m_flCullRadius") > 0.0 {
        found.whole("m_nCullControlPoint", PointKind::Position, READS);
    }
    if matches!(found.value("m_hSnapshot"), Some(Value::Resource(s)) if !s.is_empty()) {
        found.whole("m_nSnapshotControlPoint", PointKind::Snapshot, Does { reads: false, sets: true, of_children: false });
    }
    found.whole("m_nSortOverridePositionCP", PointKind::Position, READS);
    found.whole("m_nSkipRenderControlPoint", PointKind::Value, READS);
    found.whole("m_nAllowRenderControlPoint", PointKind::Value, READS);
    found.uses
}

/// Whether a class derives from another.
fn is_a(object: ObjectRef<'_>, base: &str) -> bool {
    schema().derives_from(object.class().name, base)
}
