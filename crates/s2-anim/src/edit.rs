//! Editing and building clips: poses re-encoded as the compiler encodes them, header values set with checks.

use crate::clip::{Clip, Event, RootMotion, SyncEvent, SyncTrack, Track};
use crate::decode::decode_rotation;
use crate::encode::{check_frames, check_tracks, encode_frames, settings};
use crate::skeleton::Skeleton;
use crate::transform::Transform;
use crate::{Error, Result};

/// The clip duration the compiler writes for `frames` frames at `fps`: 0 for one frame, else `(frames - 1) / fps`.
pub fn duration_for(frames: u32, fps: f32) -> f32 {
    if frames <= 1 {
        0.0
    } else {
        (frames - 1) as f32 / fps
    }
}

fn finite(x: f32) -> bool {
    x.is_finite()
}

impl Clip {
    /// Every frame decoded: `[frame][track]`. An error when they would hold more than the clip's limit
    /// ([`crate::Limits`]): still tracks store nothing, so a small file can name any number of poses.
    pub fn frames(&self) -> Result<Vec<Vec<Transform>>> {
        let pose = size_of::<Vec<Transform>>() + self.tracks.len() * size_of::<Transform>();
        let (len, max) = (u64::from(self.frame_count).saturating_mul(pose as u64), self.data.limits.max_kv3_heap);
        if len > max {
            return Err(Error::TooLarge { what: "bytes of poses", len, max });
        }
        (0..self.frame_count).map(|f| self.frame(f)).collect()
    }

