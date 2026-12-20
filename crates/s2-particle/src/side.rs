//! The side blocks the compiler derives from DATA: RERL (the referenced resources) and RED2's particle entries.
//!
//! The game never reads either (`particles.dll` names neither block), but the toolkit's dependency gathering reads
//! RERL, and every game file has them consistent with DATA, so a written file keeps them so.

use s2_kv3::{Document, Flag, Node, Val, Value, WireType};
use s2_resource::rerl::ExtRef;

use crate::convert::{get_bool, get_float, get_int, get_str};
use crate::{Format, Result};

type Members = Vec<(String, Node)>;

/// RERL as the compiler writes it: every flagged, non-empty resource string of DATA, once, sorted by name.
pub(crate) fn rerl(root: &Node) -> Vec<ExtRef> {
    let mut names = Vec::new();
    collect(root.ty, root.flag, &root.value, &mut names);
    let mut refs: Vec<ExtRef> = names.into_iter().map(ExtRef::named).collect();
    refs.sort_by(|a, b| a.name.cmp(&b.name));
    refs.dedup_by(|a, b| a.name == b.name);
    refs
}

fn collect<'a>(ty: WireType, flag: Option<Flag>, v: &'a Val, out: &mut Vec<&'a str>) {
    match v {
        Val::String(s) if ty == WireType::String && flag == Some(Flag::Resource) && !s.is_empty() => out.push(s),
        Val::Object(m) => m.iter().for_each(|(_, n)| collect(n.ty, n.flag, &n.value, out)),
        Val::Array(a) => a.iter().for_each(|n| collect(n.ty, n.flag, &n.value, out)),
        Val::Typed(t) => t.items.iter().for_each(|i| collect(t.elem, t.flag, i, out)),
        _ => {}
    }
}

/// RED2's particle entries, as `CResourceCompilerParticle` (`sub_18011D0F0`, `resourcecompiler.dll`) derives them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParticleData {
    /// `m_SearchableUserData` entries, in the order the compiler first sets them.
    pub user: Vec<(String, Value)>,
    /// `m_SubassetReferences`: kind (`particle_feature`, `particle_operator`) to names with counts, in first-use order.
    pub subassets: Vec<(String, Vec<(String, i64)>)>,
}

impl ParticleData {
    fn set(&mut self, key: &str, v: Value) {
        match self.user.iter_mut().find(|(k, _)| k == key) {
            Some((_, old)) => *old = v,
            None => self.user.push((key.to_owned(), v)),
        }
    }

    fn add(&mut self, kind: &str, name: &str) {
        if !self.subassets.iter().any(|(k, _)| k == kind) {
            self.subassets.push((kind.to_owned(), Vec::new()));
        }
        let Some((_, names)) = self.subassets.iter_mut().find(|(k, _)| k == kind) else { return };
        match names.iter_mut().find(|(n, _)| n == name) {
            Some((_, c)) => *c += 1,
            None => names.push((name.to_owned(), 1)),
        }
    }
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_ascii_lowercase().contains(needle)
}

fn real(v: f32) -> Value {
    Value::Double(f64::from(v))
}

