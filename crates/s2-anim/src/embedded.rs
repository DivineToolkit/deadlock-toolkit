//! The older animations embedded in models (`ANIM` and `AGRP` blocks of a `vmdl_c`), decoded as
//! `animationsystem.dll` decodes their segments (decoder classes `CCompressed*`, build 27334807).

use std::collections::{HashMap, HashSet};

use s2_resource::{FourCC, Resource};

use crate::doc::{root, At, Budget, Limits};
use crate::transform::{qmul, Transform};
use crate::{Error, Result};

/// A bone of the animation group's decode key (`AGRP.m_decodeKey.m_boneArray`): name, parent and reference pose.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyBone {
    /// `m_name`.
    pub name: String,
    /// `m_parent`: `None` for a root.
    pub parent: Option<usize>,
    /// `m_pos`, `m_scale`, `m_quat`: the pose a bone takes when an animation has no data for it.
    pub pose: Transform,
}

/// What a data channel animates (`m_dataChannelArray`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChannelKind {
    /// `BoneChannel` `Position`.
    Position,
    /// `BoneChannel` `Angle`.
    Rotation,
    /// `BoneChannel` `Scale`.
    Scale,
    /// Any other channel (morphs, user values); its samples are not decoded.
    Other,
}

/// One data channel: its kind and the element (bone) names its element ids index.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// `m_szChannelClass`.
    pub class: String,
    /// `m_szVariableName`.
    pub variable: String,
    /// From class and variable.
    pub kind: ChannelKind,
    /// `m_szElementNameArray`.
    pub elements: Vec<String>,
    /// `m_nElementIndexArray`: each element's id in the decode key's element space, the id segments store.
    pub element_ids: Vec<i64>,
}

impl Channel {
    /// The element a segment's element id names.
    pub fn element(&self, id: u16) -> Option<&str> {
        let i = self.element_ids.iter().position(|&x| x == i64::from(id))?;
        self.elements.get(i).map(String::as_str)
    }
}

/// A run of frames and the segments that hold them (`m_frameblockArray`).
#[derive(Debug, Clone, PartialEq)]
pub struct FrameBlock {
    /// `m_nStartFrame`.
    pub start: u32,
    /// `m_nEndFrame`, inclusive.
    pub end: u32,
    /// `m_segmentIndexArray`: indices into the segment list.
    pub segments: Vec<usize>,
}

/// One root movement key (`m_movementArray`).
#[derive(Debug, Clone, PartialEq)]
pub struct Movement {
    /// `endframe`.
    pub end_frame: i64,
    /// `position`.
    pub position: [f32; 3],
    /// `angle`, degrees.
    pub angle: f32,
}

/// One embedded animation (`m_animArray`).
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddedAnimation {
    /// `m_name`.
    pub name: String,
    /// `fps`.
    pub fps: f32,
    /// `m_pData.m_nFrames`, as stored: a small file can name up to 2^32-1 frames of still bones, so bound a loop that
    /// keeps every pose.
    pub frame_count: u32,
    /// `m_pData.m_nFramesPerBlock`: 0 when one block holds every frame.
    pub frames_per_block: u32,
    /// `m_flags.m_bLooping`.
    pub looping: bool,
    /// `m_flags.m_bDelta`.
    pub delta: bool,
    /// `m_flags.m_bHidden`.
    pub hidden: bool,
    /// `m_pData.m_frameblockArray`.
    pub blocks: Vec<FrameBlock>,
    /// `m_movementArray`.
    pub movement: Vec<Movement>,
}

impl EmbeddedAnimation {
    // The block the engine reads a frame from and the frame's place in it (`sub_18047DCF0`, `sub_18047E230`).
    fn place(&self, frame: u32) -> (usize, usize) {
        let (per, n) = (self.frames_per_block, self.frame_count);
        if per == 0 {
            (0, frame as usize)
        } else if n > per && frame == n - 1 {
            ((n / per) as usize + 1, 0)
        } else {
            ((frame / per) as usize, (frame % per) as usize)
        }
    }
}

/// One bone's samples at a frame; `None` where no segment of the frame has data for it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BoneSample {
    /// From the `Position` channel.
    pub position: Option<[f32; 3]>,
    /// From the `Angle` channel, quaternion x, y, z, w.
    pub rotation: Option<[f32; 4]>,
    /// From the `Scale` channel.
    pub scale: Option<f32>,
}

impl BoneSample {
    /// A sample of an offset clip on the rest pose: turned after it, moved from it, scaled by it. A channel
    /// without a sample changes nothing. See [`EmbeddedAnimations::holds_offsets`].
    pub fn over(&self, rest: &Transform) -> Transform {
        let p = self.position.unwrap_or_default();
        Transform {
            translation: std::array::from_fn(|k| rest.translation[k] + p[k]),
            scale: rest.scale * self.scale.unwrap_or(1.0),
            rotation: self.rotation.map_or(rest.rotation, |q| qmul(rest.rotation, q)),
        }
    }
}

// The angle between two rotations, of any length.
fn angle(a: [f32; 4], b: [f32; 4]) -> f64 {
    let dot = |a: [f32; 4], b: [f32; 4]| (0..4).map(|k| f64::from(a[k]) * f64::from(b[k])).sum::<f64>();
    let long = (dot(a, a) * dot(b, b)).sqrt();
    if long > 0.0 {
        2.0 * (dot(a, b).abs() / long).min(1.0).acos()
    } else {
        0.0
    }
}

/// The decoder classes the engine knows, by the name `m_decoderArray` gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decoder {
    StaticFloat,
    FullFloat,
    StaticVector3,
    StaticFullVector3,
    AnimVector3,
    DeltaVector3,
    FullVector3,
    StaticQuaternion,
    AnimQuaternion,
    FullQuaternion,
    // A class whose samples this crate does not decode.
    Unknown,
}

impl Decoder {
    fn from_name(name: &str) -> Decoder {
        match name {
            "CCompressedStaticFloat" => Decoder::StaticFloat,
            "CCompressedFullFloat" => Decoder::FullFloat,
            "CCompressedStaticVector3" => Decoder::StaticVector3,
            "CCompressedStaticFullVector3" => Decoder::StaticFullVector3,
            "CCompressedAnimVector3" => Decoder::AnimVector3,
            "CCompressedDeltaVector3" => Decoder::DeltaVector3,
            "CCompressedFullVector3" => Decoder::FullVector3,
            "CCompressedStaticQuaternion" => Decoder::StaticQuaternion,
            "CCompressedAnimQuaternion" => Decoder::AnimQuaternion,
            "CCompressedFullQuaternion" => Decoder::FullQuaternion,
            _ => Decoder::Unknown,
        }
    }

