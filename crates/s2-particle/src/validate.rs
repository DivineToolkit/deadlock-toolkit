//! What the engine does with a file that the editor should tell a modder: the whole file refused, part of it dropped
//! or read differently, references that do not resolve (feature `schema`).

mod effect;

use std::fmt;

use s2_kv3::{NodeRef, Path, Val};

use crate::schema::{schema, Type};
use crate::typed::{ObjectRef, Value, ValueError};
use crate::view::List;
use crate::{Error, Format, ParticleFile, System};

pub use effect::{validate_effect, EffectFile, EffectProblem, EffectReport, EffectRule, Steering, MAX_EFFECT_DEPTH};

/// How bad a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// The engine refuses the file or drops or misreads part of it.
    Error,
    /// Harmless to the engine, but not what the file seems to say.
    Warning,
}

/// The rule a problem breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Rule {
    /// The format is too old for the engine to convert: the file fails to load.
    Unconvertible,
    /// The format GUID names no format the crate knows: the game is newer than the crate, and nothing else is checked.
    UnknownFormat,
    /// The engine's own converter would fail (or crash) on the file.
    Conversion,
    /// A `_class` the engine does not know or cannot create: the file fails to load.
    UnknownClass,
    /// A function in a list its class does not belong to: the engine warns "Function not found" and does not run it.
    WrongList,
    /// A function the behavior version drops on load (`MParticleMinVersion` / `MParticleMaxVersion`).
    VersionGate,
    /// A function without `MGPUParticleFunction` in a GPU system: dropped on load.
    NotGpu,
    /// `m_bDisableOperator`: dropped on load from behavior version 5 on.
    Disabled,
    /// A resource name without the resource flag: the file fails to load.
    Unflagged,
    /// Containers nested deeper than 64: the file fails to load.
    TooDeep,
    /// A reference the caller's resolver does not find.
    Unresolved,
    /// A control point number past 63: a system has 64.
    ControlPoint,
    /// A control point number below -1; functions read a negative one as none.
    NegativeControlPoint,
    /// A value the engine reads differently from what is stored: a wrong type, an enum name it does not know.
    Misread,
    /// A key the schema does not have: never read.
    UnknownField,
}

/// One problem, where it is and what the engine does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    pub rule: Rule,
    pub path: Path,
    pub message: String,
}

impl Problem {
    /// The function it is in; `None` for one of the definition itself.
    pub fn function(&self) -> Option<(List, usize)> {
        List::at(&self.path)
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        write!(f, "{s}: {}: {}", self.path, self.message)
    }
}

/// Every problem of a file, in document order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub problems: Vec<Problem>,
}

impl Report {
    pub fn errors(&self) -> impl Iterator<Item = &Problem> {
        self.problems.iter().filter(|p| p.severity == Severity::Error)
    }

    pub fn warnings(&self) -> impl Iterator<Item = &Problem> {
        self.problems.iter().filter(|p| p.severity == Severity::Warning)
    }

    /// No error: the engine loads the file and runs every function in it.
    pub fn is_clean(&self) -> bool {
        self.errors().next().is_none()
    }

    /// The problems `before` does not have, such as those a change made. Where one is does not matter, as functions move.
    pub fn new_since<'a>(&'a self, before: &Report) -> Vec<&'a Problem> {
        let mut old: Vec<_> = before.problems.iter().map(|p| (p.rule, &p.message)).collect();
        let is_new = |p: &&Problem| old.iter().position(|o| *o == (p.rule, &p.message)).map(|i| old.swap_remove(i)).is_none();
        self.problems.iter().filter(is_new).collect()
    }

    fn push(&mut self, rule: Rule, path: Path, message: impl Into<String>) {
        let severity = match rule {
            Rule::Disabled | Rule::UnknownField | Rule::NegativeControlPoint => Severity::Warning,
            _ => Severity::Error,
        };
        self.problems.push(Problem { severity, rule, path, message: message.into() });
    }
}

