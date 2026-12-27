//! The control points a definition names, and giving them other numbers.

use std::collections::BTreeMap;

use s2_kv3::{Path, Seg, Val};

use super::defaults::{class_of, default_in, given_inside};
use super::kv::node_ref;
use super::{FloatSource, ObjectMut, ObjectRef, TransformInput, Value, ValueError};
use crate::schema::{schema, Type};
use crate::{List, ParticleFile, System, DEFINITION_CLASS};

/// The last control point a system has.
const LAST: i64 = 63;

/// How a control point is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointPlace {
    /// By a field of its own.
    Field,
    /// As one of consecutive points, by the first of them and a count or an end.
    Range,
    /// By nothing in the file: the function always takes this one.
    Fixed,
}

/// One control point a definition reads or sets.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PointUse {
    /// The field that holds the number (the first of a range), or the function for a fixed one.
    pub path: Path,
    /// 0 to 63, as the engine clamps it.
    pub point: i64,
    pub place: PointPlace,
    /// False when the number is the default of an absent field.
    pub stored: bool,
}

impl PointUse {
    /// The function that names the point; `None` when the definition does.
    pub fn function(&self) -> Option<(List, usize)> {
        List::at(&self.path)
    }

    /// The configuration that sets the point, by position in the file: what the effect starts with, not a use of it.
    pub fn configuration(&self) -> Option<usize> {
        match self.path.segs() {
            [Seg::Key(k), Seg::Index(i), ..] if k == "m_controlPointConfigurations" => Some(*i),
            _ => None,
        }
    }
}

/// What a new number is written to.
#[derive(Debug, Clone)]
enum Write {
    Number,
    /// Also the end of the range, which holds a number this much past its last point.
    WithEnd {
        field: &'static str,
        past: i64,
        last: i64,
    },
    /// A transform input stored as a bare number.
    Bare,
    /// Nothing: these lie between the ends of a path, which have their own fields. `down`: the ends may trade places.
    Between {
        down: bool,
    },
    Fixed,
}

#[derive(Debug, Clone)]
struct Found {
    path: Path,
    stored: bool,
    /// The points, both ends in.
    points: (i64, i64),
    /// The points that must stay consecutive; for a path its two ends as stored, which can be any number.
    span: (i64, i64),
    /// Whether the engine cuts none off or takes more of them than the file says.
    whole: bool,
    write: Write,
}

impl Found {
    fn uses(&self) -> impl Iterator<Item = PointUse> + '_ {
        let place = match self.write {
            Write::Fixed => PointPlace::Fixed,
            Write::Between { .. } => PointPlace::Range,
            _ if self.points.0 != self.points.1 => PointPlace::Range,
            _ => PointPlace::Field,
        };
        (self.points.0..=self.points.1).map(move |point| PointUse { path: self.path.clone(), point, place, stored: self.stored })
    }

    /// Whether any number it depends on changes.
    fn moves(&self, new: &impl Fn(i64) -> i64) -> bool {
        let (a, b) = self.span;
        (self.points.0..=self.points.1).any(|p| new(p) != p) || [a, b].into_iter().any(|p| end(p, new) != p)
    }

    /// Whether the new numbers name the same points as before.
    fn follows(&self, new: &impl Fn(i64) -> i64) -> bool {
        let (a, b) = self.span;
        match self.write {
            Write::Fixed => return false,
            // With no point between the ends there must be none after.
            Write::Between { down } if b.saturating_sub(a) <= 1 => {
                let gap = end(b, new).saturating_sub(end(a, new));
                return gap <= 1 && (!down || gap >= -1);
            }
            _ => {}
        }
        // Whole ones lie inside 0 to 63.
        self.whole && (a..=b).all(|p| new(p) - new(a) == p - a)
    }

    /// The uses that keep it from following: the ends of a path when there is nothing between them yet.
    fn stays(&self) -> Vec<PointUse> {
        let uses: Vec<PointUse> = self.uses().collect();
        if !uses.is_empty() {
            return uses;
        }
        [self.span.0, self.span.1]
            .map(|point| point.clamp(0, LAST))
            .map(|point| PointUse { path: self.path.clone(), point, place: PointPlace::Range, stored: self.stored })
            .into()
    }
}

/// The number the end of a path gets: below 0 it names no point, and past the last one it names that.
fn end(stored: i64, new: &impl Fn(i64) -> i64) -> i64 {
    let point = stored.min(LAST);
    match point < 0 || new(point) == point {
        true => stored,
        false => new(point),
    }
}