    // Bytes before the frames, then bytes per element per frame (0 for a static decoder).
    fn layout(self) -> (usize, usize) {
        match self {
            Decoder::StaticFloat => (4, 0),
            Decoder::FullFloat => (0, 4),
            Decoder::StaticVector3 => (6, 0),
            Decoder::StaticFullVector3 => (12, 0),
            Decoder::AnimVector3 => (0, 6),
            Decoder::DeltaVector3 => (12, 6),
            Decoder::FullVector3 => (0, 12),
            Decoder::StaticQuaternion => (6, 0),
            Decoder::AnimQuaternion => (0, 6),
            Decoder::FullQuaternion => (0, 16),
            Decoder::Unknown => (0, 0),
        }
    }
}

/// A segment (`m_segmentArray`): one channel's data for some elements over the frames of a block.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// `m_nLocalChannel`: index into the channels.
    pub channel: usize,
    /// The decoder class name, from the container's first word.
    pub decoder: String,
    /// Element ids, as the channel's `m_nElementIndexArray` numbers its elements.
    pub elements: Vec<u16>,
    // The decoder, and the container's data after its element ids.
    kind: Decoder,
    data: Vec<u8>,
}

/// The embedded animations of a model: decode key, channels, animations and segments.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddedAnimations {
    bones: Vec<KeyBone>,
    channels: Vec<Channel>,
    animations: Vec<EmbeddedAnimation>,
    segments: Vec<Segment>,
    // Per channel: element id to the bone its name is, `None` when no bone has it.
    targets: Vec<HashMap<u16, Option<usize>>>,
}

// About the most heap an entry of the two maps below takes, spare room included.
const MAP_ENTRY: u64 = 64;

// The first element with an id and the first bone with a name count.
fn targets(bones: &[KeyBone], channels: &[Channel]) -> Vec<HashMap<u16, Option<usize>>> {
    let mut by_name = HashMap::with_capacity(bones.len());
    for (i, b) in bones.iter().enumerate() {
        by_name.entry(b.name.as_str()).or_insert(i);
    }
    let of = |c: &Channel| {
        let mut ids = HashMap::new();
        for (&id, name) in c.element_ids.iter().zip(&c.elements) {
            if let Ok(id) = u16::try_from(id) {
                ids.entry(id).or_insert_with(|| by_name.get(name.as_str()).copied());
            }
        }
        ids
    };
    channels.iter().map(of).collect()
}

/// Half to float as the engine converts it (`sub_180494A50`): the 15 low bits shifted into place times 2^112,
/// infinity or NaN when that reaches 65536, the sign from bit 15.
pub fn half_to_f32(h: u16) -> f32 {
    let mut v = f32::from_bits(u32::from(h & 0x7fff) << 13) * f32::from_bits(0x7780_0000);
    if v >= 65536.0 {
        v = f32::from_bits(v.to_bits() | 0x7f80_0000);
    }
    f32::from_bits(v.to_bits() | ((u32::from(h) << 16) & 0x8000_0000))
}

/// A 48-bit quaternion as the engine decodes it (`sub_180494D10`): three 15-bit values `(w & 0x7fff) - 16384`
/// times `4.3162985e-5`, the fourth `sqrt(1 - sum of squares)` negated when bit 15 of the third word is set;
/// bit 15 of the first two words place it (00 w, 01 x, 10 y, 11 z).
pub fn decode_quaternion48(words: [u16; 3]) -> [f32; 4] {
    let scale = f32::from_bits(0x3835_09E7);
    let v = words.map(|w| (f32::from(w & 0x7fff) - 16384.0) * scale);
    let mut d = (1.0 - ((v[0] * v[0] + v[1] * v[1]) + v[2] * v[2])).sqrt();
    if words[2] & 0x8000 != 0 {
        d = -d;
    }
    let q = [v[0], v[1], v[2], d];
    // Shuffle 78 for the first flag, then 147 for the second, as the engine applies them.
    let q = if words[0] & 0x8000 != 0 { [q[2], q[3], q[0], q[1]] } else { q };
    if words[1] & 0x8000 != 0 {
        [q[3], q[0], q[1], q[2]]
    } else {
        q
    }
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

fn f32_at(b: &[u8], i: usize) -> Option<f32> {
    Some(f32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?))
}

fn vector(b: &[u8], i: usize, half: bool) -> Option<[f32; 3]> {
    Some(if half {
        [half_to_f32(u16_at(b, i)?), half_to_f32(u16_at(b, i + 2)?), half_to_f32(u16_at(b, i + 4)?)]
    } else {
        [f32_at(b, i)?, f32_at(b, i + 4)?, f32_at(b, i + 8)?]
    })
}

/// One element's decoded value.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Value {
    Float(f32),
    Vector([f32; 3]),
    Quaternion([f32; 4]),
}

impl Segment {
    // Element `e`'s value at local frame `f`; `None` when the container is too short.
    fn value(&self, e: usize, f: usize) -> Option<Value> {
        let n = self.elements.len();
        let (head, per) = self.kind.layout();
        let d = &self.data;
        let frame = |size: usize| f.checked_mul(n)?.checked_add(e)?.checked_mul(size);
        Some(match self.kind {
            Decoder::StaticFloat => Value::Float(f32_at(d, e * 4)?),
            Decoder::FullFloat => Value::Float(f32_at(d, frame(per)?)?),
            Decoder::StaticVector3 => Value::Vector(vector(d, e * 6, true)?),
            Decoder::StaticFullVector3 => Value::Vector(vector(d, e * 12, false)?),
            Decoder::AnimVector3 => Value::Vector(vector(d, frame(per)?, true)?),
            Decoder::FullVector3 => Value::Vector(vector(d, frame(per)?, false)?),
            Decoder::DeltaVector3 => {
                let base = vector(d, e * 12, false)?;
                let delta = vector(d, (n * head).checked_add(frame(per)?)?, true)?;
                Value::Vector([0, 1, 2].map(|i| delta[i] + base[i]))
            }
            Decoder::StaticQuaternion => Value::Quaternion(decode_quaternion48([u16_at(d, e * 6)?, u16_at(d, e * 6 + 2)?, u16_at(d, e * 6 + 4)?])),
            Decoder::AnimQuaternion => {
                let i = frame(per)?;
                Value::Quaternion(decode_quaternion48([u16_at(d, i)?, u16_at(d, i + 2)?, u16_at(d, i + 4)?]))
            }
            Decoder::FullQuaternion => {
                let i = frame(per)?;
                Value::Quaternion([f32_at(d, i)?, f32_at(d, i + 4)?, f32_at(d, i + 8)?, f32_at(d, i + 12)?])
            }
            Decoder::Unknown => return None,
        })
    }

