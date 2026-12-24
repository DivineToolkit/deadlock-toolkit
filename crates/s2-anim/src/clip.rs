//! Compiled clips (`vnmclip_c`, `CNmClip`): header, track settings, events, sync track and root motion.

use s2_kv3::{Document, Node};

use crate::doc::{root, At, Budget, Data, Limits, NodeLen};
use crate::transform::Transform;
use crate::{Error, Result};

/// A quantisation window: a stored `u16` maps linearly onto `start ..= start + length`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    /// `m_flRangeStart`: the value of word 0, and the value of a static channel.
    pub start: f32,
    /// `m_flRangeLength`: word 65535 is `start + length`.
    pub length: f32,
}

/// One bone's `m_trackCompressionSettings`: per channel either a constant or a range for the stored words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    /// `m_translationRangeX`, `Y`, `Z`.
    pub translation: [Range; 3],
    /// `m_scaleRange`.
    pub scale: Range,
    /// `m_nTrackReadOffset`: where this track's words start in a frame, in words.
    pub read_offset: i32,
    /// Quaternion x, y, z, w; the rotation when it is static.
    pub constant_rotation: [f32; 4],
    /// `m_bIsRotationStatic`: no rotation words; the rotation is `constant_rotation`.
    pub rotation_static: bool,
    /// `m_bIsTranslationStatic`: no translation words; the translation is the range starts.
    pub translation_static: bool,
    /// `m_bIsScaleStatic`: no scale word; the scale is the scale range start.
    pub scale_static: bool,
}

impl Track {
    /// Words this track stores per frame: 3 for a rotation, 3 for a translation, 1 for a scale, each only when animated.
    pub fn words(&self) -> usize {
        3 * usize::from(!self.rotation_static) + 3 * usize::from(!self.translation_static) + usize::from(!self.scale_static)
    }

    /// The transform of a fully static track: the constant rotation and every range's start.
    pub fn constant(&self) -> Transform {
        Transform {
            translation: [self.translation[0].start, self.translation[1].start, self.translation[2].start],
            scale: self.scale.start,
            rotation: self.constant_rotation,
        }
    }
}

/// A clip event (`m_events`): when it starts and lasts, as fractions of the clip, and what it carries.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// `_class`, such as `CNmFootEvent`.
    pub class: String,
    /// `m_flStartTime`, a fraction of the clip.
    pub start: f32,
    /// `m_flDuration`, a fraction of the clip.
    pub duration: f32,
    /// `m_syncID`.
    pub sync_id: String,
    /// The class's own fields.
    pub kind: EventKind,
}

/// The fields of each event class the game's clips use; enum values stay the names the files store.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum EventKind {
    /// `CNmTaggedSoundEvent`: `m_name`, `m_relevance`, `m_position`, `m_attachmentName`,
    /// `m_bContinuePlayingSoundAtDurationEnd`, `m_flDurationInterruptionThreshold`.
    Sound { name: String, relevance: String, position: String, attachment: String, continue_at_end: bool, interruption_threshold: f32 },
    /// `CNmFootEvent`: `m_phase`.
    Foot { phase: String },
    /// `CNmIDEvent`: `m_ID`, `m_secondaryID`.
    Id { id: String, secondary_id: String },
    /// `CNmLegacyEvent`: `m_animEventClassName`, and `m_KV` as stored (a free-form table per event class).
    Legacy { class_name: String, kv: Node },
    /// `CNmTransitionEvent`: `m_rule`, `m_ID`.
    Transition { rule: String, id: String },
    /// `CNmParticleEvent`.
    Particle(Box<ParticleEvent>),
    /// `CNmBodyGroupEvent`: `m_target`, `m_groupName`, `m_choiceName`.
    BodyGroup { target: String, group: String, choice: String },
    /// `CNmOrientationWarpEvent`.
    OrientationWarp,
    /// A class no game clip uses: the members after `m_syncID`, as stored.
    Other(Vec<(String, Node)>),
}

