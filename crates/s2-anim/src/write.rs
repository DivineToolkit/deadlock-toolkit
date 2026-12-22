//! `DATA` documents rebuilt from the typed values, in the key order and wire shape of the game's saver.

use s2_kv3::{Document, Flag, Node, Val, Value};

use crate::clip::{Clip, Event, EventKind, Range, Track, UNREAD};
use crate::skeleton::{Skeleton, WeightList};
use crate::transform::Transform;
use crate::Result;

fn obj(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn s(v: &str) -> Value {
    Value::String(v.to_owned())
}

fn f(v: f32) -> Value {
    Value::Double(f64::from(v))
}

fn floats(v: &[f32]) -> Value {
    Value::Array(v.iter().map(|&x| f(x)).collect())
}

fn transform(t: &Transform) -> Value {
    floats(&t.to_floats())
}

fn pct(v: f32) -> Value {
    obj(vec![("m_flValue", f(v))])
}

fn range(r: Range) -> Value {
    obj(vec![("m_flRangeStart", f(r.start)), ("m_flRangeLength", f(r.length))])
}

fn track(t: &Track) -> Value {
    obj(vec![
        ("m_translationRangeX", range(t.translation[0])),
        ("m_translationRangeY", range(t.translation[1])),
        ("m_translationRangeZ", range(t.translation[2])),
        ("m_scaleRange", range(t.scale)),
        ("m_nTrackReadOffset", Value::Int(i64::from(t.read_offset))),
        ("m_constantRotation", floats(&t.constant_rotation)),
        ("m_bIsRotationStatic", Value::Bool(t.rotation_static)),
        ("m_bIsTranslationStatic", Value::Bool(t.translation_static)),
        ("m_bIsScaleStatic", Value::Bool(t.scale_static)),
    ])
}

// An event; members stored as nodes are null here and put in by `patch_event`.
fn event(e: &Event) -> Value {
    let mut m = vec![("_class", s(&e.class)), ("m_flStartTime", pct(e.start)), ("m_flDuration", pct(e.duration)), ("m_syncID", s(&e.sync_id))];
    match &e.kind {
        EventKind::Sound { name, relevance, position, attachment, continue_at_end, interruption_threshold } => m.extend([
            ("m_relevance", s(relevance)),
            ("m_bContinuePlayingSoundAtDurationEnd", Value::Bool(*continue_at_end)),
            ("m_flDurationInterruptionThreshold", f(*interruption_threshold)),
            ("m_position", s(position)),
            ("m_attachmentName", s(attachment)),
            ("m_name", s(name)),
        ]),
        EventKind::Foot { phase } => m.push(("m_phase", s(phase))),
        EventKind::Id { id, secondary_id } => m.extend([("m_ID", s(id)), ("m_secondaryID", s(secondary_id))]),
        EventKind::Legacy { class_name, .. } => m.extend([("m_animEventClassName", s(class_name)), ("m_KV", Value::Null)]),
        EventKind::Transition { rule, id } => m.extend([("m_rule", s(rule)), ("m_ID", s(id))]),
        EventKind::Particle(p) => m.extend([
            ("m_relevance", s(&p.relevance)),
            ("m_type", s(&p.kind)),
            ("m_target", s(&p.target)),
            ("m_hParticleSystem", s(&p.system)),
            ("m_tags", s(&p.tags)),
            ("m_bStopImmediately", Value::Bool(p.stop_immediately)),
            ("m_bDetachFromOwner", Value::Bool(p.detach_from_owner)),
            ("m_bPlayEndCap", Value::Bool(p.play_end_cap)),
            ("m_attachmentPoint0", s(&p.attachments[0].0)),
            ("m_attachmentType0", s(&p.attachments[0].1)),
            ("m_attachmentPoint1", s(&p.attachments[1].0)),
            ("m_attachmentType1", s(&p.attachments[1].1)),
            ("m_config", s(&p.config)),
            ("m_effectForConfig", s(&p.effect_for_config)),
        ]),
        EventKind::BodyGroup { target, group, choice } => m.extend([("m_target", s(target)), ("m_groupName", s(group)), ("m_choiceName", s(choice))]),
        EventKind::OrientationWarp => {}
        EventKind::Other(members) => {
            let mut v = match obj(m) {
                Value::Object(v) => v,
                _ => Vec::new(),
            };
            v.extend(members.iter().map(|(k, _)| (k.clone(), Value::Null)));
            return Value::Object(v);
        }
    }
    obj(m)
}

// The members of an object node, wherever it sits.
fn members_mut(v: &mut Val) -> Option<&mut Vec<(String, Node)>> {
    match v {
        Val::Object(m) => Some(m),
        _ => None,
    }
}

fn member_mut<'a>(v: &'a mut Val, key: &str) -> Option<&'a mut Node> {
    members_mut(v)?.iter_mut().find(|(k, _)| k == key).map(|(_, n)| n)
}

// The item payloads of an array node, typed or not.
fn items_mut(n: &mut Node) -> Vec<&mut Val> {
    match &mut n.value {
        Val::Typed(t) => t.items.iter_mut().collect(),
        Val::Array(a) => a.iter_mut().map(|n| &mut n.value).collect(),
        _ => Vec::new(),
    }
}

fn flag(v: &mut Val, key: &str, flag: Flag) {
    if let Some(n) = member_mut(v, key) {
        n.flag = Some(flag);
    }
}

fn patch_event(v: &mut Val, e: &Event) {
    match &e.kind {
        EventKind::Legacy { kv, .. } => {
            if let Some(n) = member_mut(v, "m_KV") {
                *n = kv.clone();
            }
        }
        EventKind::Particle(_) => flag(v, "m_hParticleSystem", Flag::Resource),
        EventKind::Other(members) => {
            for (k, node) in members {
                if let Some(n) = member_mut(v, k) {
                    *n = node.clone();
                }
            }
        }
        _ => {}
    }
}