/// What an integer field of an object is.
enum Role {
    None,
    One,
    Many(i64),
    /// Up to the field, whose number is this much past the last point.
    To(&'static str, i64),
}

fn value(o: &ObjectRef<'_>, field: &str) -> Option<Value> {
    o.effective(field).ok()?.value().cloned()
}

fn int(o: &ObjectRef<'_>, field: &str) -> i64 {
    match value(o, field) {
        Some(Value::Int(v)) => v,
        Some(Value::Enum(e)) => e.value,
        _ => -1,
    }
}

fn is(o: &ObjectRef<'_>, field: &str) -> bool {
    matches!(value(o, field), Some(Value::Bool(true)))
}

fn float(o: &ObjectRef<'_>, field: &str) -> f64 {
    match value(o, field) {
        Some(Value::Float(v)) => v,
        _ => 0.0,
    }
}

/// Whether an integer field is named for a control point, not for a component or a count.
fn names_a_point(field: &str) -> bool {
    let point = ["CP", "ontrolPoint", "HeadLocation"].iter().any(|n| field.contains(n)) || field == "m_nWorldNoisePoint";
    point && !field.contains("Field") && !field.starts_with("m_nNum")
}

/// What a field of a class names, by what each class says of itself to the engine (slot 14).
fn role(o: &ObjectRef<'_>, field: &'static str) -> Role {
    let when = |on: bool| if on { Role::One } else { Role::None };
    match (o.class().name, field) {
        ("C_OP_SetChildControlPoints" | "C_OP_SetControlPointsToParticle" | "C_OP_SetControlPointsToModelParticles", "m_nFirstControlPoint")
        | ("C_OP_SetParentControlPointsToChildCP", "m_nFirstSourcePoint") => Role::Many(int(o, "m_nNumControlPoints")),
        ("C_OP_SetParentControlPointsToChildCP", "m_nChildControlPoint") => when(int(o, "m_nNumControlPoints") > 0),
        ("C_INIT_CreateFromCPs", "m_nMinCP") => Role::To("m_nMaxCP", 0),
        ("C_OP_SetControlPointPositionToRandomActiveCP", "m_nHeadLocationMin") => Role::To("m_nHeadLocationMax", 1),
        ("C_INIT_CreateFromCPs", "m_nMaxCP") | ("C_OP_SetControlPointPositionToRandomActiveCP", "m_nHeadLocationMax") => Role::None,
        ("C_INIT_InitialRepulsionVelocity", _) if names_a_point(field) => match field {
            _ if is(o, "m_bPerParticle") => Role::None,
            "m_nControlPointNumber" if !is(o, "m_bInherit") => Role::One,
            _ => Role::Many(2),
        },
        ("C_INIT_NormalOffset", "m_nControlPointNumber") => when(is(o, "m_bLocalCoords")),
        ("C_INIT_RandomColor", "m_nTintCP") => when(float(o, "m_flTintPerc") != 0.0),
        ("C_OP_CalculateVectorAttribute", "m_nControlPointInput1") => when(float(o, "m_flControlPointScale1") != 0.0),
        ("C_OP_CalculateVectorAttribute", "m_nControlPointInput2") => when(float(o, "m_flControlPointScale2") != 0.0),
        ("C_OP_PlanarConstraint", "m_nControlPointNumber") => when(!is(o, "m_bGlobalOrigin") || !is(o, "m_bGlobalNormal")),
        ("C_OP_RemapModelVolumetoCP", "m_nOutControlPointMaxNumber") => when(int(o, "m_nBBoxType") == 2),
        ("C_OP_RenderRopes", "m_nScaleCP1" | "m_nScaleCP2") => {
            let scales = ["m_flScaleVSizeByControlPointDistance", "m_flScaleVScrollByControlPointDistance", "m_flScaleVOffsetByControlPointDistance"];
            when(scales.iter().any(|s| float(o, s) > 0.0) && int(o, "m_nScaleCP1") > -1 && int(o, "m_nScaleCP2") > -1)
        }
        (_, "m_nHeadLocation") => when(!is(o, "m_bUseWorldLocation")),
        ("C_OP_SetControlPointToPlayer", "m_nRadiusCP") => when(int(o, "m_nPosition") == 3),
        ("C_OP_SetGravityToCP", "m_nCPOutput") => when(is(o, "m_bSetPosition") || is(o, "m_bSetOrientation")),
        (DEFINITION_CLASS, "m_nCullControlPoint") => when(float(o, "m_flCullRadius") > 0.0),
        (DEFINITION_CLASS, "m_nSnapshotControlPoint") => when(matches!(value(o, "m_hSnapshot"), Some(Value::Resource(s)) if !s.is_empty())),
        _ => when(names_a_point(field)),
    }
}

/// The flag that sends a path through the points between its ends, and whether it may run down.
fn path_through(class: &str) -> Option<(&'static str, bool)> {
    Some(match class {
        "C_INIT_CreateAlongPath" => ("m_bUseRandomCPs", false),
        "C_INIT_CreateSequentialPath" | "C_OP_LockToSavedSequentialPath" => ("m_bCPPairs", false),
        "C_INIT_CreateSequentialPathV2" | "C_OP_LockToSavedSequentialPathV2" => ("m_bCPPairs", true),
        _ => return None,
    })
}

struct Walk {
    out: Vec<Found>,
}

impl Walk {
    fn add(&mut self, path: Path, stored: bool, first: i64, last: i64, write: Write) {
        let points = (first.clamp(0, LAST), last.min(LAST));
        if last >= first && last >= 0 {
            // One number past the end is the last point; a range past it is cut.
            let whole = first == last || (first >= 0 && last <= LAST);
            let points = if first == last { (points.0, points.0) } else { points };
            self.out.push(Found { path, stored, points, span: points, whole, write });
        }
    }