/// The fields of a `CNmParticleEvent`.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleEvent {
    /// `m_relevance`.
    pub relevance: String,
    /// `m_type`: `Create`, `Create_CFG` and so on.
    pub kind: String,
    /// `m_target`.
    pub target: String,
    /// `m_hParticleSystem`, a resource name.
    pub system: String,
    /// `m_tags`.
    pub tags: String,
    /// `m_bStopImmediately`.
    pub stop_immediately: bool,
    /// `m_bDetachFromOwner`.
    pub detach_from_owner: bool,
    /// `m_bPlayEndCap`.
    pub play_end_cap: bool,
    /// `m_attachmentPoint0`/`m_attachmentType0` and `m_attachmentPoint1`/`m_attachmentType1`.
    pub attachments: [(String, String); 2],
    /// `m_config`.
    pub config: String,
    /// `m_effectForConfig`.
    pub effect_for_config: String,
}

/// One sync event: a named stretch of the clip, as fractions.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncEvent {
    /// `m_ID`.
    pub id: String,
    /// `m_startTime`.
    pub start: f32,
    /// `m_duration`.
    pub duration: f32,
}

/// `m_syncTrack`.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncTrack {
    /// `m_syncEvents`.
    pub events: Vec<SyncEvent>,
    /// `m_nStartEventOffset`.
    pub start_event_offset: i64,
}

/// `m_rootMotion`: the root's motion, stored apart from the bone tracks.
#[derive(Debug, Clone, PartialEq)]
pub struct RootMotion {
    /// One per frame, or a single one.
    pub transforms: Vec<Transform>,
    /// `m_nNumFrames`.
    pub frame_count: i64,
    /// `m_flAverageLinearVelocity`, units a second.
    pub average_linear_velocity: f32,
    /// `m_flAverageAngularVelocityRadians`, radians a second.
    pub average_angular_velocity: f32,
    /// `m_totalDelta`: the root's move from the first to the last frame.
    pub total_delta: Transform,
}

/// A compiled clip: header, tracks and compressed poses. Writing rebuilds `DATA` from these values.
#[derive(Debug, Clone)]
pub struct Clip {
    pub(crate) data: Data,
    pub(crate) skeleton: String,
    pub(crate) frame_count: u32,
    pub(crate) duration: f32,
    pub(crate) additive: bool,
    pub(crate) tracks: Vec<Track>,
    pub(crate) pose_data: Vec<u8>,
    pub(crate) offsets: Vec<u32>,
    pub(crate) events: Vec<Event>,
    pub(crate) sync: SyncTrack,
    pub(crate) root_motion: RootMotion,
    // m_secondaryAnimations, m_floatChannelData, m_modelSpaceSamplingChain, m_modelSpaceBoneSamplingIndices as stored.
    pub(crate) unread: [Node; 4],
}

pub(crate) const UNREAD: [&str; 4] = ["m_secondaryAnimations", "m_floatChannelData", "m_modelSpaceSamplingChain", "m_modelSpaceBoneSamplingIndices"];

impl Clip {
    /// Reads a `vnmclip_c` with the default limits.
    pub fn parse(bytes: &[u8]) -> Result<Clip> {
        Self::parse_with(bytes, Limits::default())
    }

