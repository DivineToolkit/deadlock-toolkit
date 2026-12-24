use s2_kv3::WireType;

use crate::schema::Type;
use crate::List;

/// Why a typed read or write was refused. Every write the engine would refuse or misread is one of these.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ValueError {
    #[error("{0} is not a class the engine knows, so the engine would refuse the whole file")]
    UnknownClass(String),
    #[error("{class} is not a {list} class")]
    WrongList { class: String, list: List },
    #[error("a {class} cannot be where a {wanted} belongs")]
    WrongClass { class: &'static str, wanted: &'static str },
    #[error("behavior version {version} drops {class} on load")]
    VersionGate { class: &'static str, version: i64 },
    #[error("{class} means something else in behavior version {to} than in {from}: {reason}")]
    VersionMeaning { class: &'static str, from: i64, to: i64, reason: &'static str },
    #[error("{class} has no field {field}")]
    UnknownField { class: &'static str, field: String },
    #[error("{field} is a {ty:?}, not a {wanted}")]
    WrongType { field: &'static str, ty: Type, wanted: &'static str },
    #[error("{what} is stored as a {found:?}, which the engine does not read as one")]
    Shape { what: &'static str, found: WireType },
    #[error("resource string {0:?} has no resource flag, so the engine refuses the whole file")]
    Unflagged(String),
    #[error("{name:?} is not a value of {enum_name}")]
    UnknownEnumName { enum_name: &'static str, name: String },
    #[error("{value} is not a value of {enum_name}")]
    UnknownEnumValue { enum_name: &'static str, value: i64 },
    #[error("{what} {value} does not fit")]
    OutOfRange { what: &'static str, value: String },
    #[error("{class}.{field} is absent and its default is not known")]
    UnknownDefault { class: &'static str, field: &'static str },
    #[error("the value would nest deeper than 64, so the engine would refuse the whole file")]
    TooDeep,
    #[error("no function at {list}[{index}]")]
    NoFunction { list: List, index: usize },
    #[error("{0} is not an object")]
    NotAnObject(String),
    #[error("the file is in {0}, which the engine converts on load: upgrade it first, or a value written now would be converted again")]
    NotCurrent(crate::Format),
    #[error("{class}.{field} is in the schema: reset it instead")]
    KnownField { class: &'static str, field: String },
    #[error("{field} has no item {index}")]
    NoItem { field: &'static str, index: usize },
    #[error("{0} is changed function by function, not set as a value")]
    FunctionList(List),
    #[error("{0} has no GPU version, so a GPU system drops it on load")]
    NotGpu(&'static str),
    #[error("the part cannot be written: {0}")]
    Unwritable(String),
    #[error("the part cannot be put here: {0}")]
    Refused(Box<crate::validate::Problem>),
    #[error("a control point cannot get the new number in {} place(s), the first {}", .0.len(), .0.first().map(|u| u.path.to_string()).unwrap_or_default())]
    PointsStay(Vec<super::PointUse>),
    #[error("control points {0} and {1} are both in use and would both become {2}")]
    PointsMerge(i64, i64, i64),
    #[error("control point {0} is given two new numbers, {1} and {2}")]
    PointTwice(i64, i64, i64),
}