    fn number(&mut self, o: &ObjectRef<'_>, field: &'static str, role: &Role, at: &Path, stored: bool) {
        let first = int(o, field);
        let stored = stored && o.field(field).is_ok_and(|f| f.node.is_some());
        let path = at.clone().key(field);
        match *role {
            Role::None => {}
            Role::One if first >= 0 => self.add(path, stored, first, first, Write::Number),
            Role::Many(count) if field != "m_nChildCP" || first >= 0 => {
                self.add(path, stored, first, first.saturating_add(count.saturating_sub(1)), Write::Number)
            }
            Role::To(end, past) => {
                let last = int(o, end).saturating_sub(past);
                self.add(path, stored, first, last, Write::WithEnd { field: end, past, last });
                // Its end may be counted only while it plays.
                let counted = matches!(value(o, "m_nDynamicCPCount"), Some(Value::FloatInput(f)) if !matches!(f.source, FloatSource::Literal(v) if v < 0.0));
                self.out.iter_mut().rev().take(usize::from(counted)).for_each(|f| f.whole = false);
            }
            Role::One | Role::Many(_) => {}
        }
    }

    /// The points an input takes, by its type.
    fn input(&mut self, ty: Type, o: &ObjectRef<'_>, at: &Path, stored: bool) {
        const POINT: &str = "m_nControlPoint";
        let kind = int(o, "m_nType");
        match (ty, kind) {
            // Noise for each particle starts from the particle.
            (Type::FloatInput("CPerParticleFloatInput"), 18) => {}
            (Type::FloatInput(_), 6..=9 | 13..=15 | 18) | (Type::VecInput(_), 7..=10) | (Type::TransformInput, 2) | (Type::ModelInput, 3) => {
                self.number(o, POINT, &Role::One, at, stored);
            }
            (Type::VecInput(_), 17) => {
                self.number(o, POINT, &Role::One, at, stored);
                self.number(o, "m_nDeltaControlPoint", &Role::One, at, stored);
            }
            (Type::VecInput(_), 11) => ["m_FloatComponentX", "m_FloatComponentY", "m_FloatComponentZ"].into_iter().for_each(|f| self.field(o, f, at, stored)),
            (Type::VecInput(_), 12..=14) => self.field(o, "m_FloatInterp", at, stored),
            (Type::TransformInput, 3) => {
                let first = int(o, POINT);
                let field = "m_nControlPointRangeMax";
                let last = int(o, field);
                let stored = stored && o.field(POINT).is_ok_and(|f| f.node.is_some());
                self.add(at.clone().key(POINT), stored, first, last.max(first), Write::WithEnd { field, past: 0, last });
            }
            _ => {}
        }
    }

