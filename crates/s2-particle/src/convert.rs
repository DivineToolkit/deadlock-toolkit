//! The engine's format converters `vpcf61` → `vpcf67` (`tier0.dll`), run on the KV3 tree as `LoadKV3` runs them.
//!
//! Each step walks every node (`sub_180214C70`) and acts on objects whose `_class` equals one name (case-sensitive
//! `strcmp`). The member helpers follow `tier0`'s KV3 accessors: an absent or wrongly typed member reads as the given
//! default, floats pass through `f32`, a setter turns a non-table into an empty table first, and a new member is
//! appended at the end.

use s2_kv3::{Node, Path, Seg, Val, Value, Version, WireType};

use crate::{Error, Format, Result};

type Members = Vec<(String, Node)>;
type Step = fn(&mut Members, Version) -> std::result::Result<bool, &'static str>;

/// The oldest format the crate converts from: the oldest in the game.
pub const OLDEST: u8 = 61;

/// What [`crate::ParticleFile::upgrade`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Upgraded {
    pub from: Format,
    /// Objects the steps acted on (their class matched), over all steps.
    pub objects: usize,
}

/// Runs one step, `from` to `from + 1` (61 to 66), over the whole tree; returns how many objects it acted on.
pub fn step(from: u8, root: &mut Node, version: Version) -> Result<usize> {
    let f: Step = match from {
        61 => step61,
        62 => step62,
        63 => step63,
        64 => step64,
        65 => step65,
        66 => step66,
        _ => return Err(Error::Unconvertible(Format::Vpcf(from))),
    };
    let mut count = 0usize;
    let mut visit = |m: &mut Members| {
        count += usize::from(f(m, version)?);
        Ok(())
    };
    walk(&mut root.value, &mut Vec::new(), &mut visit).map_err(|(path, reason)| Error::Conversion { from, path, reason })?;
    Ok(count)
}

/// Runs every step from `from` to the current format; returns how many objects they acted on.
pub(crate) fn upgrade(root: &mut Node, from: Format, version: Version) -> Result<usize> {
    let n = match from {
        Format::Vpcf(n) if (OLDEST..=crate::LATEST).contains(&n) => n,
        other => return Err(Error::Unconvertible(other)),
    };
    (n..crate::LATEST).try_fold(0, |acc, s| Ok(acc + step(s, root, version)?))
}

type Visit<'f> = dyn FnMut(&mut Members) -> std::result::Result<(), &'static str> + 'f;

/// Pre-order over every object: the object first, then its members as they are after the visit.
fn walk(v: &mut Val, path: &mut Vec<Seg>, f: &mut Visit<'_>) -> std::result::Result<(), (Path, &'static str)> {
    match v {
        Val::Object(m) => {
            f(m).map_err(|r| (Path(path.clone()), r))?;
            for (k, n) in m.iter_mut() {
                path.push(Seg::Key(k.clone()));
                walk(&mut n.value, path, f)?;
                path.pop();
            }
        }
        Val::Array(items) => {
            for (i, n) in items.iter_mut().enumerate() {
                path.push(Seg::Index(i));
                walk(&mut n.value, path, f)?;
                path.pop();
            }
        }
        Val::Typed(t) => {
            for (i, item) in t.items.iter_mut().enumerate() {
                path.push(Seg::Index(i));
                walk(item, path, f)?;
                path.pop();
            }
        }
        _ => {}
    }
    Ok(())
}

// ---- tier0's KV3 accessors ----

pub(crate) fn find<'a>(m: &'a Members, key: &str) -> Option<&'a Node> {
    m.iter().find(|(k, _)| k == key).map(|(_, n)| n)
}

fn members(n: &Node) -> Option<&Members> {
    match &n.value {
        Val::Object(m) => Some(m),
        _ => None,
    }
}

/// A scalar node as `tier0` sees it; containers read as null.
fn scalar(n: &Node) -> Value {
    match &n.value {
        Val::Array(_) | Val::Typed(_) | Val::Object(_) => Value::Null,
        _ => n.to_value(),
    }
}

/// `sub_180219800`: a string member, else the default.
pub(crate) fn get_str<'a>(m: &'a Members, key: &str, default: &'a str) -> &'a str {
    match find(m, key).map(|n| &n.value) {
        Some(Val::String(s)) => s,
        _ => default,
    }
}

const SPACE: [char; 6] = [' ', '\t', '\n', '\x0b', '\x0c', '\r'];