    /// Reads a `vnmclip_c`; a missing or mistyped field is an error naming it.
    pub fn parse_with(bytes: &[u8], limits: Limits) -> Result<Clip> {
        let (data, doc, mut budget) = Data::parse(bytes, limits)?;
        let root = At::root(root(&doc));
        let tracks_at = root.get("m_trackCompressionSettings")?;
        let tracks = budget.list(&tracks_at, |_, t| track(t))?;
        if tracks.len() > crate::skeleton::MAX_BONES {
            return Err(Error::TooLarge { what: "tracks", len: tracks.len() as u64, max: crate::skeleton::MAX_BONES as u64 });
        }
        let offsets_at = root.get("m_compressedPoseOffsets")?;
        let offsets = budget.list(&offsets_at, |_, o| o.u32())?;
        let events_at = root.get("m_events")?;
        let events = budget.list(&events_at, event)?;
        let sync_at = root.get("m_syncTrack")?;
        let sync_events = sync_at.get("m_syncEvents")?;
        let sync = SyncTrack {
            events: budget.list(&sync_events, |budget, e| {
                Ok(SyncEvent { id: budget.text(&e.get("m_ID")?)?, start: e.get("m_startTime")?.percent()?, duration: e.get("m_duration")?.percent()? })
            })?,
            start_event_offset: sync_at.get("m_nStartEventOffset")?.int()?,
        };
        let rm = root.get("m_rootMotion")?;
        let rm_transforms = rm.get("m_transforms")?;
        let root_motion = RootMotion {
            transforms: budget.list(&rm_transforms, |_, t| t.transform())?,
            frame_count: rm.get("m_nNumFrames")?.int()?,
            average_linear_velocity: rm.get("m_flAverageLinearVelocity")?.f32()?,
            average_angular_velocity: rm.get("m_flAverageAngularVelocityRadians")?.f32()?,
            total_delta: rm.get("m_totalDelta")?.transform()?,
        };
        let mut raw = |key: &'static str| budget.array(&root.get(key)?);
        let unread = [raw(UNREAD[0])?, raw(UNREAD[1])?, raw(UNREAD[2])?, raw(UNREAD[3])?];
        let pose_at = root.get("m_compressedPoseData")?;
        let pose_data = pose_at.blob()?;
        budget.charge(pose_data.len() as u64)?;
        Ok(Clip {
            skeleton: budget.text(&root.get("m_skeleton")?)?,
            frame_count: root.get("m_nNumFrames")?.u32()?,
            duration: root.get("m_flDuration")?.f32()?,
            additive: root.get("m_bIsAdditive")?.bool()?,
            pose_data: pose_data.to_vec(),
            unread,
            tracks,
            offsets,
            events,
            sync,
            root_motion,
            data,
        })
    }

    /// The resource version in the file header (0 in the game's files).
    pub fn version(&self) -> u16 {
        self.data.version()
    }

    /// Blocks that a lenient read found with empty typed arrays and mended; [`Clip::to_bytes`] writes them mended.
    pub fn mended(&self) -> &[usize] {
        &self.data.mended
    }

    /// `m_skeleton`: the skeleton's resource name, without `_c`.
    pub fn skeleton(&self) -> &str {
        &self.skeleton
    }

    /// `m_nNumFrames`.
    pub fn frame_count(&self) -> u32 {
        self.frame_count
    }

    /// `m_flDuration`, seconds.
    pub fn duration(&self) -> f32 {
        self.duration
    }

    /// `m_bIsAdditive`: the poses are offsets the engine puts on a base pose: rotation `base * delta`,
    /// translation and scale `base + delta` (`sub_18043A540`), so an unscaled bone stores scale 0.
    pub fn is_additive(&self) -> bool {
        self.additive
    }

    /// One per skeleton bone, in bone order.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// `m_compressedPoseData`: every frame's words, little-endian `u16`.
    pub fn pose_data(&self) -> &[u8] {
        &self.pose_data
    }

    /// `m_compressedPoseOffsets`: where each frame starts in [`Clip::pose_data`], in words.
    pub fn pose_offsets(&self) -> &[u32] {
        &self.offsets
    }

    /// `m_events`.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// `m_syncTrack`.
    pub fn sync_track(&self) -> &SyncTrack {
        &self.sync
    }

    /// `m_rootMotion`.
    pub fn root_motion(&self) -> &RootMotion {
        &self.root_motion
    }