    /// Whether the container holds every frame of a block of `frames` frames for every element.
    fn holds(&self, frames: usize) -> bool {
        let (head, per) = self.kind.layout();
        let n = self.elements.len();
        let need = n.checked_mul(head).and_then(|h| n.checked_mul(per)?.checked_mul(frames)?.checked_add(h));
        self.kind != Decoder::Unknown && need.is_some_and(|need| self.data.len() >= need)
    }
}

fn channel_kind(class: &str, variable: &str) -> ChannelKind {
    match (class, variable) {
        ("BoneChannel", "Position") => ChannelKind::Position,
        ("BoneChannel", "Angle") => ChannelKind::Rotation,
        ("BoneChannel", "Scale") => ChannelKind::Scale,
        _ => ChannelKind::Other,
    }
}

fn count(at: &At<'_>, what: &'static str) -> Result<u32> {
    match u32::try_from(at.int()?) {
        Ok(v) => Ok(v),
        Err(_) => at.bad(what),
    }
}

impl EmbeddedAnimations {
    /// The embedded animations of a `vmdl_c`; `None` when it has no `ANIM` block.
    pub fn parse(vmdl_c: &[u8]) -> Result<Option<EmbeddedAnimations>> {
        Self::parse_with(vmdl_c, Limits::default())
    }

    /// [`EmbeddedAnimations::parse`] within `limits`: both KV3 blocks and what is read out of them share the heap budget.
    pub fn parse_with(vmdl_c: &[u8], limits: Limits) -> Result<Option<EmbeddedAnimations>> {
        let res = Resource::parse(vmdl_c)?;
        let Some((_, anim)) = res.find(FourCC::ANIM) else { return Ok(None) };
        let (_, group) = res.find(FourCC::AGRP).ok_or(Error::MissingBlock(FourCC::AGRP))?;
        let mut budget = Budget::new(limits);
        let (adoc, gdoc) = (budget.decode(anim, true)?, budget.decode(group, true)?);
        let (a, g) = (At::root(root(&adoc)), At::root(root(&gdoc)));
        let key = g.get("m_decodeKey")?;
        let bones_at = key.get("m_boneArray")?;
        let n = bones_at.len();
        let mut bones = budget.room(n)?;
        for (i, b) in bones_at.items()?.enumerate() {
            let parent = match b.get("m_parent")?.int()? {
                -1 => None,
                p if (0..i as i64).contains(&p) => Some(p as usize),
                p => return Err(Error::Parent { bone: i, parent: p }),
            };
            let [x, y, z] = b.get("m_pos")?.floats::<3>()?;
            let pose = Transform { translation: [x, y, z], scale: b.get("m_scale")?.f32()?, rotation: b.get("m_quat")?.floats::<4>()? };
            bones.push(KeyBone { name: budget.text(&b.get("m_name")?)?, parent, pose });
        }
        let channels_at = key.get("m_dataChannelArray")?;
        let channels = budget.list(&channels_at, |budget, c| {
            let class = budget.text(&c.get("m_szChannelClass")?)?;
            let variable = budget.text(&c.get("m_szVariableName")?)?;
            let elements = budget.list(&c.get("m_szElementNameArray")?, Budget::text)?;
            let element_ids = budget.list(&c.get("m_nElementIndexArray")?, |_, e| e.int())?;
            if element_ids.len() != elements.len() {
                return Err(Error::Count { what: "m_nElementIndexArray", len: element_ids.len(), other: "m_szElementNameArray", expected: elements.len() });
            }
            Ok(Channel { kind: channel_kind(&class, &variable), class, variable, elements, element_ids })
        })?;
        let decoders_at = a.get("m_decoderArray")?;
        let decoders = budget.list(&decoders_at, |budget, d| budget.text(&d.get("m_szName")?))?;
        let segments_at = a.get("m_segmentArray")?;
        let segments = budget.list(&segments_at, |budget, s| {
            let container = s.get("m_container")?;
            let b = container.blob()?;
            let bad = || container.bad("a segment container: decoder, cardinality, element count, size, element ids");
            // The fourth word, the container size in 16 bits, is not read by the decoders.
            let (Some(dec), Some(n)) = (u16_at(b, 0), u16_at(b, 4)) else { return bad() };
            let ids_end = 8 + 2 * usize::from(n);
            if b.len() < ids_end {
                return bad();
            }
            let elements = (0..usize::from(n)).filter_map(|i| u16_at(b, 8 + 2 * i)).collect();
            let decoder = decoders.get(usize::from(dec)).ok_or_else(|| Error::Field { path: container.path(), want: "a decoder index in m_decoderArray" })?;
            let ch = s.get("m_nLocalChannel")?;
            let channel =
                usize::try_from(ch.int()?).ok().filter(|&c| c < channels.len()).ok_or_else(|| Error::Field { path: ch.path(), want: "a channel index" })?;
            budget.charge((b.len() + decoder.len()) as u64)?;
            Ok(Segment { channel, kind: Decoder::from_name(decoder), decoder: decoder.clone(), elements, data: b[ids_end..].to_vec() })
        })?;
        let anims_at = a.get("m_animArray")?;
        let animations = budget.list(&anims_at, |budget, x| {
            let data = x.get("m_pData")?;
            let flags = x.get("m_flags")?;
            let blocks_at = data.get("m_frameblockArray")?;
            let blocks = budget.list(&blocks_at, |budget, fb| {
                let segs = budget.list(&fb.get("m_segmentIndexArray")?, |_, i| {
                    usize::try_from(i.int()?).ok().filter(|&i| i < segments.len()).ok_or_else(|| Error::Field { path: i.path(), want: "a segment index" })
                })?;
                let (start, end) = (count(&fb.get("m_nStartFrame")?, "a frame")?, count(&fb.get("m_nEndFrame")?, "a frame")?);
                if end < start {
                    return fb.bad("a block that ends at or after its start");
                }
                Ok(FrameBlock { start, end, segments: segs })
            })?;
            let moves = x.get("m_movementArray")?;
            let movement = budget.list(&moves, |_, m| {
                Ok(Movement { end_frame: m.get("endframe")?.int()?, position: m.get("position")?.floats::<3>()?, angle: m.get("angle")?.f32()? })
            })?;
            Ok(EmbeddedAnimation {
                name: budget.text(&x.get("m_name")?)?,
                fps: x.get("fps")?.f32()?,
                frame_count: count(&data.get("m_nFrames")?, "a frame count")?,
                frames_per_block: count(&data.get("m_nFramesPerBlock")?, "a frame count")?,
                looping: flags.get("m_bLooping")?.bool()?,
                delta: flags.get("m_bDelta")?.bool()?,
                hidden: flags.get("m_bHidden")?.bool()?,
                blocks,
                movement,
            })
        })?;
        budget.charge(MAP_ENTRY * (bones.len() + channels.iter().map(|c| c.elements.len()).sum::<usize>()) as u64)?;
        let targets = targets(&bones, &channels);
        Ok(Some(EmbeddedAnimations { bones, channels, animations, segments, targets }))
    }