/// `V_strtoi64` in base 10: spaces, a sign, digits, saturating; the value and whether the whole string was read.
fn strtoi64(s: &str) -> Option<(i64, bool)> {
    let t = s.trim_start_matches(SPACE);
    let (neg, rest) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let v = rest.bytes().take(digits).fold(0i64, |v, b| {
        let d = i64::from(b - b'0');
        if neg {
            v.saturating_mul(10).saturating_sub(d)
        } else {
            v.saturating_mul(10).saturating_add(d)
        }
    });
    Some((v, digits == rest.len()))
}

/// `sub_1800E4CF0`: a node as an `int`.
fn to_int(n: &Node) -> i32 {
    match scalar(n) {
        Value::Bool(b) => i32::from(b),
        Value::Int(i) => i as i32,
        Value::UInt(u) => u as i32,
        Value::Double(d) => cvttsd2si(d),
        Value::String(s) => match strtoi64(&s) {
            Some((v, true)) => i32::try_from(v).unwrap_or(0),
            Some((v, false)) => v as i32,
            None => 0,
        },
        _ => 0,
    }
}

/// `(int)d` on x64: NaN and values out of range give `INT_MIN`.
pub(crate) fn cvttsd2si(d: f64) -> i32 {
    if d.is_nan() || d >= 2_147_483_648.0 || d <= -2_147_483_649.0 {
        i32::MIN
    } else {
        d as i32
    }
}

pub(crate) fn get_int(m: &Members, key: &str, default: i32) -> i32 {
    find(m, key).map_or(default, to_int)
}

/// `sub_1801233B0`: a node as a `float`.
fn to_float(n: &Node) -> f32 {
    match scalar(n) {
        Value::Bool(b) => f32::from(u8::from(b)),
        Value::Int(i) => i as f32,
        Value::UInt(u) => u as f32,
        Value::Double(d) => d as f32,
        Value::String(s) => {
            let t = s.trim_start_matches(SPACE);
            let rest = t.strip_prefix('+').unwrap_or(t);
            // Rust accepts a second `+`; the engine's parse of the rest does not.
            if rest.starts_with('+') {
                return 0.0;
            }
            rest.parse::<f64>().map_or(0.0, |d| d as f32)
        }
        _ => 0.0,
    }
}

pub(crate) fn get_float(m: &Members, key: &str, default: f32) -> f32 {
    find(m, key).map_or(default, to_float)
}

/// `sub_180219280`: strings by `V_StringToBool`, bools as stored, anything else as a non-zero integer.
pub(crate) fn get_bool(m: &Members, key: &str, default: bool) -> bool {
    let Some(n) = find(m, key) else { return default };
    match scalar(n) {
        Value::String(s) => ["true", "1", "yes"].iter().any(|t| s.eq_ignore_ascii_case(t)),
        Value::Bool(b) => b,
        Value::Int(i) => i != 0,
        Value::UInt(u) => u != 0,
        Value::Double(d) => cvttsd2si(d) != 0,
        _ => false,
    }
}

/// `sub_1802257C0`, `sub_180225850`: exactly `N` numbers (an array, or a string split at spaces), else zeros.
fn get_floats<const N: usize>(m: &Members, key: &str) -> [f32; N] {
    let mut out = [0.0f32; N];
    let Some(n) = find(m, key) else { return out };
    let items: Vec<f32> = match &n.value {
        Val::Array(a) => a.iter().map(to_float).collect(),
        Val::Typed(t) => t.items.iter().map(|v| to_float(&Node::new(t.elem, v.clone()))).collect(),
        Val::String(s) => s.split(' ').filter(|p| !p.is_empty()).map(|p| p.parse::<f64>().map_or(0.0, |d| d as f32)).collect(),
        _ => return out,
    };
    if items.len() == N {
        out.copy_from_slice(&items);
    }
    out
}

fn remove(m: &mut Members, key: &str) {
    if let Some(i) = m.iter().position(|(k, _)| k == key) {
        m.remove(i);
    }
}

/// `sub_180217FD0`: runs `f` on the member, appended as a null when absent.
fn with_slot(m: &mut Members, key: &str, f: impl FnOnce(&mut Node)) {
    if let Some((_, n)) = m.iter_mut().find(|(k, _)| k == key) {
        f(n);
        return;
    }
    m.push((key.to_owned(), Node::new(WireType::Null, Val::None)));
    if let Some((_, n)) = m.last_mut() {
        f(n);
    }
}

/// An object to set members on: the members themselves, or a node that becomes a table first.
trait Table {
    fn put(&mut self, key: &str, node: Node);
}

impl Table for Members {
    fn put(&mut self, key: &str, node: Node) {
        with_slot(self, key, |n| *n = node);
    }
}

