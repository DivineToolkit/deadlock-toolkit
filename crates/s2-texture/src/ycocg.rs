use s2_kv3::Value;
use s2_resource::{FourCC, Resource};

const MARK: &str = "YCoCg Conversion";

/// The texture compiler names a YCoCg conversion among the special dependencies of the edit info.
pub(crate) fn detect(r: &Resource<'_>) -> bool {
    for kind in [FourCC::RED2, FourCC::REDI] {
        let Some((_, block)) = r.find(kind) else { continue };
        if let Ok(doc) = s2_kv3::decode(block) {
            if named(&doc.to_value()) {
                return true;
            }
        }
        // Old REDI blocks are not KV3; the name is plain text there.
        if block.windows(MARK.len()).any(|w| w == MARK.as_bytes()) {
            return true;
        }
    }
    false
}

fn named(v: &Value) -> bool {
    let deps = v.get("m_SpecialDependencies").and_then(Value::as_array).unwrap_or_default();
    deps.iter().any(|d| d.get("m_String").and_then(Value::as_str).is_some_and(|s| s.contains(MARK)))
}