    /// The decode key's bones: names, parents and reference poses.
    pub fn bones(&self) -> &[KeyBone] {
        &self.bones
    }

    /// The data channels.
    pub fn channels(&self) -> &[Channel] {
        &self.channels
    }

    /// The animations, in stored order.
    pub fn animations(&self) -> &[EmbeddedAnimation] {
        &self.animations
    }

    /// The segments the frame blocks point at.
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// The animation with this name (exact).
    pub fn find(&self, name: &str) -> Option<usize> {
        self.animations.iter().position(|a| a.name == name)
    }

    /// Whether animation `anim` stores offsets from the rest pose, to be put on it with [`BoneSample::over`]. No
    /// flag in the file says so: on bones that rest well away from identity, the samples of an offset lie less than
    /// half as far from identity as from the rest rotation, over the first, middle and last frame. It does not look at
    /// [`EmbeddedAnimation::delta`]; test that first.
    pub fn holds_offsets(&self, anim: usize) -> bool {
        let Some(last) = self.animations.get(anim).and_then(|a| a.frame_count.checked_sub(1)) else { return false };
        let (mut samples, mut to_identity, mut to_rest) = (0, 0.0, 0.0);
        for f in [0, last.div_ceil(2), last] {
            let Ok(pose) = self.frame(anim, f) else { continue };
            for (bone, sample) in self.bones.iter().zip(&pose) {
                let rest = bone.pose.rotation;
                if let Some(q) = sample.rotation.filter(|_| rest[3].abs() < 0.97) {
                    samples += 1;
                    to_identity += angle(q, Transform::IDENTITY.rotation);
                    to_rest += angle(q, rest);
                }
            }
        }
        samples >= 3 && to_identity < 0.5 * to_rest
    }

    /// Every decode-key bone's samples at `frame` of animation `anim`: the block the engine reads the frame from, each of its
    /// segments decoded at the frame's place in the block, elements put on bones by name. Between two frames the engine
    /// blends places `p` and `p + 1` of the first frame's block; blending this with the next frame's result instead differs
    /// only where that frame opens another block, by at most 0.0034 units and 0.000005 degrees in the game's files.
    pub fn frame(&self, anim: usize, frame: u32) -> Result<Vec<BoneSample>> {
        let a = self.animations.get(anim).ok_or(Error::Track { track: anim, tracks: self.animations.len() })?;
        if frame >= a.frame_count {
            return Err(Error::Frame { frame, frames: a.frame_count });
        }
        let (k, local) = a.place(frame);
        let block = a.blocks.get(k).filter(|b| local <= (b.end - b.start) as usize).ok_or(Error::NoOffset { frame, offsets: a.blocks.len() })?;
        self.samples(block, local, frame)
    }

    // The samples a block holds at its frame `local`.
    fn samples(&self, block: &FrameBlock, local: usize, frame: u32) -> Result<Vec<BoneSample>> {
        let frames = (block.end - block.start) as usize + 1;
        let mut out = vec![BoneSample::default(); self.bones.len()];
        // A segment listed again only writes the same values again: its last place counts.
        let mut seen = HashSet::new();
        let mut order: Vec<usize> = block.segments.iter().rev().copied().filter(|&si| seen.insert(si)).collect();
        order.reverse();
        for si in order {
            let s = &self.segments[si];
            let ch = &self.channels[s.channel];
            if ch.kind == ChannelKind::Other {
                continue;
            }
            if !s.holds(frames) {
                return Err(Error::Truncated { track: si, frame });
            }
            for (e, &id) in s.elements.iter().enumerate() {
                let Some(&bone) = self.targets[s.channel].get(&id) else { return Err(Error::Track { track: usize::from(id), tracks: ch.elements.len() }) };
                let Some(bone) = bone else { continue };
                let v = s.value(e, local).ok_or(Error::Truncated { track: si, frame })?;
                let slot = &mut out[bone];
                match (ch.kind, v) {
                    (ChannelKind::Position, Value::Vector(p)) => slot.position = Some(p),
                    (ChannelKind::Rotation, Value::Quaternion(q)) => slot.rotation = Some(q),
                    (ChannelKind::Scale, Value::Float(x)) => slot.scale = Some(x),
                    _ => return Err(Error::Unsupported("a decoder whose values do not fit their channel")),
                }
            }
        }
        Ok(out)
    }