impl Table for Node {
    fn put(&mut self, key: &str, node: Node) {
        if !matches!(self.value, Val::Object(_)) {
            *self = empty();
        }
        if let Val::Object(m) = &mut self.value {
            m.put(key, node);
        }
    }
}

fn empty() -> Node {
    Node::new(WireType::Object, Val::Object(Vec::new()))
}

fn set_str(t: &mut impl Table, key: &str, s: &str) {
    t.put(key, Node::new(WireType::String, Val::String(s.to_owned())));
}

fn set_int(t: &mut impl Table, key: &str, v: i32, version: Version) {
    let value = Value::Int(i64::from(v));
    t.put(key, Node::from_value(&value, version).unwrap_or_else(|_| Node::new(WireType::Int32, Val::Int(i64::from(v)))));
}

/// A float stored as the double of the `f32`; -0.0 keeps its sign.
fn double(v: f32) -> Node {
    let d = f64::from(v);
    if d.to_bits() == 0 {
        Node::new(WireType::DoubleZero, Val::None)
    } else if d == 1.0 {
        Node::new(WireType::DoubleOne, Val::None)
    } else {
        Node::new(WireType::Double, Val::Double(d))
    }
}

fn set_float(t: &mut impl Table, key: &str, v: f32) {
    t.put(key, double(v));
}

fn set_floats(t: &mut impl Table, key: &str, v: &[f32], version: Version) {
    let items = Value::Array(v.iter().map(|x| Value::Double(f64::from(*x))).collect());
    let fallback = || Node::new(WireType::Array, Val::Array(v.iter().map(|x| double(*x)).collect()));
    t.put(key, Node::from_value(&items, version).unwrap_or_else(|_| fallback()));
}

fn class_is(m: &Members, name: &str) -> bool {
    get_str(m, "_class", "") == name
}

fn neg_y<const N: usize>(mut v: [f32; N]) -> [f32; N] {
    if let Some(y) = v.get_mut(1) {
        *y *= -1.0;
    }
    v
}

// ---- the steps ----

/// 61 → 62 (`0x180117600`): the Y of `C_INIT_CreateWithinSphereTransform`'s local speeds, when stored as a table.
fn step61(m: &mut Members, version: Version) -> std::result::Result<bool, &'static str> {
    if !class_is(m, "C_INIT_CreateWithinSphereTransform") {
        return Ok(false);
    }
    for key in ["m_LocalCoordinateSystemSpeedMin", "m_LocalCoordinateSystemSpeedMax"] {
        let Some(t) = find(m, key).and_then(members) else { continue };
        let ty = get_str(t, "m_nType", "PVEC_TYPE_LITERAL").to_owned();
        match ty.as_str() {
            "PVEC_TYPE_LITERAL" => {
                // Rebuilt from scratch and moved to the end.
                let v = neg_y(get_floats::<3>(t, "m_vLiteralValue"));
                remove(m, key);
                with_slot(m, key, |n| {
                    *n = empty();
                    set_str(n, "m_nType", "PVEC_TYPE_LITERAL");
                    set_floats(n, "m_vLiteralValue", &v, version);
                });
            }
            "PVEC_TYPE_PARTICLE_VECTOR" | "PVEC_TYPE_CP_VALUE" => {
                let member = if ty == "PVEC_TYPE_CP_VALUE" { "m_vCPValueScale" } else { "m_vVectorAttributeScale" };
                let v = neg_y(get_floats::<3>(t, member));
                with_slot(m, key, |n| set_floats(n, member, &v, version));
            }
            "PVEC_TYPE_RANDOM_UNIFORM" | "PVEC_TYPE_FLOAT_INTERP" | "PVEC_TYPE_FLOAT_INTERP_CLAMPED" => {
                let (a, b) = if ty == "PVEC_TYPE_RANDOM_UNIFORM" { ("m_vRandomMin", "m_vRandomMax") } else { ("m_vInterpOutput0", "m_vInterpOutput1") };
                let (va, vb) = (neg_y(get_floats::<3>(t, a)), neg_y(get_floats::<3>(t, b)));
                with_slot(m, key, |n| {
                    set_floats(n, a, &va, version);
                    set_floats(n, b, &vb, version);
                });
            }
            "PVEC_TYPE_FLOAT_COMPONENTS" => {
                let mut result = Ok(());
                with_slot(m, key, |n| {
                    if let Val::Object(t) = &mut n.value {
                        if let Some((_, Node { value: Val::Object(y), .. })) = t.iter_mut().find(|(k, _)| k == "m_FloatComponentY") {
                            result = negate_float_input(y, version);
                        }
                    }
                });
                result?;
            }
            _ => {}
        }
    }
    Ok(true)
}