    /// Entries of `m_secondaryAnimations`, `m_floatChannelData`, `m_modelSpaceSamplingChain` and
    /// `m_modelSpaceBoneSamplingIndices`; all empty in every game clip, so their layouts are not read.
    pub fn unread_counts(&self) -> [usize; 4] {
        [0, 1, 2, 3].map(|i| self.unread[i].value_len())
    }

    /// The `DATA` document as the crate writes it from the typed values.
    pub fn document(&self) -> Result<Document> {
        crate::write::clip_document(self)
    }

    /// The file: `DATA` rebuilt from the typed values, the other blocks as read; fails what [`Clip::check`] refuses.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.check()?;
        self.data.write(&self.document()?)
    }
}

fn range(at: &At<'_>) -> Result<Range> {
    Ok(Range { start: at.get("m_flRangeStart")?.f32()?, length: at.get("m_flRangeLength")?.f32()? })
}

fn track(t: &At<'_>) -> Result<Track> {
    Ok(Track {
        translation: [range(&t.get("m_translationRangeX")?)?, range(&t.get("m_translationRangeY")?)?, range(&t.get("m_translationRangeZ")?)?],
        scale: range(&t.get("m_scaleRange")?)?,
        read_offset: t.get("m_nTrackReadOffset")?.i32()?,
        constant_rotation: t.get("m_constantRotation")?.floats::<4>()?,
        rotation_static: t.get("m_bIsRotationStatic")?.bool()?,
        translation_static: t.get("m_bIsTranslationStatic")?.bool()?,
        scale_static: t.get("m_bIsScaleStatic")?.bool()?,
    })
}