    /// [`EmbeddedAnimations::frame`] with every missing sample taken from the decode key's reference pose.
    pub fn pose(&self, anim: usize, frame: u32) -> Result<Vec<Transform>> {
        Ok(self
            .frame(anim, frame)?
            .into_iter()
            .zip(&self.bones)
            .map(|(s, b)| Transform {
                translation: s.position.unwrap_or(b.pose.translation),
                scale: s.scale.unwrap_or(b.pose.scale),
                rotation: s.rotation.unwrap_or(b.pose.rotation),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_convert_as_the_engine_converts_them() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(half_to_f32(0x7bff), 65504.0);
        assert!(half_to_f32(0x7c00).is_infinite() && half_to_f32(0x7e00).is_nan());
        assert_eq!(half_to_f32(0x8000).to_bits(), 0x8000_0000);
    }

    #[test]
    fn a_48_bit_quaternion_puts_the_rebuilt_component_where_the_flags_say() {
        // All three stored values 0 (16384): the rebuilt component is 1.
        let z = 16384u16;
        assert_eq!(decode_quaternion48([z, z, z]), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(decode_quaternion48([z, 0x8000 | z, z]), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(decode_quaternion48([0x8000 | z, z, z]), [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(decode_quaternion48([0x8000 | z, 0x8000 | z, z]), [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(decode_quaternion48([z, z, 0x8000 | z]), [0.0, 0.0, 0.0, -1.0]);
        // Stored values come first in order: a = (w0 - 16384) * scale.
        let q = decode_quaternion48([z + 1000, z, z]);
        assert!((q[0] - 1000.0 * f32::from_bits(0x3835_09E7)).abs() < 1e-9 && q[3] > 0.99);
    }

    use crate::testutil::{arr, d, kv3, obj, s};
    use s2_kv3::Value as V;

    // Two bones; positions in a full vector segment, rotations in a 48-bit segment; two frames.
    fn model() -> Vec<u8> {
        model_resting([0.0, 0.0, 0.0, 1.0])
    }

    // The root rests turned by `root`; its samples are identity in both frames.
    fn model_resting(root: [f64; 4]) -> Vec<u8> {
        let bone = |name: &str, parent: i64| {
            let rest = if parent < 0 { root } else { [0.0, 0.0, 0.0, 1.0] };
            obj(vec![
                ("m_name", s(name)),
                ("m_parent", V::Int(parent)),
                ("m_pos", arr(vec![d(0.0), d(0.0), d(1.0)])),
                ("m_quat", arr(rest.iter().map(|&x| d(x)).collect())),
                ("m_scale", d(1.0)),
            ])
        };
        let channel = |var: &str, first: i64| {
            obj(vec![
                ("m_szChannelClass", s("BoneChannel")),
                ("m_szVariableName", s(var)),
                ("m_szElementNameArray", arr(vec![s("root"), s("spine")])),
                ("m_nElementIndexArray", arr(vec![V::Int(first), V::Int(first + 1)])),
            ])
        };
        let group = obj(vec![(
            "m_decodeKey",
            obj(vec![
                ("m_boneArray", arr(vec![bone("root", -1), bone("spine", 0)])),
                ("m_dataChannelArray", arr(vec![channel("Position", 0), channel("Angle", 2)])),
            ]),
        )]);
        let mut pos = vec![1u8, 0, 3, 0, 2, 0, 0, 0, 0, 0, 1, 0];
        for v in [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0] {
            pos.extend(v.to_le_bytes());
        }
        let z = 16384u16;
        let mut rot = vec![0u8, 0, 4, 0, 2, 0, 0, 0, 2, 0, 3, 0];
        for w in [z, z, z, z, 0x8000 | z, z, z, z, z, z, z, 0x8000 | z] {
            rot.extend(w.to_le_bytes());
        }
        let seg = |ch: i64, b: Vec<u8>| obj(vec![("m_nLocalChannel", V::Int(ch)), ("m_container", V::Blob(b))]);
        let dec = |n: &str| obj(vec![("m_szName", s(n))]);
        let anim = obj(vec![
            ("m_name", s("run")),
            ("m_flags", obj(vec![("m_bLooping", V::Bool(true)), ("m_bDelta", V::Bool(false)), ("m_bHidden", V::Bool(false))])),
            ("fps", d(30.0)),
            (
                "m_pData",
                obj(vec![
                    ("m_nFrames", V::Int(2)),
                    ("m_nFramesPerBlock", V::Int(0)),
                    (
                        "m_frameblockArray",
                        arr(vec![obj(vec![
                            ("m_nStartFrame", V::Int(0)),
                            ("m_nEndFrame", V::Int(1)),
                            ("m_segmentIndexArray", arr(vec![V::Int(0), V::Int(1)])),
                        ])]),
                    ),
                ]),
            ),
            ("m_movementArray", arr(vec![])),
        ]);
        let anims = obj(vec![
            ("m_animArray", arr(vec![anim])),
            ("m_decoderArray", arr(vec![dec("CCompressedAnimQuaternion"), dec("CCompressedFullVector3")])),
            ("m_segmentArray", arr(vec![seg(0, pos), seg(1, rot)])),
        ]);
        let mut buf = s2_resource::ResourceBuf::new(0);
        buf.push(FourCC::ANIM, kv3(&anims)).unwrap();
        buf.push(FourCC::AGRP, kv3(&group)).unwrap();
        buf.encode()
    }

    #[test]
    fn a_model_decodes_frame_by_frame_and_hostile_bytes_do_not_panic() {
        let f = model();
        let e = EmbeddedAnimations::parse(&f).unwrap().unwrap();
        assert_eq!((e.find("run"), e.animations()[0].frame_count, e.animations()[0].looping), (Some(0), 2, true));
        let s1 = e.frame(0, 1).unwrap();
        assert_eq!(s1[1].position, Some([10.0, 11.0, 12.0]));
        assert_eq!(s1[1].rotation, Some([0.0, 0.0, 0.0, -1.0]));
        assert_eq!(e.frame(0, 0).unwrap()[1].rotation, Some([1.0, 0.0, 0.0, 0.0]));
        assert_eq!(e.pose(0, 0).unwrap()[0].scale, 1.0);
        assert!(matches!(e.frame(0, 2), Err(Error::Frame { .. })));
        assert!(e.frame(1, 0).is_err());
        let mut g = f.clone();
        for i in 0..g.len() {
            for x in [0x01, 0x80, 0xff] {
                g[i] ^= x;
                if let Ok(Some(e)) = EmbeddedAnimations::parse(&g) {
                    for a in 0..e.animations().len() {
                        for fr in [0, 1, 2, u32::MAX] {
                            let _ = e.pose(a, fr);
                        }
                    }
                }
                g[i] ^= x;
            }
        }
    }

    #[test]
    fn offsets_are_told_by_the_bones_that_rest_far_from_identity() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let holds = |rest, anim| EmbeddedAnimations::parse(&model_resting(rest)).unwrap().unwrap().holds_offsets(anim);
        assert!(holds([0.0, 0.0, h, h], 0));
        assert!(!holds([0.0, 0.0, h, h], 1));
        // A bone that rests near identity tells nothing.
        assert!(!holds([0.0, 0.0, 0.1, 0.995], 0));
    }

    // One bone resting a quarter turn about z, and three frames, each turned so many degrees about z or without a sample.
    fn turning(frames: [Option<f32>; 3]) -> EmbeddedAnimations {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let bone = obj(vec![
            ("m_name", s("root")),
            ("m_parent", V::Int(-1)),
            ("m_pos", arr(vec![d(0.0), d(0.0), d(0.0)])),
            ("m_quat", arr(vec![d(0.0), d(0.0), d(h), d(h)])),
            ("m_scale", d(1.0)),
        ]);
        let channel = obj(vec![
            ("m_szChannelClass", s("BoneChannel")),
            ("m_szVariableName", s("Angle")),
            ("m_szElementNameArray", arr(vec![s("root")])),
            ("m_nElementIndexArray", arr(vec![V::Int(0)])),
        ]);
        let group = obj(vec![("m_decodeKey", obj(vec![("m_boneArray", arr(vec![bone])), ("m_dataChannelArray", arr(vec![channel]))]))]);
        let segment = |degrees: Option<f32>| {
            let (sin, cos) = (degrees.unwrap_or(0.0).to_radians() / 2.0).sin_cos();
            let mut blob = vec![0u8, 0, 0, 0, 1, 0, 0, 0, 0, 0];
            blob.extend(f32s(&[0.0, 0.0, sin, cos]));
            obj(vec![("m_nLocalChannel", V::Int(0)), ("m_container", V::Blob(blob))])
        };
        // One frame a block; the last frame has a block of its own after those.
        let blocks = [(0, 0), (1, 1), (2, 2), (2, 2), (2, 2)].map(|(k, f)| {
            let used = if frames[f].is_some() { vec![V::Int(k.min(2) as i64)] } else { vec![] };
            obj(vec![("m_nStartFrame", V::Int(f as i64)), ("m_nEndFrame", V::Int(f as i64)), ("m_segmentIndexArray", arr(used))])
        });
        let anim = obj(vec![
            ("m_name", s("a")),
            ("m_flags", obj(vec![("m_bLooping", V::Bool(false)), ("m_bDelta", V::Bool(false)), ("m_bHidden", V::Bool(false))])),
            ("fps", d(30.0)),
            ("m_pData", obj(vec![("m_nFrames", V::Int(3)), ("m_nFramesPerBlock", V::Int(1)), ("m_frameblockArray", arr(blocks.into()))])),
            ("m_movementArray", arr(vec![])),
        ]);
        let anims = obj(vec![
            ("m_animArray", arr(vec![anim])),
            ("m_decoderArray", arr(vec![obj(vec![("m_szName", s("CCompressedFullQuaternion"))])])),
            ("m_segmentArray", arr(frames.map(segment).into())),
        ]);
        let mut buf = s2_resource::ResourceBuf::new(0);
        buf.push(FourCC::ANIM, kv3(&anims)).unwrap();
        buf.push(FourCC::AGRP, kv3(&group)).unwrap();
        EmbeddedAnimations::parse(&buf.encode()).unwrap().unwrap()
    }

    #[test]
    fn offsets_take_three_samples_over_the_first_middle_and_last_frame() {
        let holds = |frames| turning(frames).holds_offsets(0);
        assert!(holds([Some(0.0); 3]));
        // Two samples are too few.
        assert!(!holds([Some(0.0), Some(0.0), None]));
        assert!(!holds([Some(0.0), None, None]));
        // The first frame alone would say offsets; the other two sit on the rest.
        assert!(!holds([Some(0.0), Some(90.0), Some(90.0)]));
        // Less than half as far from identity as from the rest: 25 of 65 degrees is, 34 of 56 is not.
        assert!(holds([Some(25.0); 3]));
        assert!(!holds([Some(34.0); 3]));
    }

    #[test]
    fn an_offset_goes_on_the_rest_pose() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let rest = Transform { translation: [1.0, 2.0, 3.0], scale: 2.0, rotation: [0.0, 0.0, h, h] };
        let sample = BoneSample { position: Some([10.0, 0.0, 0.0]), rotation: Some([1.0, 0.0, 0.0, 0.0]), scale: Some(3.0) };
        let on = sample.over(&rest);
        assert_eq!((on.translation, on.scale, on.rotation), ([11.0, 2.0, 3.0], 6.0, [h, h, 0.0, 0.0]));
        assert_eq!(BoneSample::default().over(&rest), rest);
    }

    // `n` bones and elements, ids in reverse order, one rotation segment the single block lists `repeat` times.
    fn wide_model(n: u16, repeat: usize) -> Vec<u8> {
        let names: Vec<String> = (0..n).map(|i| format!("b{i}")).collect();
        let bones = names.iter().map(|name| {
            obj(vec![
                ("m_name", s(name)),
                ("m_parent", V::Int(-1)),
                ("m_pos", arr(vec![d(0.0), d(0.0), d(0.0)])),
                ("m_quat", arr(vec![d(0.0), d(0.0), d(0.0), d(1.0)])),
                ("m_scale", d(1.0)),
            ])
        });
        let channel = obj(vec![
            ("m_szChannelClass", s("BoneChannel")),
            ("m_szVariableName", s("Angle")),
            ("m_szElementNameArray", arr(names.iter().map(|x| s(x)).collect())),
            ("m_nElementIndexArray", arr((0..n).map(|i| V::Int(i64::from(i))).collect())),
        ]);
        let group = obj(vec![("m_decodeKey", obj(vec![("m_boneArray", arr(bones.collect())), ("m_dataChannelArray", arr(vec![channel]))]))]);
        let mut blob: Vec<u8> = [0, 0, n, 0].iter().flat_map(|w| w.to_le_bytes()).collect();
        blob.extend((0..n).rev().flat_map(u16::to_le_bytes));
        // Element 0 of the segment is the last bone: x is its own.
        blob.extend((0..n).flat_map(|e| [16384 + e % 1000, 16384, 16384]).flat_map(u16::to_le_bytes));
        let block = obj(vec![("m_nStartFrame", V::Int(0)), ("m_nEndFrame", V::Int(0)), ("m_segmentIndexArray", arr(vec![V::Int(0); repeat]))]);
        let anim = obj(vec![
            ("m_name", s("a")),
            ("m_flags", obj(vec![("m_bLooping", V::Bool(false)), ("m_bDelta", V::Bool(false)), ("m_bHidden", V::Bool(false))])),
            ("fps", d(30.0)),
            ("m_pData", obj(vec![("m_nFrames", V::Int(1)), ("m_nFramesPerBlock", V::Int(0)), ("m_frameblockArray", arr(vec![block]))])),
            ("m_movementArray", arr(vec![])),
        ]);
        let anims = obj(vec![
            ("m_animArray", arr(vec![anim])),
            ("m_decoderArray", arr(vec![obj(vec![("m_szName", s("CCompressedAnimQuaternion"))])])),
            ("m_segmentArray", arr(vec![obj(vec![("m_nLocalChannel", V::Int(0)), ("m_container", V::Blob(blob))])])),
        ]);
        let mut buf = s2_resource::ResourceBuf::new(0);
        buf.push(FourCC::ANIM, kv3(&anims)).unwrap();
        buf.push(FourCC::AGRP, kv3(&group)).unwrap();
        buf.encode()
    }

    #[test]
    fn wide_and_repeated_segments_decode_in_time() {
        for (n, repeat) in [(u16::MAX, 1), (20_000, 20_000)] {
            let e = EmbeddedAnimations::parse(&wide_model(n, repeat)).unwrap().unwrap();
            let start = std::time::Instant::now();
            let f = e.frame(0, 0).unwrap();
            assert!(start.elapsed() < std::time::Duration::from_secs(1), "{n} elements, listed {repeat} times: {:?}", start.elapsed());
            let last = usize::from(n) - 1;
            assert_eq!(f[last].rotation, Some([0.0, 0.0, 0.0, 1.0]));
            assert_eq!(f[last - 7].rotation, Some(decode_quaternion48([16391, 16384, 16384])));
            assert!(f.iter().all(|x| x.rotation.is_some()));
        }
    }

    // The least heap that decodes one block.
    fn need(file: &[u8], kind: FourCC) -> u64 {
        let res = Resource::parse(file).unwrap();
        let block = res.find(kind).unwrap().1;
        let fits = |max| s2_kv3::decode_with(block, s2_kv3::DecodeOptions { max_heap_bytes: Some(max), keep_empty_typed: true }).is_ok();
        let (mut lo, mut hi) = (0, s2_kv3::DEFAULT_MAX_HEAP);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if fits(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    }

    #[test]
    fn both_blocks_share_one_heap_budget() {
        let f = model();
        let (anim, group) = (need(&f, FourCC::ANIM), need(&f, FourCC::AGRP));
        assert!(EmbeddedAnimations::parse_with(&f, Limits::new(anim.max(group))).is_err());
        assert!(EmbeddedAnimations::parse_with(&f, Limits::new(2 * (anim + group))).is_ok());
    }

    #[test]
    fn copies_count_against_the_budget() {
        // 200 empty segments, each naming one decoder with a 100 KB name.
        let channel = obj(vec![
            ("m_szChannelClass", s("BoneChannel")),
            ("m_szVariableName", s("Angle")),
            ("m_szElementNameArray", arr(vec![])),
            ("m_nElementIndexArray", arr(vec![])),
        ]);
        let group = obj(vec![("m_decodeKey", obj(vec![("m_boneArray", arr(vec![])), ("m_dataChannelArray", arr(vec![channel]))]))]);
        let segment = obj(vec![("m_nLocalChannel", V::Int(0)), ("m_container", V::Blob(vec![0; 8]))]);
        let anims = obj(vec![
            ("m_animArray", arr(vec![])),
            ("m_decoderArray", arr(vec![obj(vec![("m_szName", s(&"x".repeat(100_000)))])])),
            ("m_segmentArray", arr(vec![segment; 200])),
        ]);
        let mut buf = s2_resource::ResourceBuf::new(0);
        buf.push(FourCC::ANIM, kv3(&anims)).unwrap();
        buf.push(FourCC::AGRP, kv3(&group)).unwrap();
        let f = buf.encode();
        let blocks = need(&f, FourCC::ANIM) + need(&f, FourCC::AGRP);
        assert!(blocks < 2_000_000, "{blocks}");
        assert!(matches!(EmbeddedAnimations::parse_with(&f, Limits::new(4_000_000)), Err(Error::TooLarge { .. })));
        assert!(EmbeddedAnimations::parse_with(&f, Limits::new(30_000_000)).is_ok());
    }

    // One bone in blocks of one position segment each: x is 100 times the block plus the frame in it.
    fn blocks_model(per: i64, frames: i64, blocks: &[(i64, i64)]) -> EmbeddedAnimations {
        let bone = obj(vec![
            ("m_name", s("root")),
            ("m_parent", V::Int(-1)),
            ("m_pos", arr(vec![d(0.0), d(0.0), d(0.0)])),
            ("m_quat", arr(vec![d(0.0), d(0.0), d(0.0), d(1.0)])),
            ("m_scale", d(1.0)),
        ]);
        let channel = obj(vec![
            ("m_szChannelClass", s("BoneChannel")),
            ("m_szVariableName", s("Position")),
            ("m_szElementNameArray", arr(vec![s("root")])),
            ("m_nElementIndexArray", arr(vec![V::Int(0)])),
        ]);
        let group = obj(vec![("m_decodeKey", obj(vec![("m_boneArray", arr(vec![bone])), ("m_dataChannelArray", arr(vec![channel]))]))]);
        let segment = |k: usize, (start, end): (i64, i64)| {
            let mut blob = vec![0u8, 0, 0, 0, 1, 0, 0, 0, 0, 0];
            for f in 0..=end - start {
                blob.extend(f32s(&[(100 * k as i64 + f) as f32, 0.0, 0.0]));
            }
            obj(vec![("m_nLocalChannel", V::Int(0)), ("m_container", V::Blob(blob))])
        };
        let block = |k: usize, (start, end): (i64, i64)| {
            obj(vec![("m_nStartFrame", V::Int(start)), ("m_nEndFrame", V::Int(end)), ("m_segmentIndexArray", arr(vec![V::Int(k as i64)]))])
        };
        let data = obj(vec![
            ("m_nFrames", V::Int(frames)),
            ("m_nFramesPerBlock", V::Int(per)),
            ("m_frameblockArray", arr(blocks.iter().enumerate().map(|(k, &b)| block(k, b)).collect())),
        ]);
        let anim = obj(vec![
            ("m_name", s("a")),
            ("m_flags", obj(vec![("m_bLooping", V::Bool(false)), ("m_bDelta", V::Bool(false)), ("m_bHidden", V::Bool(false))])),
            ("fps", d(30.0)),
            ("m_pData", data),
            ("m_movementArray", arr(vec![])),
        ]);
        let anims = obj(vec![
            ("m_animArray", arr(vec![anim])),
            ("m_decoderArray", arr(vec![obj(vec![("m_szName", s("CCompressedFullVector3"))])])),
            ("m_segmentArray", arr(blocks.iter().enumerate().map(|(k, &b)| segment(k, b)).collect())),
        ]);
        let mut buf = s2_resource::ResourceBuf::new(0);
        buf.push(FourCC::ANIM, kv3(&anims)).unwrap();
        buf.push(FourCC::AGRP, kv3(&group)).unwrap();
        EmbeddedAnimations::parse(&buf.encode()).unwrap().unwrap()
    }

    #[test]
    fn a_frame_two_blocks_hold_comes_from_the_one_the_engine_reads() {
        let x = |e: &EmbeddedAnimations, f| e.frame(0, f).map(|s| s[0].position.unwrap()[0]);
        // Laid out as the game's: a boundary frame opens its own block, the last frame has the last block.
        let e = blocks_model(2, 5, &[(0, 2), (2, 4), (4, 4), (4, 4)]);
        assert_eq!((0..5).map(|f| x(&e, f).unwrap()).collect::<Vec<_>>(), [0.0, 1.0, 100.0, 101.0, 300.0]);
        let e = blocks_model(3, 3, &[(0, 2), (2, 2), (2, 2)]);
        assert_eq!((0..3).map(|f| x(&e, f).unwrap()).collect::<Vec<_>>(), [0.0, 1.0, 2.0]);
        // A block that is not there, or too short for the frame, is an error.
        let e = blocks_model(2, 5, &[(0, 2), (2, 2)]);
        assert_eq!(x(&e, 2).unwrap(), 100.0);
        assert!(x(&e, 3).is_err() && x(&e, 4).is_err());
    }

    #[test]
    #[ignore = "reads the installed game"]
    fn game_blocks_are_laid_out_as_the_engine_looks_them_up() {
        let Some(corpus) = s2_testkit::Corpus::open() else { return };
        let (mut one, mut several, mut shared, mut differ) = (0u64, 0u64, 0u64, 0u64);
        let (mut turn, mut shift, mut scale) = (0f32, 0f32, 0f32);
        corpus.for_each(&s2_testkit::Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None }, |item| {
            let Some(e) = EmbeddedAnimations::parse(item.bytes).unwrap() else { return };
            for (i, a) in e.animations.iter().enumerate() {
                let (per, last) = (a.frames_per_block, a.frame_count - 1);
                if per == 0 {
                    one += 1;
                    assert_eq!((a.blocks.len(), a.blocks[0].start, a.blocks[0].end), (1, 0, last), "{} {}", item.path, a.name);
                    continue;
                }
                several += 1;
                let want: Vec<(u32, u32)> = (0..a.frame_count / per + 2).map(|k| ((k * per).min(last), ((k + 1) * per).min(last))).collect();
                assert_eq!(a.blocks.iter().map(|b| (b.start, b.end)).collect::<Vec<_>>(), want, "{} {}", item.path, a.name);
                // Of the blocks that hold a frame the last is read, unless one block is long enough; how far is the first from it?
                for f in 0..a.frame_count {
                    let first = a.blocks.iter().position(|b| b.start <= f && f <= b.end).unwrap();
                    let (x, y) = (e.samples(&a.blocks[first], (f - a.blocks[first].start) as usize, f).unwrap(), e.frame(i, f).unwrap());
                    let (used, local) = a.place(f);
                    let last_holder = a.blocks.iter().rposition(|b| b.start <= f && f <= b.end).unwrap();
                    assert_eq!(used, if a.frame_count > per { last_holder } else { 0 }, "{} {} frame {f}", item.path, a.name);
                    assert_eq!(a.blocks[used].start + local as u32, f);
                    shared += u64::from(used != first);
                    differ += u64::from(x != y);
                    for (x, y) in x.iter().zip(&y) {
                        assert_eq!(
                            (x.position.is_some(), x.rotation.is_some(), x.scale.is_some()),
                            (y.position.is_some(), y.rotation.is_some(), y.scale.is_some())
                        );
                        if let (Some(p), Some(q)) = (x.position, y.position) {
                            shift = (0..3).map(|i| (p[i] - q[i]).abs()).fold(shift, f32::max);
                        }
                        if let (Some(p), Some(q)) = (x.rotation, y.rotation) {
                            turn = turn.max(crate::rotation_difference(p, q));
                        }
                        if let (Some(p), Some(q)) = (x.scale, y.scale) {
                            scale = scale.max((p - q).abs());
                        }
                    }
                }
            }
        });
        println!("{one} animations in one block, {several} in several; {shared} frames held by an earlier block too, {differ} not bit-equal there");
        println!("largest difference: rotation {turn} degrees, position {shift}, scale {scale}");
        // No frame is shared when the first block that holds a frame is the one read.
        assert!(several > 0 && shared > 0);
    }

    fn seg(kind: Decoder, n: usize, data: Vec<u8>) -> Segment {
        Segment { channel: 0, decoder: String::new(), elements: (0..n as u16).collect(), kind, data }
    }

    fn f32s(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    fn segment_layouts_follow_the_decoders() {
        // Two elements, two frames of full vectors: frame-major, element after element.
        let s = seg(Decoder::FullVector3, 2, f32s(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0]));
        assert!(s.holds(2) && !s.holds(3));
        assert_eq!(s.value(1, 1), Some(Value::Vector([10.0, 11.0, 12.0])));
        // Delta: float bases for every element, then half deltas per frame.
        let mut d = f32s(&[1.0, 1.0, 1.0, 2.0, 2.0, 2.0]);
        d.extend([0x3c00u16, 0, 0, 0, 0x3c00, 0, 0, 0, 0xc000, 0, 0, 0].iter().flat_map(|h| h.to_le_bytes()));
        let s = seg(Decoder::DeltaVector3, 2, d);
        assert!(s.holds(2));
        assert_eq!(s.value(0, 0), Some(Value::Vector([2.0, 1.0, 1.0])));
        assert_eq!(s.value(1, 0), Some(Value::Vector([2.0, 3.0, 2.0])));
        assert_eq!(s.value(0, 1), Some(Value::Vector([1.0, 1.0, -1.0])));
        assert_eq!(s.value(1, 1), Some(Value::Vector([2.0, 2.0, 2.0])));
        let s = seg(Decoder::StaticFloat, 2, f32s(&[0.5, 0.25]));
        assert_eq!((s.value(1, 7), s.holds(9)), (Some(Value::Float(0.25)), true));
        assert_eq!(seg(Decoder::FullFloat, 2, f32s(&[0.5])).value(1, 0), None);
    }
}
