//! Functions the engine reads otherwise in systems of another behavior version.

use s2_kv3::{Node, NodeRef, Val};

use super::kv::{self, node_ref};
use super::{ObjectRef, Value, ValueError};

/// Refuses an object that would do something else in a system of version `to` than it did in one of `from`. The engine has
/// no conversion between behavior versions.
pub(super) fn same_meaning(o: ObjectRef<'_>, from: i64, to: i64) -> Result<(), ValueError> {
    if from == to {
        return Ok(());
    }
    match reason(o, from, to) {
        Some(reason) => Err(ValueError::VersionMeaning { class: o.class().name, from, to, reason }),
        None => Ok(()),
    }
}

fn reason(o: ObjectRef<'_>, from: i64, to: i64) -> Option<&'static str> {
    // Whether one of the two is below the version and the other is not.
    let parts = |version: i64| (from < version) != (to < version);
    let value = |f: &str| o.effective(f).ok().and_then(|e| e.value().cloned());
    let is = |f: &str| value(f) == Some(Value::Bool(true));
    let own = match o.class().name {
        "C_OP_TwistAroundAxis" => {
            let elsewhere = matches!(value("m_nControlPointNumber"), Some(Value::Int(p)) if p > 0);
            (parts(3) && is("m_bLocalSpace") && elsewhere).then_some("below 3 a local axis is turned by control point 0, not by the function's own")
        }
        "C_INIT_RemapInitialTransformDirectionToRotation" => (parts(4) || parts(7)).then_some("the angle is worked out in another way below 4 and below 7"),
        "C_INIT_CreateFromParentParticles" | "C_INIT_InheritFromParentParticles" => {
            parts(9).then_some("only from 9 on each particle remembers which parent particle it came from")
        }
        "C_OP_RenderSprites" => {
            let other = matches!(value("m_nAnimationType"), Some(Value::Enum(e)) if e.value != 0);
            (parts(10) && other).then_some("below 10 the animation type is not read")
        }
        _ => None,
    };
    own.or_else(|| (parts(5) && is("m_bDisableOperator")).then_some("below 5 a disabled function still runs"))
        .or_else(|| {
            let gated = o.stored().any(|(k, n)| {
                let Ok(f) = o.field(k) else { return false };
                let read = |v: i64| f.field.min_version.is_none_or(|m| v >= m.into()) && f.field.max_version.is_none_or(|m| v <= m.into());
                read(from) != read(to) && kv::number(n) != Some(0.0)
            });
            gated.then_some("one of its fields is read by only one of the two")
        })
        .or_else(|| {
            let counted = parts(12) && o.stored().any(|(_, n)| counts_particles(n));
            counted.then_some("below 12 a normalized particle number never reaches 1")
        })
}

/// Whether an input takes its value from the normalized particle number.
fn counts_particles(n: NodeRef<'_>) -> bool {
    const NAME: &str = "PF_TYPE_PARTICLE_NUMBER_NORMALIZED";
    let deeper = |n: &Node| counts_particles(node_ref(n));
    match n.value {
        Val::Object(m) => m.iter().any(|(k, n)| (k == "m_nType" && kv::text(node_ref(n)) == Some(NAME)) || deeper(n)),
        Val::Array(a) => a.iter().any(deeper),
        Val::Typed(t) => t.items.iter().any(|v| counts_particles(NodeRef { ty: t.elem, flag: t.flag, value: v })),
        _ => false,
    }
}
