//! The 49 particle attributes.

use std::fmt;
use std::ops::{BitAnd, BitOr, BitOrAssign, Not};

pub const ATTRIBUTES: usize = 49;

/// What an attribute holds for each particle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AttributeKind {
    Float,
    Vector,
    Int,
    /// Four bones of a model.
    Bones,
    /// A pointer of the running game, which no function can name. Only those of the model renderers hold something here: which
    /// model a particle has.
    Opaque,
}

/// A particle attribute by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Attribute(u8);

use AttributeKind::{Bones, Float, Int, Opaque, Vector};

const TABLE: [(&str, AttributeKind); ATTRIBUTES] = [
    ("XYZ", Vector),
    ("LIFE_DURATION", Float),
    ("PREV_XYZ", Vector),
    ("RADIUS", Float),
    ("ROTATION", Float),
    ("ROTATION_SPEED", Float),
    ("TINT_RGB", Vector),
    ("ALPHA", Float),
    ("CREATION_TIME", Float),
    ("SEQUENCE_NUMBER", Float),
    ("TRAIL_LENGTH", Float),
    ("PARTICLE_ID", Int),
    ("YAW", Float),
    ("SEQUENCE_NUMBER1", Float),
    ("HITBOX_INDEX", Int),
    ("HITBOX_RELATIVE_XYZ", Vector),
    ("ALPHA2", Float),
    ("SCRATCH_VEC", Vector),
    ("SCRATCH_FLOAT", Float),
    ("UNUSED", Float),
    ("PITCH", Float),
    ("NORMAL", Vector),
    ("GLOW_RGB", Vector),
    ("GLOW_ALPHA", Float),
    ("SCENEOBJECTPTR", Opaque),
    ("MODEL_RENDER_HELPER_PTR", Opaque),
    ("SCRATCH_FLOAT1", Float),
    ("SCRATCH_FLOAT2", Float),
    ("SCENEOBJECTPTR_NOFREE", Opaque),
    ("REFCOUNTED_PTR", Opaque),
    ("SCRATCH_VEC2", Vector),
    ("BONE_INDICES", Bones),
    ("BONE_WEIGHTS", Vector),
    ("PARENT_PARTICLE_INDEX", Int),
    ("FORCE_SCALE", Float),
    ("MODEL_RENDER_HELPER_PTR_2", Opaque),
    ("MODEL_RENDER_HELPER_PTR_3", Opaque),
    ("MODEL_RENDER_HELPER_PTR_4", Opaque),
    ("MANUAL_ANIMATION_FRAME", Float),
    ("SHADER_EXTRA_DATA1", Float),
    ("SHADER_EXTRA_DATA2", Float),
    ("BOX_MINS", Vector),
    ("BOX_MAXS", Vector),
    ("BOX_ANGLES", Vector),
    ("BOX_FLAGS", Int),
    ("USER_EVENT_STATES", Int),
    ("PARENT_PARTICLE_ID", Int),
    ("ROPE_SEGMENT_ID", Int),
    ("ROPE_SEGMENT_DATA", Vector),
];