/// Checks a file as the engine will read it: an older format is converted first, as on load. `resolve` answers
/// whether a referenced resource exists (by its name as stored); without it references are not checked.
pub fn validate(file: &ParticleFile, resolve: Option<&dyn Fn(&str) -> bool>) -> Report {
    let mut report = Report::default();
    let mut converted;
    let file = if file.format().is_current() {
        file
    } else {
        converted = file.clone();
        match converted.upgrade() {
            Ok(_) => &converted,
            Err(Error::Unconvertible(f)) => {
                let rule = if matches!(f, Format::Unknown(_)) { Rule::UnknownFormat } else { Rule::Unconvertible };
                report.push(rule, Path::root(), crate::error::unconvertible(&f));
                return report;
            }
            Err(e) => {
                report.push(Rule::Conversion, Path::root(), e.to_string());
                return report;
            }
        }
    };
    let sys = file.system();
    if depth(&file.document().root.value) > s2_kv3::MAX_DEPTH {
        report.push(Rule::TooDeep, Path::root(), "nests deeper than 64: the engine refuses the file");
    }
    functions(&sys, &mut report);
    if let Ok(def) = sys.typed() {
        object(def, Path::root(), &mut report);
    }
    if let Some(resolve) = resolve {
        for r in sys.references() {
            if !resolve(r.name) {
                report.push(Rule::Unresolved, r.path, format!("{} does not resolve", r.name));
            }
        }
    }
    report
}