    /// An input or embedded object, stored or as its default.
    fn field(&mut self, o: &ObjectRef<'_>, name: &'static str, at: &Path, stored: bool) {
        let Ok(f) = o.field(name) else { return };
        let ty = f.field.ty;
        // Only a transform names a point by its type's own default.
        if f.node.is_none() && f.field.default.is_none() && matches!(ty, Type::FloatInput(_) | Type::VecInput(_) | Type::ModelInput) {
            return;
        }
        let default = if f.node.is_none() { default_in(o.given(), f.owner, f.field) } else { None };
        let Some(n) = f.node.or_else(|| default.as_ref().map(|(n, _)| node_ref(n))) else { return };
        let (at, stored) = (at.clone().key(name), stored && f.node.is_some());
        match (class_of(ty), n.value) {
            (Some(class), Val::Object(m)) => {
                let Ok(inner) = ObjectRef::of(class, m) else { return };
                if matches!(ty, Type::Class(_)) {
                    self.object(&inner.with_given(given_inside(o.given(), f.field)), &at, stored);
                } else {
                    self.input(ty, &inner, &at, stored);
                }
            }
            (Some(_), _) if ty == Type::TransformInput => {
                if let Ok(TransformInput { control_point, .. }) = TransformInput::read(n) {
                    self.add(at, stored, control_point, control_point, Write::Bare);
                }
            }
            _ => {}
        }
    }