impl Attribute {
    pub const POSITION: Attribute = Attribute(0);
    pub const LIFETIME: Attribute = Attribute(1);
    pub const PREVIOUS_POSITION: Attribute = Attribute(2);
    pub const RADIUS: Attribute = Attribute(3);
    pub const ROTATION: Attribute = Attribute(4);
    pub const ROTATION_SPEED: Attribute = Attribute(5);
    pub const TINT: Attribute = Attribute(6);
    pub const ALPHA: Attribute = Attribute(7);
    pub const CREATION_TIME: Attribute = Attribute(8);
    pub const SEQUENCE: Attribute = Attribute(9);
    pub const TRAIL_LENGTH: Attribute = Attribute(10);
    pub const ID: Attribute = Attribute(11);
    pub const YAW: Attribute = Attribute(12);
    pub const SEQUENCE1: Attribute = Attribute(13);
    pub const HITBOX: Attribute = Attribute(14);
    pub const HITBOX_RELATIVE: Attribute = Attribute(15);
    pub const ALPHA2: Attribute = Attribute(16);
    pub const SCRATCH_FLOAT: Attribute = Attribute(18);
    /// What a function writes to when it should write nothing.
    pub const UNUSED: Attribute = Attribute(19);
    /// What the model renderers of a system keep each particle's model in, one each.
    pub(crate) const MODELS: [Attribute; 4] = [Attribute(25), Attribute(35), Attribute(36), Attribute(37)];
    pub const PITCH: Attribute = Attribute(20);
    pub const NORMAL: Attribute = Attribute(21);
    pub const GLOW: Attribute = Attribute(22);
    pub const GLOW_ALPHA: Attribute = Attribute(23);
    pub const BONES: Attribute = Attribute(31);
    pub const BONE_WEIGHTS: Attribute = Attribute(32);
    pub const PARENT_INDEX: Attribute = Attribute(33);
    pub const FORCE_SCALE: Attribute = Attribute(34);
    /// The frame of a sheet to show when a renderer's frames are set by hand.
    pub const MANUAL_ANIMATION_FRAME: Attribute = Attribute(38);
    pub const EXTRA_DATA1: Attribute = Attribute(39);
    pub const EXTRA_DATA2: Attribute = Attribute(40);
    pub const BOX_FLAGS: Attribute = Attribute(44);
    pub const EVENT_STATES: Attribute = Attribute(45);
    pub const PARENT_ID: Attribute = Attribute(46);
    pub const ROPE_SEGMENT_ID: Attribute = Attribute(47);
    pub const ROPE_SEGMENT: Attribute = Attribute(48);

    /// `None` for an index the engine has no attribute for.
    pub fn new(index: i64) -> Option<Attribute> {
        u8::try_from(index).ok().filter(|i| usize::from(*i) < ATTRIBUTES).map(Attribute)
    }

    pub fn all() -> impl Iterator<Item = Attribute> {
        (0..ATTRIBUTES as u8).map(Attribute)
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }

    pub fn kind(self) -> AttributeKind {
        TABLE[self.index()].1
    }

    pub fn name(self) -> &'static str {
        TABLE[self.index()].0
    }

    pub const fn set(self) -> AttributeSet {
        AttributeSet(1 << self.0)
    }

    /// Whether file values for it are degrees and stored values radians.
    pub fn is_angle(self) -> bool {
        matches!(self, Attribute::ROTATION | Attribute::ROTATION_SPEED | Attribute::YAW | Attribute::PITCH)
    }
}

impl fmt::Display for Attribute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A set of attributes: the engine's 64-bit masks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AttributeSet(pub u64);

impl AttributeSet {
    pub const EMPTY: AttributeSet = AttributeSet(0);

    pub const fn contains(self, a: Attribute) -> bool {
        self.0 >> a.0 & 1 == 1
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn with(self, a: Attribute) -> AttributeSet {
        AttributeSet(self.0 | 1 << a.0)
    }

    /// The attributes in index order.
    pub fn iter(self) -> impl Iterator<Item = Attribute> {
        Attribute::all().filter(move |a| self.contains(*a))
    }
}

impl BitOr for AttributeSet {
    type Output = AttributeSet;
    fn bitor(self, o: AttributeSet) -> AttributeSet {
        AttributeSet(self.0 | o.0)
    }
}

impl BitOrAssign for AttributeSet {
    fn bitor_assign(&mut self, o: AttributeSet) {
        self.0 |= o.0;
    }
}

impl BitAnd for AttributeSet {
    type Output = AttributeSet;
    fn bitand(self, o: AttributeSet) -> AttributeSet {
        AttributeSet(self.0 & o.0)
    }
}

impl Not for AttributeSet {
    type Output = AttributeSet;
    fn not(self) -> AttributeSet {
        AttributeSet(!self.0)
    }
}