fn event(budget: &mut Budget, e: &At<'_>) -> Result<Event> {
    let class = budget.text(&e.get("_class")?)?;
    let mut text = |k: &'static str| budget.text(&e.get(k)?);
    let kind = match class.as_str() {
        "CNmTaggedSoundEvent" => EventKind::Sound {
            name: text("m_name")?,
            relevance: text("m_relevance")?,
            position: text("m_position")?,
            attachment: text("m_attachmentName")?,
            continue_at_end: e.get("m_bContinuePlayingSoundAtDurationEnd")?.bool()?,
            interruption_threshold: e.get("m_flDurationInterruptionThreshold")?.f32()?,
        },
        "CNmFootEvent" => EventKind::Foot { phase: text("m_phase")? },
        "CNmIDEvent" => EventKind::Id { id: text("m_ID")?, secondary_id: text("m_secondaryID")? },
        "CNmLegacyEvent" => EventKind::Legacy { class_name: text("m_animEventClassName")?, kv: budget.node(e.get("m_KV")?.node)? },
        "CNmTransitionEvent" => EventKind::Transition { rule: text("m_rule")?, id: text("m_ID")? },
        "CNmParticleEvent" => EventKind::Particle(Box::new(ParticleEvent {
            relevance: text("m_relevance")?,
            kind: text("m_type")?,
            target: text("m_target")?,
            system: text("m_hParticleSystem")?,
            tags: text("m_tags")?,
            stop_immediately: e.get("m_bStopImmediately")?.bool()?,
            detach_from_owner: e.get("m_bDetachFromOwner")?.bool()?,
            play_end_cap: e.get("m_bPlayEndCap")?.bool()?,
            attachments: [(text("m_attachmentPoint0")?, text("m_attachmentType0")?), (text("m_attachmentPoint1")?, text("m_attachmentType1")?)],
            config: text("m_config")?,
            effect_for_config: text("m_effectForConfig")?,
        })),
        "CNmBodyGroupEvent" => EventKind::BodyGroup { target: text("m_target")?, group: text("m_groupName")?, choice: text("m_choiceName")? },
        "CNmOrientationWarpEvent" => EventKind::OrientationWarp,
        _ => {
            let own = || e.node.members().skip_while(|(k, _)| *k != "m_syncID").skip(1);
            let mut members = budget.room(own().count())?;
            for (k, n) in own() {
                budget.charge(k.len() as u64)?;
                members.push((k.to_string(), budget.node(n)?));
            }
            EventKind::Other(members)
        }
    };
    Ok(Event {
        start: e.get("m_flStartTime")?.percent()?,
        duration: e.get("m_flDuration")?.percent()?,
        sync_id: budget.text(&e.get("m_syncID")?)?,
        class,
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{clip_value, file, with};
    use s2_kv3::Value;

    const WORDS: [u16; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];

    #[test]
    fn an_empty_typed_list_is_read_only_leniently_and_written_mended() {
        let clean = crate::testutil::still_clip(2, 1);
        let f = crate::testutil::both_blocks_empty_typed(&clean, "m_secondaryAnimations");
        assert!(matches!(Clip::parse(&f), Err(crate::Error::Kv3(s2_kv3::Error::EmptyTypedArray))));
        let lenient = crate::Limits::default().with_lenient(true);
        let read = Clip::parse_with(&f, lenient).unwrap();
        assert_eq!(read.mended(), [0, 1]);
        let out = read.to_bytes().unwrap();
        crate::testutil::assert_same_values(&out, &clean);
        assert!(Clip::parse_with(&out, lenient).unwrap().mended().is_empty());
    }

    #[test]
    fn reads_the_header_tracks_and_events_and_writes_the_same_bytes() {
        let f = file(&clip_value(&WORDS, 2));
        let c = Clip::parse(&f).unwrap();
        assert_eq!(c.to_bytes().unwrap(), f);
        assert_eq!((c.skeleton(), c.frame_count(), c.duration(), c.is_additive(), c.version()), ("models/t/t.vnmskel", 2, (1.0f64 / 30.0) as f32, false, 0));
        assert_eq!(c.tracks().len(), 3);
        assert_eq!(c.tracks().iter().map(Track::words).collect::<Vec<_>>(), vec![0, 3, 4]);
        let t = &c.tracks()[2];
        assert_eq!((t.read_offset, t.translation[1], t.scale), (3, Range { start: 11.0, length: 2.0 }, Range { start: 1.0, length: 0.5 }));
        assert_eq!(c.tracks()[0].constant().translation, [0.0, 1.0, 2.0]);
        assert_eq!(c.pose_offsets(), &[0, 7]);
        assert_eq!(c.pose_data().len(), 28);
        let e = &c.events()[0];
        assert_eq!((e.class.as_str(), e.start, e.duration, &e.kind), ("CNmFootEvent", 0.25, 0.0, &EventKind::Foot { phase: "LeftFootDown".into() }));
        assert_eq!(c.sync_track().events, vec![SyncEvent { id: String::new(), start: 0.0, duration: 1.0 }]);
        assert_eq!((c.root_motion().transforms.len(), c.root_motion().frame_count), (1, 2));
        assert_eq!(c.unread_counts(), [0; 4]);
    }

    #[test]
    fn a_mistyped_track_field_is_named() {
        let v = with(&clip_value(&WORDS, 2), "m_compressedPoseOffsets", Value::Array(vec![Value::Int(-1)]));
        assert_eq!(Clip::parse(&file(&v)).unwrap_err().to_string(), "m_compressedPoseOffsets[0] is missing or not an integer from 0 to 2^32-1");
        let v = with(&clip_value(&WORDS, 2), "m_compressedPoseData", Value::Int(3));
        assert_eq!(Clip::parse(&file(&v)).unwrap_err().to_string(), "m_compressedPoseData is missing or not a blob");
    }

    #[test]
    fn hostile_bytes_do_not_panic() {
        let f = file(&clip_value(&WORDS, 2));
        for cut in 0..f.len() {
            let _ = Clip::parse(&f[..cut]);
        }
        let mut g = f.clone();
        for i in 0..g.len() {
            g[i] ^= 0xa5;
            let _ = Clip::parse(&g);
            g[i] ^= 0xa5;
        }
    }
}