    fn object(&mut self, o: &ObjectRef<'_>, at: &Path, stored: bool) {
        let class = o.class().name;
        for (_, f) in schema().fields(class) {
            match f.ty {
                Type::Int32 => self.number(o, f.name, &role(o, f.name), at, stored),
                Type::Class("ControlPointReference_t") if matches!(role(o, f.name), Role::None) => {}
                Type::FloatInput(_) | Type::VecInput(_) | Type::TransformInput | Type::ModelInput | Type::Class(_) => self.field(o, f.name, at, stored),
                Type::Vec(Type::Class(c) | Type::Pointer(c)) if class != DEFINITION_CLASS || List::from_key(f.name).is_none() => {
                    let Some(n) = o.field(f.name).ok().and_then(|f| f.node) else { continue };
                    for (i, item) in n.items().enumerate() {
                        let Val::Object(m) = item.value else { continue };
                        if let Ok(item) = ObjectRef::of(c, m) {
                            self.object(&item, &at.clone().key(f.name).index(i), stored);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn between(&mut self, o: &ObjectRef<'_>, at: &Path) {
        let Some((_, down)) = path_through(o.class().name).filter(|(flag, _)| is(o, flag)) else { return };
        let Ok(p) = o.object("m_PathParams") else { return };
        let [a, b] = ["m_nStartControlPointNumber", "m_nEndControlPointNumber"].map(|f| int(&p, f));
        let (low, high) = if down { (a.min(b), a.max(b)) } else { (a, b) };
        self.out.push(Found {
            path: at.clone().key("m_PathParams"),
            stored: true,
            points: (low.saturating_add(1).clamp(0, LAST), high.saturating_sub(1).min(LAST)),
            span: (low, high),
            whole: low >= 0 && high <= LAST,
            write: Write::Between { down },
        });
    }
}

fn found(sys: &System<'_>) -> Result<Vec<Found>, ValueError> {
    let mut walk = Walk { out: Vec::new() };
    walk.object(&sys.typed()?, &Path::root(), true);
    let old = sys.behavior_version() < 3;
    for f in sys.all_functions() {
        let (o, at) = (f.typed()?, f.path());
        walk.object(&o, &at, true);
        walk.between(&o, &at);
        let fixed = match o.class().name {
            "C_OP_MoveToHitbox" | "C_OP_WorldCollideConstraint" => true,
            "C_OP_TwistAroundAxis" => old && is(&o, "m_bLocalSpace"),
            _ => false,
        };
        if fixed {
            walk.add(at, true, 0, 0, Write::Fixed);
        }
    }
    Ok(walk.out)
}

/// Sets the integer at a path, absent objects on the way stored as their defaults first.
fn put(mut o: ObjectMut<'_>, path: &[Seg], v: &Value) -> Result<(), ValueError> {
    match path {
        [Seg::Key(k)] => o.set(k, v),
        [Seg::Key(k), Seg::Index(i), rest @ ..] => put(o.item(k, *i)?, rest, v),
        [Seg::Key(k), rest @ ..] => put(o.object(k)?, rest, v),
        _ => Err(ValueError::NotAnObject(Path(path.to_vec()).to_string())),
    }
}

impl System<'_> {
    /// Every control point the definition and its functions read or set as they are now: in their own fields, in float,
    /// vector, transform and model inputs, in lists and in the control point configurations. Points a function sets on
    /// the children are among them; a field that something else turns off is not. An error when the file is not in the
    /// current format.
    pub fn points(&self) -> Result<Vec<PointUse>, ValueError> {
        Ok(found(self)?.iter().flat_map(Found::uses).collect())
    }
}

impl ParticleFile {
    /// Gives control points other numbers, all at once (so two can trade places), and returns how many places changed.
    /// `to` pairs an old number with its new one; the others stay. Children see their parent's points by number: change
    /// the files of a whole effect alike.
    ///
    /// The game's code sets points of an effect it starts by number too, over what the configuration says, and no file
    /// tells which. So only the files of a child are safe to renumber, not those of an effect the game asks for itself.
    ///
    /// Nothing changes when a use cannot follow ([`ValueError::PointsStay`] names each): a point a function always
    /// takes, or points of a range that would no longer be consecutive. Nor when two points this file uses would become one
    /// ([`ValueError::PointsMerge`]), since no later call could tell them apart; see [`ParticleFile::merge_points`]. A field
    /// something else turns off is no use: it keeps its number.
    pub fn renumber_points(&mut self, to: &[(i64, i64)]) -> Result<usize, ValueError> {
        self.renumber(to, false)
    }

    /// [`ParticleFile::renumber_points`], but points in use may become one.
    pub fn merge_points(&mut self, to: &[(i64, i64)]) -> Result<usize, ValueError> {
        self.renumber(to, true)
    }

    fn renumber(&mut self, to: &[(i64, i64)], merge: bool) -> Result<usize, ValueError> {
        if let Some(bad) = to.iter().flat_map(|(old, new)| [old, new]).find(|p| !(0..=LAST).contains(*p)) {
            return Err(ValueError::OutOfRange { what: "control point", value: bad.to_string() });
        }
        for (i, (old, new)) in to.iter().enumerate() {
            if let Some((_, other)) = to.iter().take(i).find(|(o, n)| o == old && n != new) {
                return Err(ValueError::PointTwice(*old, *other, *new));
            }
        }
        let new = |p: i64| to.iter().find(|(old, _)| *old == p).map_or(p, |(_, new)| *new);
        let all = found(&self.system())?;
        if !merge {
            let mut taken = BTreeMap::new();
            for point in all.iter().flat_map(|f| f.points.0..=f.points.1) {
                match taken.insert(new(point), point) {
                    Some(other) if other != point => return Err(ValueError::PointsMerge(other.min(point), other.max(point), new(point))),
                    _ => {}
                }
            }
        }
        let moved: Vec<Found> = all.into_iter().filter(|f| f.moves(&new)).collect();
        let stay: Vec<PointUse> = moved.iter().filter(|f| !f.follows(&new)).flat_map(Found::stays).collect();
        if !stay.is_empty() {
            return Err(ValueError::PointsStay(stay));
        }
        let mut next = self.clone();
        let mut changed = 0;
        for f in &moved {
            let first = new(f.points.0);
            let v = match f.write {
                Write::Bare => Value::Transform(TransformInput::control_point(first)?),
                Write::Between { .. } | Write::Fixed => continue,
                Write::Number | Write::WithEnd { .. } => Value::Int(first),
            };
            put(next.definition_mut()?, f.path.segs(), &v)?;
            if let (Write::WithEnd { field, past, last }, [parent @ .., _]) = (&f.write, f.path.segs()) {
                // An end below the first point means that one alone, and may stay below it.
                if *last >= f.points.0 || *last > first {
                    let path = Path(parent.to_vec()).key(*field);
                    put(next.definition_mut()?, path.segs(), &Value::Int(new(f.points.1) + past))?;
                }
            }
            changed += 1;
        }
        *self = next;
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// A new schema with another name for a point has to be looked at here.
    #[test]
    fn every_integer_of_the_schema_is_known() {
        let fields = || schema().classes.iter().flat_map(|c| c.fields).filter(|f| f.ty == Type::Int32).map(|f| f.name);
        let points: BTreeSet<&str> = fields().filter(|f| names_a_point(f)).collect();
        assert_eq!(points.len(), 115, "{points:?}");
        let others: BTreeSet<&str> = fields().filter(|f| !names_a_point(f) && ["CP", "Point", "Location"].iter().any(|n| f.contains(n))).collect();
        let components = others.iter().filter(|f| f.contains("Field")).count();
        let rest: Vec<&str> = others.into_iter().filter(|f| !f.contains("Field")).collect();
        assert_eq!((components, rest), (11, vec!["m_nFirstSourcePoint", "m_nNumControlPoints", "m_nNumPointsAlongPath", "m_nSnapShotStartPoint"]));
    }
}