    // The stored words of an animated rotation, if the track is animated.
    fn rotation_words(&self, frame: usize, track: usize) -> Option<[u16; 3]> {
        let t = self.tracks.get(track).filter(|t| !t.rotation_static)?;
        let start = u64::from(*self.offsets.get(frame)?).checked_add_signed(i64::from(t.read_offset))?;
        let at = usize::try_from(start.checked_mul(2)?).ok()?;
        let b = self.pose_data.get(at..at.checked_add(6)?)?;
        Some([u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]), u16::from_le_bytes([b[4], b[5]])])
    }

    /// Replaces the poses (`[frame][track]`, one transform per track): track settings chosen as the compiler chooses
    /// them ([`crate::compress`]), poses encoded as it encodes them. A rotation equal to what the clip stores at the
    /// same frame and track keeps its words. Frame count and root motion frame count follow.
    pub fn set_poses(&mut self, frames: &[Vec<Transform>]) -> Result<()> {
        check_frames(frames, self.tracks.len())?;
        let tracks = settings(frames);
        self.put_poses(frames, tracks)
    }

    /// [`Clip::set_poses`] with the settings given (ranges, static flags, constants); every animated value must lie
    /// in its range, every static channel hold still, and read offsets be the running sums ([`crate::check_tracks`]).
    pub fn set_poses_with(&mut self, frames: &[Vec<Transform>], tracks: Vec<Track>) -> Result<()> {
        check_frames(frames, self.tracks.len())?;
        self.put_poses(frames, tracks)
    }

    fn put_poses(&mut self, frames: &[Vec<Transform>], tracks: Vec<Track>) -> Result<()> {
        check_tracks(frames, &tracks)?;
        let (data, offsets) = encode_frames(frames, &tracks, |f, t| self.rotation_words(f, t).filter(|w| decode_rotation(*w).iter().all(|c| c.is_finite())))?;
        self.frame_count = frames.len() as u32;
        self.root_motion.frame_count = i64::from(self.frame_count);
        self.tracks = tracks;
        self.pose_data = data;
        self.offsets = offsets;
        Ok(())
    }

    /// Sets `m_flDuration`, seconds: finite and not negative (0 for a single frame, as the compiler writes).
    pub fn set_duration(&mut self, seconds: f32) -> Result<()> {
        if !finite(seconds) || seconds < 0.0 || (self.frame_count <= 1 && seconds != 0.0) {
            return Err(Error::Pose { frame: 0, track: 0, reason: "the duration must be finite, not negative, and 0 for one frame" });
        }
        self.duration = seconds;
        Ok(())
    }

    /// Sets `m_bIsAdditive`. An additive clip's poses are offsets over a base pose (see [`crate::additive_delta`]):
    /// the engine multiplies rotations base * delta and adds translation and scale, so an unscaled bone has scale 0.
    pub fn set_additive(&mut self, additive: bool) {
        self.additive = additive;
    }

    /// The events, to keep, drop, change or add; checked when the clip is written.
    pub fn events_mut(&mut self) -> &mut Vec<Event> {
        &mut self.events
    }

    /// Sets `m_syncTrack`; times must be finite.
    pub fn set_sync_track(&mut self, sync: SyncTrack) -> Result<()> {
        if !sync.events.iter().all(|e| finite(e.start) && finite(e.duration)) {
            return Err(Error::Pose { frame: 0, track: 0, reason: "a sync event time is not finite" });
        }
        self.sync = sync;
        Ok(())
    }

    /// Sets `m_rootMotion`: one transform or one per frame, finite numbers; its frame count is the clip's.
    pub fn set_root_motion(&mut self, mut root_motion: RootMotion) -> Result<()> {
        check_root_motion(&root_motion, self.frame_count)?;
        root_motion.frame_count = i64::from(self.frame_count);
        self.root_motion = root_motion;
        Ok(())
    }

    /// Checks what the engine reads without bounds: offsets, read offsets and data length agree with the tracks,
    /// and the header values are finite. Run before every write.
    pub fn check(&self) -> Result<()> {
        let words: usize = self.tracks.iter().map(Track::words).sum();
        let mut running = 0i64;
        for (t, k) in self.tracks.iter().enumerate() {
            if i64::from(k.read_offset) != running {
                return Err(Error::Pose { frame: 0, track: t, reason: "the read offset is not the running sum of words" });
            }
            running += k.words() as i64;
        }
        let frames = self.frame_count as usize;
        if frames == 0 {
            return Err(Error::Pose { frame: 0, track: 0, reason: "a clip needs at least one frame" });
        }
        if self.offsets.len() != frames || self.offsets.iter().enumerate().any(|(f, &o)| o as usize != f * words) {
            return Err(Error::Count { what: "m_compressedPoseOffsets", len: self.offsets.len(), other: "m_nNumFrames", expected: frames });
        }
        if self.pose_data.len() != 2 * words * frames {
            return Err(Error::Count { what: "pose data bytes", len: self.pose_data.len(), other: "2 x words x frames", expected: 2 * words * frames });
        }
        if !finite(self.duration) || self.duration < 0.0 {
            return Err(Error::Pose { frame: 0, track: 0, reason: "the duration is not finite or negative" });
        }
        let times = self.events.iter().all(|e| finite(e.start) && finite(e.duration)) && self.sync.events.iter().all(|e| finite(e.start) && finite(e.duration));
        if !times {
            return Err(Error::Pose { frame: 0, track: 0, reason: "an event time is not finite" });
        }
        check_root_motion(&self.root_motion, self.frame_count)
    }

    /// A new clip for `skeleton` from poses (`[frame][bone]`), with settings and encoding as the compiler's.
    /// `template` is any clip compiled against the same skeleton: its `RERL` and `RED2` blocks (skeleton reference and
    /// dependency hash) are kept; nothing else of it is. Events start empty, the sync track is the one event the
    /// compiler writes by default (0 to 1), root motion one identity transform with no motion (as 9,295 game clips
    /// without root motion have, within float noise).
    pub fn from_poses(template: &Clip, skeleton: &Skeleton, frames: &[Vec<Transform>], duration: f32, additive: bool) -> Result<Clip> {
        if template.skeleton != skeleton.id() || template.tracks.len() != skeleton.bones().len() {
            return Err(Error::Count { what: "template tracks", len: template.tracks.len(), other: "the skeleton", expected: skeleton.bones().len() });
        }
        check_frames(frames, skeleton.bones().len())?;
        let mut c = Clip {
            data: template.data.clone(),
            skeleton: skeleton.id().to_owned(),
            frame_count: 0,
            duration: 0.0,
            additive,
            tracks: Vec::new(),
            pose_data: Vec::new(),
            offsets: Vec::new(),
            events: Vec::new(),
            sync: SyncTrack { events: vec![SyncEvent { id: String::new(), start: 0.0, duration: 1.0 }], start_event_offset: 0 },
            root_motion: RootMotion {
                transforms: vec![Transform::IDENTITY],
                frame_count: 0,
                average_linear_velocity: 0.0,
                average_angular_velocity: 0.0,
                total_delta: Transform::IDENTITY,
            },
            unread: template.unread.clone(),
        };
        if c.unread_counts() != [0; 4] {
            return Err(Error::Unsupported("a template with secondary animations, float channels or a sampling chain"));
        }
        let tracks = settings(frames);
        c.put_poses(frames, tracks)?;
        c.set_duration(duration)?;
        Ok(c)
    }
}