/// The clip's `DATA` document.
pub(crate) fn clip_document(c: &Clip) -> Result<Document> {
    // The older saver wrote unsigned 0 and 1 as signed constants.
    let frames = if c.data.old_saver && c.frame_count <= 1 { Value::Int(i64::from(c.frame_count)) } else { Value::UInt(u64::from(c.frame_count)) };
    let rm = &c.root_motion;
    let v = obj(vec![
        ("m_skeleton", s(&c.skeleton)),
        ("m_nNumFrames", frames),
        ("m_flDuration", f(c.duration)),
        ("m_compressedPoseData", Value::Blob(c.pose_data.clone())),
        ("m_trackCompressionSettings", Value::Array(c.tracks.iter().map(track).collect())),
        ("m_compressedPoseOffsets", Value::Array(c.offsets.iter().map(|&o| Value::UInt(u64::from(o))).collect())),
        (UNREAD[0], Value::Null),
        (UNREAD[1], Value::Null),
        (
            "m_syncTrack",
            obj(vec![
                (
                    "m_syncEvents",
                    Value::Array(
                        c.sync.events.iter().map(|e| obj(vec![("m_ID", s(&e.id)), ("m_startTime", pct(e.start)), ("m_duration", pct(e.duration))])).collect(),
                    ),
                ),
                ("m_nStartEventOffset", Value::Int(c.sync.start_event_offset)),
            ]),
        ),
        (
            "m_rootMotion",
            obj(vec![
                ("m_transforms", Value::Array(rm.transforms.iter().map(transform).collect())),
                ("m_nNumFrames", Value::Int(rm.frame_count)),
                ("m_flAverageLinearVelocity", f(rm.average_linear_velocity)),
                ("m_flAverageAngularVelocityRadians", f(rm.average_angular_velocity)),
                ("m_totalDelta", transform(&rm.total_delta)),
            ]),
        ),
        ("m_bIsAdditive", Value::Bool(c.additive)),
        (UNREAD[2], Value::Null),
        (UNREAD[3], Value::Null),
        ("m_events", Value::Array(c.events.iter().map(event).collect())),
    ]);
    let mut root = Node::from_value(&v, c.data.header.version)?;
    flag(&mut root.value, "m_skeleton", Flag::Resource);
    for (key, node) in UNREAD.iter().zip(&c.unread) {
        if let Some(n) = member_mut(&mut root.value, key) {
            *n = node.clone();
        }
    }
    if let Some(n) = member_mut(&mut root.value, "m_events") {
        for (item, e) in items_mut(n).into_iter().zip(&c.events) {
            patch_event(item, e);
        }
    }
    Ok(Document::new(c.data.header, root))
}

fn weight_list(w: &WeightList) -> Value {
    obj(vec![
        ("m_skeletonName", s(&w.skeleton)),
        ("m_boneIDs", Value::Array(w.bones.iter().map(|(b, _)| s(b)).collect())),
        ("m_weights", Value::Array(w.bones.iter().map(|(_, x)| f(*x)).collect())),
    ])
}

/// The skeleton's `DATA` document.
pub(crate) fn skeleton_document(k: &Skeleton) -> Result<Document> {
    let bones = k.bones();
    let v = obj(vec![
        ("m_ID", s(k.id())),
        ("m_boneIDs", Value::Array(bones.iter().map(|b| s(&b.name)).collect())),
        ("m_parentIndices", Value::Array(bones.iter().map(|b| Value::Int(b.parent.map_or(-1, |p| p as i64))).collect())),
        ("m_parentSpaceReferencePose", Value::Array(bones.iter().map(|b| transform(&b.parent_space)).collect())),
        ("m_modelSpaceReferencePose", Value::Array(bones.iter().map(|b| transform(&b.model_space)).collect())),
        ("m_numBonesToSampleAtLowLOD", Value::Int(k.low_lod_bones())),
        ("m_bIsPropSkeleton", Value::Bool(k.is_prop())),
        (
            "m_maskDefinitions",
            Value::Array(
                k.masks()
                    .iter()
                    .map(|m| {
                        obj(vec![
                            ("m_ID", s(&m.id)),
                            ("m_primaryWeightList", weight_list(&m.primary)),
                            ("m_secondaryWeightLists", Value::Array(m.secondary.iter().map(weight_list).collect())),
                        ])
                    })
                    .collect(),
            ),
        ),
        (crate::skeleton::UNREAD[0], Value::Null),
        (crate::skeleton::UNREAD[1], Value::Null),
        ("m_gameplayRelevantBoneIndices", Value::Array(k.gameplay_bones().iter().map(|&b| Value::Int(b)).collect())),
        ("m_nSpecialDependencyHash", Value::Int(k.dependency_hash())),
    ]);
    let mut root = Node::from_value(&v, k.data.header.version)?;
    for (key, node) in crate::skeleton::UNREAD.iter().zip(&k.unread) {
        if let Some(n) = member_mut(&mut root.value, key) {
            *n = node.clone();
        }
    }
    if let Some(n) = member_mut(&mut root.value, "m_maskDefinitions") {
        for m in items_mut(n) {
            if let Some(p) = member_mut(m, "m_primaryWeightList") {
                flag(&mut p.value, "m_skeletonName", Flag::ResourceName);
            }
            if let Some(list) = member_mut(m, "m_secondaryWeightLists") {
                for w in items_mut(list) {
                    flag(w, "m_skeletonName", Flag::ResourceName);
                }
            }
        }
    }
    Ok(Document::new(k.data.header, root))
}