/// The float input part of 61 → 62: the outputs of a table float input, negated.
fn negate_float_input(y: &mut Members, version: Version) -> std::result::Result<(), &'static str> {
    match get_str(y, "m_nType", "PF_TYPE_LITERAL") {
        "PF_TYPE_LITERAL" => negate(y, &["m_flLiteralValue"]),
        "PF_TYPE_RANDOM_UNIFORM" | "PF_TYPE_RANDOM_BIASED" => negate(y, &["m_flRandomMin", "m_flRandomMax"]),
        "PF_TYPE_CONTROL_POINT_COMPONENT" => {
            if get_str(y, "m_nMapType", "PF_MAP_TYPE_INVALID") == "PF_MAP_TYPE_DIRECT" {
                set_str(y, "m_nMapType", "PF_MAP_TYPE_MULT");
            }
        }
        "PF_TYPE_PARTICLE_DETAIL_LEVEL" => negate(y, &["m_flLOD0", "m_flLOD1", "m_flLOD2", "m_flLOD3"]),
        "PF_TYPE_NOISE" => negate(y, &["m_flNoiseOutputMin", "m_flNoiseOutputMax"]),
        _ => {}
    }
    match get_str(y, "m_nMapType", "PF_MAP_TYPE_INVALID") {
        "PF_MAP_TYPE_MULT" => negate(y, &["m_flMultFactor"]),
        "PF_MAP_TYPE_REMAP" | "PF_MAP_TYPE_REMAP_BIASED" => negate(y, &["m_flOutput0", "m_flOutput1"]),
        "PF_MAP_TYPE_NOTCHED" => negate(y, &["m_flNotchedOutputOutside", "m_flNotchedOutputInside"]),
        "PF_MAP_TYPE_CURVE" => {
            // The engine reads through the curve node without a null check.
            let (_, c) = y.iter_mut().find(|(k, _)| k == "m_Curve").ok_or("a curve map without m_Curve crashes the engine's converter")?;
            let read = |k: &str| members(c).map_or([0.0; 2], |m| get_floats::<2>(m, k));
            let (lo, hi) = (neg_y(read("m_vDomainMins")), neg_y(read("m_vDomainMaxs")));
            set_floats(c, "m_vDomainMins", &lo, version);
            set_floats(c, "m_vDomainMaxs", &hi, version);
        }
        _ => {}
    }
    Ok(())
}

/// Reads every member first, then writes each negated, in order.
fn negate(m: &mut Members, keys: &[&str]) {
    let values: Vec<f32> = keys.iter().map(|k| -get_float(m, k, 0.0)).collect();
    for (k, v) in keys.iter().zip(values) {
        set_float(m, k, v);
    }
}

/// 62 → 63 (`0x1801195C0`): `C_OP_RemapAverageScalarValuetoCP`'s ranges become a remap float input.
fn step62(m: &mut Members, _: Version) -> std::result::Result<bool, &'static str> {
    if !class_is(m, "C_OP_RemapAverageScalarValuetoCP") {
        return Ok(false);
    }
    let keys = ["m_flInputMin", "m_flInputMax", "m_flOutputMin", "m_flOutputMax"];
    let v: Vec<f32> = keys.iter().zip([0.0, 1.0, 0.0, 1.0]).map(|(k, d)| get_float(m, k, d)).collect();
    keys.iter().for_each(|k| remove(m, k));
    with_slot(m, "m_flOutputRemap", |t| {
        *t = empty();
        set_str(t, "m_nType", "PF_TYPE_INVALID");
        set_str(t, "m_nMapType", "PF_MAP_TYPE_REMAP");
        for (k, x) in ["m_flInput0", "m_flInput1", "m_flOutput0", "m_flOutput1"].into_iter().zip(v) {
            set_float(t, k, x);
        }
    });
    Ok(true)
}

/// 63 → 64 (`0x180119A30`): `C_INIT_PositionPlaceOnGround` tracing along a normal attribute.
fn step63(m: &mut Members, version: Version) -> std::result::Result<bool, &'static str> {
    if !class_is(m, "C_INIT_PositionPlaceOnGround") {
        return Ok(false);
    }
    if get_bool(m, "m_bTraceAlongNormal", false) {
        let attr = get_int(m, "m_nTraceDirectionAttribute", 21);
        let set_normal = get_bool(m, "m_bSetNormal", false);
        remove(m, "m_bTraceAlongNormal");
        remove(m, "m_nTraceDirectionAttribute");
        if set_normal {
            set_int(m, "m_nGroundNormalAttribute", attr, version);
        }
        with_slot(m, "m_vecTraceDir", |t| {
            set_str(t, "m_nType", "PVEC_TYPE_PARTICLE_VECTOR");
            set_int(t, "m_nVectorAttribute", attr, version);
        });
    }
    Ok(true)
}