fn check_root_motion(rm: &RootMotion, frames: u32) -> Result<()> {
    let n = rm.transforms.len();
    if n != 1 && n != frames as usize {
        return Err(Error::Count { what: "root motion transforms", len: n, other: "1 or the frame count", expected: frames as usize });
    }
    let all = rm.transforms.iter().chain([&rm.total_delta]).flat_map(|t| t.to_floats());
    if !all.chain([rm.average_linear_velocity, rm.average_angular_velocity]).all(f32::is_finite) {
        return Err(Error::Pose { frame: 0, track: 0, reason: "a root motion number is not finite" });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{clip_value, file, heap, skeleton_value, still_clip};
    use crate::Limits;

    fn clip() -> (Vec<u8>, Clip) {
        // Valid rotations: a quarter and a half turn about z, then translation and scale words.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let mut words = crate::encode_rotation([0.0, 0.0, 0.38268343, 0.9238795]).to_vec();
        words.extend([1000, 2000, 3000, 4000]);
        words.extend(crate::encode_rotation([0.0, 0.0, h, h]));
        words.extend([5000, 6000, 7000, 8000]);
        let f = file(&clip_value(&words, 2));
        let c = Clip::parse(&f).unwrap();
        (f, c)
    }

    #[test]
    fn its_own_poses_and_settings_give_the_file_again() {
        let (f, mut c) = clip();
        let frames = c.frames().unwrap();
        let tracks = c.tracks().to_vec();
        c.set_poses_with(&frames, tracks).unwrap();
        c.check().unwrap();
        assert_eq!(c.to_bytes().unwrap(), f);
    }

    #[test]
    fn frames_that_need_more_than_the_limit_are_refused() {
        // Nothing but offsets is stored: 10,000 frames of 1,000 tracks are 320 MB of transforms.
        let f = still_clip(10_000, 1_000);
        assert!(f.len() < 3_000, "{} bytes", f.len());
        let c = Clip::parse(&f).unwrap();
        c.check().unwrap();
        let (r, held) = heap::measure(|| c.frames().map(|f| f.len()));
        assert!(matches!(r, Err(Error::TooLarge { .. })) && held < 1 << 20, "{r:?}, {held} bytes held for a {} byte file", f.len());
        assert_eq!(c.frame(9_999).unwrap().len(), 1_000);
        // Just what the poses hold is enough, one byte less is not.
        let f = still_clip(2_000, 500);
        let at = |max| Clip::parse_with(&f, Limits::new(max)).unwrap().frames();
        let poses = 2_000 * (500 * 32 + 24);
        assert_eq!(at(poses).unwrap().len(), 2_000);
        assert!(matches!(at(poses - 1), Err(Error::TooLarge { len, max, .. }) if len == poses && max == poses - 1));
    }

    #[test]
    fn new_poses_are_encoded_and_read_back() {
        let (_, mut c) = clip();
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let turn = Transform { translation: [0.0, 1.0, 2.0], scale: 1.0, rotation: [0.0, 0.0, h, h] };
        let frames: Vec<Vec<Transform>> = (0..3).map(|i| vec![Transform::IDENTITY, turn, Transform { translation: [i as f32, 0.0, 0.0], ..turn }]).collect();
        c.set_poses(&frames).unwrap();
        c.set_duration(duration_for(3, 30.0)).unwrap();
        let back = Clip::parse(&c.to_bytes().unwrap()).unwrap();
        assert_eq!((back.frame_count(), back.root_motion().frame_count), (3, 3));
        assert!(back.tracks()[1].rotation_static && !back.tracks()[2].translation_static);
        for (f, want) in frames.iter().enumerate() {
            let got = back.frame(f as u32).unwrap();
            for (a, b) in got.iter().zip(want) {
                assert!((0..3).all(|i| (a.translation[i] - b.translation[i]).abs() < 1e-4), "{a:?} {b:?}");
                let dot: f32 = (0..4).map(|i| a.rotation[i] * b.rotation[i]).sum();
                assert!(dot.abs() > 0.99999);
            }
        }
    }

    #[test]
    fn motion_in_a_static_channel_is_refused_not_dropped() {
        let (_, mut c) = clip();
        let at = |x: f32| vec![Transform { translation: [x, 0.0, 0.0], ..Transform::IDENTITY }; 3];
        let still = crate::compress(&[at(0.0)]).unwrap();
        let before = c.pose_data().to_vec();
        assert!(matches!(c.set_poses_with(&[at(0.0), at(5.0)], still.clone()), Err(Error::Pose { frame: 1, track: 0, .. })));
        assert_eq!((c.pose_data(), c.frame_count()), (&before[..], 2));
        c.set_poses_with(&[at(0.0), at(0.0)], still).unwrap();
    }

    #[test]
    fn a_clip_is_built_from_a_skeleton_and_a_template() {
        let (_, t) = clip();
        let sk = Skeleton::parse(&file(&skeleton_value())).unwrap();
        // The fixture skeleton has 2 bones and the clip 3 tracks: refused.
        assert!(Clip::from_poses(&t, &sk, &[vec![Transform::IDENTITY; 2]], 0.0, false).is_err());
    }

    #[test]
    fn hostile_builder_input_is_an_error() {
        let (_, mut c) = clip();
        let good = vec![vec![Transform::IDENTITY; 3]];
        assert!(c.set_poses(&[]).is_err());
        assert!(c.set_poses(&[vec![Transform::IDENTITY; 2]]).is_err());
        for bad in [f32::NAN, f32::INFINITY, -f32::INFINITY] {
            let mut p = good.clone();
            p[0][2].scale = bad;
            assert!(c.set_poses(&p).is_err());
        }
        let mut p = good.clone();
        p[0][1].rotation = [0.5, 0.5, 0.5, 0.6];
        assert!(c.set_poses(&p).is_err());
        let mut p = good.clone();
        p[0][1].rotation = [0.0; 4];
        assert!(c.set_poses(&p).is_err());
        assert!(c.set_duration(f32::NAN).is_err());
        assert!(c.set_duration(-1.0).is_err());
        let mut rm = c.root_motion().clone();
        rm.transforms = vec![Transform::IDENTITY; 5];
        assert!(c.set_root_motion(rm).is_err());
        c.events_mut()[0].start = f32::NAN;
        assert!(c.to_bytes().is_err());
    }
}