fn depth(v: &Val) -> usize {
    match v {
        Val::Object(m) => 1 + m.iter().map(|(_, n)| depth(&n.value)).max().unwrap_or(0),
        Val::Array(a) => 1 + a.iter().map(|n| depth(&n.value)).max().unwrap_or(0),
        Val::Typed(t) => 1 + t.items.iter().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// The load-time checks of `sub_1800BDC80` and `sub_1800AC230` on each list.
fn functions(sys: &System<'_>, report: &mut Report) {
    let s = schema();
    let behavior = sys.behavior_version();
    let gpu = sys.get("m_bIsGPUParticleSystem").and_then(|n| n.as_bool()).unwrap_or(false);
    for f in sys.all_functions() {
        let path = f.path();
        let class = match s.class(f.class()) {
            Some(c) if c.is_function() => c,
            Some(_) => {
                report.push(Rule::UnknownClass, path, format!("{} is a base class the engine cannot create: it refuses the file", f.class()));
                continue;
            }
            None => {
                report.push(Rule::UnknownClass, path, format!("{} is not a class the engine knows: it refuses the file", f.class()));
                continue;
            }
        };
        if class.list != Some(f.list) {
            let home = class.list.map_or("no list".to_owned(), |l| l.to_string());
            report.push(Rule::WrongList, path.clone(), format!("{} belongs in {home}: in {} the engine does not run it", class.name, f.list));
        }
        let disabled = f.get("m_bDisableOperator").and_then(|n| n.as_bool()).unwrap_or(false);
        if behavior >= 5 && disabled {
            report.push(Rule::Disabled, path, format!("{} is disabled: dropped on load", class.name));
        } else if class.min_version.is_some_and(|m| behavior < i64::from(m)) || class.max_version.is_some_and(|m| behavior > i64::from(m)) {
            let range =
                format!("{}..{}", class.min_version.map_or(String::new(), |v| v.to_string()), class.max_version.map_or(String::new(), |v| v.to_string()));
            report.push(Rule::VersionGate, path, format!("{} runs only in behavior versions {range}; this system is {behavior}: dropped on load", class.name));
        } else if gpu && !matches!(f.list, List::PreEmission | List::Emitters) && !class.gpu {
            report.push(Rule::NotGpu, path, format!("{} has no GPU version: dropped from a GPU system", class.name));
        }
    }
}

/// Integer fields that hold a control point number: named for one, and not a count of them.
fn control_point_field(name: &str) -> bool {
    let Some(n) = name.strip_prefix("m_n") else { return false };
    (n.contains("ControlPoint") || n.contains("CP")) && !n.starts_with("Num")
}

fn check_control_point(path: &Path, field: &str, value: i64, report: &mut Report) {
    if value > 63 {
        report.push(Rule::ControlPoint, path.clone(), format!("{field} is {value}: control points are 0 to 63"));
    } else if value < -1 {
        report.push(Rule::NegativeControlPoint, path.clone(), format!("{field} is {value}: a negative control point means none"));
    }
}

/// Every member of an object the engine finds (a repeated key's first copy), its embedded objects and list items.
fn object(o: ObjectRef<'_>, at: Path, report: &mut Report) {
    let lists = o.class().name == crate::DEFINITION_CLASS;
    for (k, n) in o.found() {
        let path = at.clone().key(k);
        if lists && List::from_key(k).is_some() {
            if let (Some(list), Val::Array(_) | Val::Typed(_)) = (List::from_key(k), n.value) {
                list_functions(o, list, &path, report);
            }
            continue;
        }
        let Ok(f) = o.field(k) else {
            report.push(Rule::UnknownField, path, format!("{} has no field {k}: the engine never reads it", o.class().name));
            continue;
        };
        match f.field.ty {
            Type::Class(_) => match o.object(k) {
                Ok(inner) => object(inner, path, report),
                Err(e) => misread(e, path, report),
            },
            Type::Vec(inner) if matches!(*inner, Type::Class(_) | Type::Pointer(_)) => match o.objects(k) {
                Ok(items) => {
                    // Null pointers are left out of `objects`; keep the stored index.
                    let indices = n.items().enumerate().filter(|(_, i)| !matches!(i.value, Val::None)).map(|(i, _)| i);
                    items.into_iter().zip(indices).for_each(|(item, i)| object(item, path.clone().index(i), report));
                }
                Err(e) => misread(e, path, report),
            },
            Type::Vec(inner) => n.items().enumerate().for_each(|(i, item)| value(*inner, item, path.clone().index(i), f.field.name, report)),
            Type::Pointer(_) | Type::Other(_) => {}
            ty => {
                value(ty, n, path.clone(), f.field.name, report);
                if matches!(n.value, Val::Object(_)) && matches!(ty, Type::FloatInput(_) | Type::VecInput(_) | Type::TransformInput | Type::ModelInput) {
                    if let Ok(inner) = o.object(k) {
                        object(inner, path, report);
                    }
                }
            }
        }
    }
}

/// The first value of an object the engine would refuse or misread.
pub(crate) fn first_error(o: ObjectRef<'_>) -> Option<Problem> {
    let mut report = Report::default();
    object(o, Path::root(), &mut report);
    report.problems.into_iter().find(|p| p.severity == Severity::Error)
}

/// The functions of a list are checked by [`functions`]; here their fields.
fn list_functions(def: ObjectRef<'_>, list: List, path: &Path, report: &mut Report) {
    let Ok(f) = def.field(list.key()) else { return };
    let Some(n) = f.node else { return };
    for (i, item) in n.items().enumerate() {
        let Val::Object(m) = item.value else { continue };
        let name = m.iter().find(|(k, _)| k == "_class").and_then(|(_, c)| match &c.value {
            Val::String(s) => Some(s.as_str()),
            _ => None,
        });
        let Some(class) = name.and_then(|c| schema().class(c)) else { continue };
        if class.is_function() {
            object(ObjectRef::new(class, m), path.clone().index(i), report);
        }
    }
}

fn value(ty: Type, n: NodeRef<'_>, path: Path, field: &str, report: &mut Report) {
    // Inputs keep their control point in a table member, checked when the table is walked; bare ones are clamped.
    match Value::read(ty, n) {
        Ok(Value::Int(v)) if control_point_field(field) => check_control_point(&path, field, v, report),
        Ok(_) => {}
        Err(e) => misread(e, path, report),
    }
}

fn misread(e: ValueError, path: Path, report: &mut Report) {
    match e {
        ValueError::Unflagged(name) => report.push(Rule::Unflagged, path, format!("{name:?} has no resource flag: the engine refuses the file")),
        ValueError::UnknownClass(c) => report.push(Rule::UnknownClass, path, format!("{c} is not a class the engine knows: it refuses the file")),
        ValueError::UnknownEnumName { enum_name, name } => {
            report.push(Rule::Misread, path, format!("{name:?} is neither a name of {enum_name} nor a number: the engine cannot read it"));
        }
        e => report.push(Rule::Misread, path, e.to_string()),
    }
}