/// 64 → 65 (`0x180119D40`): `C_INIT_CreateSpiralSphere`'s control point, density and override become inputs.
fn step64(m: &mut Members, version: Version) -> std::result::Result<bool, &'static str> {
    if !class_is(m, "C_INIT_CreateSpiralSphere") {
        return Ok(false);
    }
    let mut cp = 0i32;
    if let Some(n) = find(m, "m_nControlPointNumber") {
        cp = to_int(n);
        remove(m, "m_nControlPointNumber");
    }
    with_slot(m, "m_TransformInput", |t| {
        if cp as u32 > 63 {
            set_str(t, "m_nType", "PT_TYPE_INVALID");
        } else {
            set_str(t, "m_nType", "PT_TYPE_CONTROL_POINT");
            set_int(t, "m_nControlPoint", cp, version);
        }
    });
    let density = get_int(m, "m_nDensity", 0);
    remove(m, "m_nDensity");
    let density_f = if density != 0 { density as f32 } else { 0.0 };
    if density != 0 {
        with_slot(m, "m_flDensity", |t| {
            *t = empty();
            set_str(t, "m_nType", "PF_TYPE_LITERAL");
            set_float(t, "m_flLiteralValue", density_f);
        });
    }
    if let Some(n) = find(m, "m_nOverrideCP") {
        let over = to_int(n);
        remove(m, "m_nOverrideCP");
        if over != -1 {
            let radius = get_float(m, "m_flInitialRadius", 0.0);
            let (lo, hi) = (get_float(m, "m_flInitialSpeedMin", 0.0), get_float(m, "m_flInitialSpeedMax", 0.0));
            for k in ["m_flInitialRadius", "m_flInitialSpeedMin", "m_flInitialSpeedMax"] {
                remove(m, k);
            }
            for (k, component, mult) in
                [("m_flInitialRadius", 0, radius), ("m_flDensity", 1, density_f), ("m_flInitialSpeedMin", 2, lo), ("m_flInitialSpeedMax", 2, hi)]
            {
                with_slot(m, k, |t| {
                    *t = empty();
                    set_str(t, "m_nType", "PF_TYPE_CONTROL_POINT_COMPONENT");
                    set_int(t, "m_nControlPoint", over, version);
                    set_int(t, "m_nVectorComponent", component, version);
                    set_str(t, "m_nMapType", "PF_MAP_TYPE_MULT");
                    set_float(t, "m_flMultFactor", mult);
                });
            }
        }
    }
    Ok(true)
}

/// 65 → 66 (`0x18011A820`): `C_OP_MaxVelocity`'s override control point becomes a control point input.
fn step65(m: &mut Members, version: Version) -> std::result::Result<bool, &'static str> {
    if !class_is(m, "C_OP_MaxVelocity") {
        return Ok(false);
    }
    if let Some(n) = find(m, "m_nOverrideCP") {
        let cp = to_int(n);
        remove(m, "m_nOverrideCP");
        if cp != -1 {
            let field = get_int(m, "m_nOverrideCPField", 0);
            with_slot(m, "m_flMaxVelocity", |t| {
                *t = empty();
                set_str(t, "m_nType", "PF_TYPE_CONTROL_POINT_COMPONENT");
                set_int(t, "m_nControlPoint", cp, version);
                set_int(t, "m_nVectorComponent", field, version);
            });
        }
    }
    // The engine removes a misspelt key, so `m_nOverrideCPField` stays.
    remove(m, "nOverrideCPField");
    Ok(true)
}

/// 66 → 67 (`0x18011AB70`): `C_OP_LightningSnapshotGenerator`'s two control points move into path parameters.
fn step66(m: &mut Members, version: Version) -> std::result::Result<bool, &'static str> {
    if !class_is(m, "C_OP_LightningSnapshotGenerator") {
        return Ok(false);
    }
    let (start, end) = (get_int(m, "m_nCPStartPnt", 0), get_int(m, "m_nCPEndPnt", 1));
    remove(m, "m_nCPStartPnt");
    remove(m, "m_nCPEndPnt");
    with_slot(m, "m_PathParams", |t| {
        set_int(t, "m_nStartControlPointNumber", start, version);
        set_int(t, "m_nEndControlPointNumber", end, version);
    });
    Ok(true)
}

#[cfg(test)]
mod tests;