/// The compiler's walk: for every root member that is an array, the definition's entries, then each element from the
/// last, counting every enabled function by class.
pub fn particle_data(root: &Node) -> ParticleData {
    let mut d = ParticleData::default();
    let Val::Object(m) = &root.value else { return d };
    for (_, list) in m.iter().filter(|(_, n)| matches!(n.value, Val::Array(_) | Val::Typed(_))) {
        d.set("particle_groupid", Value::Int(i64::from(get_int(m, "m_nGroupID", 0))));
        d.set("particle_maxcount", Value::Int(i64::from(get_int(m, "m_nMaxParticles", 1000))));
        let aggregate = get_float(m, "m_flAggregateRadius", 0.0);
        if aggregate > 0.0 {
            d.set("particle_aggregation_radius", real(aggregate));
            d.add("particle_feature", "Aggregation");
        }
        let distance = get_float(m, "m_flMaxDrawDistance", -1.0);
        if distance > 0.0 {
            d.set("particle_max_draw_distance", real(distance));
        }
        d.set("particle_time_to_sleep", real(get_float(m, "m_flNoDrawTimeToGoToSleep", 8.0)));
        if get_bool(m, "m_bScreenSpaceEffect", false) {
            d.add("particle_feature", "ScreenSpace");
        }
        let layer = get_str(m, "m_pszTargetLayerID", "");
        if !layer.is_empty() {
            d.set("particle_render_layer", Value::String(layer.to_owned()));
        }
        if !get_str(m, "m_hSnapshot", "").is_empty() {
            d.add("particle_feature", "Snapshot");
        }
        let items: Vec<&Members> = match &list.value {
            Val::Array(a) => a
                .iter()
                .filter_map(|n| match &n.value {
                    Val::Object(m) => Some(m),
                    _ => None,
                })
                .collect(),
            Val::Typed(t) => t
                .items
                .iter()
                .filter_map(|v| match v {
                    Val::Object(m) => Some(m),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        for f in items.into_iter().rev() {
            if get_bool(f, "m_bDisableOperator", false) {
                continue;
            }
            let class = get_str(f, "_class", "");
            if class.is_empty() {
                continue;
            }
            d.add("particle_operator", class);
            if contains_ci(class, "snapshot") {
                d.add("particle_feature", "Snapshot");
            }
            if ["hitbox", "bone", "createonmodel"].iter().any(|n| contains_ci(class, n)) {
                d.add("particle_feature", "Hitbox");
            }
            if contains_ci(class, "render") {
                for (flag, feature) in [
                    ("m_bRefract", "Refraction"),
                    ("m_bOnlyRenderInEffectsBloomPass", "BloomPass"),
                    ("m_bUseMixedResolutionRendering", "MixedResolution"),
                    ("m_bOnlyRenderInEffectsWaterPass", "WaterPass"),
                    ("m_bOnlyRenderInEffecsGameOverlay", "OverlayPass"),
                ] {
                    if get_bool(f, flag, false) {
                        d.add("particle_feature", feature);
                    }
                }
                if !get_str(f, "m_strShaderOverride", "").is_empty() {
                    d.add("particle_feature", "CustomShader");
                }
            }
        }
    }
    d
}

/// The first format whose compiler wrote particle entries into RED2; older files carry none and are left so.
pub const RED2_PARTICLE_DATA_FROM: u8 = 63;

fn value_node(v: &Value, version: s2_kv3::Version) -> Node {
    match v {
        // Floats as the double of the `f32`, -0.0 kept.
        Value::Double(d) if *d != 0.0 && *d != 1.0 => Node::new(WireType::Double, Val::Double(*d)),
        _ => Node::from_value(v, version).unwrap_or_else(|_| Node::new(WireType::Null, Val::None)),
    }
}

/// Sets `want` into an object's members: a changed value replaced in place, a new key appended, and keys with
/// `prefix` that `want` lacks removed. Returns whether anything changed.
fn merge(m: &mut Members, want: &[(String, Value)], prefix: &str, version: s2_kv3::Version) -> bool {
    let mut changed = false;
    let before = m.len();
    m.retain(|(k, _)| !k.starts_with(prefix) || want.iter().any(|(w, _)| w == k));
    changed |= m.len() != before;
    for (k, v) in want {
        match m.iter_mut().find(|(mk, _)| mk == k) {
            Some((_, n)) if n.to_value() == *v => {}
            Some((_, n)) => {
                *n = value_node(v, version);
                changed = true;
            }
            None => {
                m.push((k.clone(), value_node(v, version)));
                changed = true;
            }
        }
    }
    changed
}

/// RED2 with its particle entries set from DATA; `None` when nothing changes (or the format predates them).
pub(crate) fn red2(data: &Document, block: &[u8], format: Format) -> Result<Option<Vec<u8>>> {
    if format.number().is_none_or(|n| n < RED2_PARTICLE_DATA_FROM) {
        return Ok(None);
    }
    // A RED2 that is not KV3 is not the compiler's; it is kept as it is.
    let Ok(mut doc) = s2_kv3::decode(block) else { return Ok(None) };
    let want = particle_data(&data.root);
    let version = doc.header.version;
    let Val::Object(root) = &mut doc.root.value else { return Ok(None) };
    let mut changed = false;
    if let Some((_, Node { value: Val::Object(user), .. })) = root.iter_mut().find(|(k, _)| k == "m_SearchableUserData") {
        changed |= merge(user, &want.user, "particle_", version);
    }
    if let Some((_, refs)) = root.iter_mut().find(|(k, _)| k == "m_SubassetReferences") {
        let kinds: Vec<(String, Value)> =
            want.subassets.iter().map(|(k, names)| (k.clone(), Value::Object(names.iter().map(|(n, c)| (n.clone(), Value::Int(*c))).collect()))).collect();
        if kinds.is_empty() {
            // The compiler leaves the references null when it adds none.
            if let Val::Object(m) = &refs.value {
                if m.iter().all(|(k, _)| k.starts_with("particle_")) {
                    *refs = Node::new(WireType::Null, Val::None);
                    changed = true;
                }
            }
        } else {
            if !matches!(refs.value, Val::Object(_)) {
                *refs = Node::new(WireType::Object, Val::Object(Vec::new()));
                changed = true;
            }
            if let Val::Object(m) = &mut refs.value {
                changed |= merge(m, &kinds, "particle_", version);
            }
        }
    }
    if !changed {
        return Ok(None);
    }
    Ok(Some(doc.encode()?))
}
