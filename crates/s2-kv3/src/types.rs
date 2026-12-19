//! The lossless document model: wire types, flags, nodes and the string table.

/// KV3 binary version. The game ships both; its saver only writes v5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Version {
    V4,
    V5,
}

/// The 16-byte format id stored after the magic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    /// `7c161274-e906-9846-aff2-e63eb59037e7`, the generic format most game files carry.
    pub const GENERIC: Guid = Guid([0x7c, 0x16, 0x12, 0x74, 0xe9, 0x06, 0x98, 0x46, 0xaf, 0xf2, 0xe6, 0x3e, 0xb5, 0x90, 0x37, 0xe7]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Compression {
    None,
    /// `frame_size` is the most a blob chunk decompresses to (the game writes 16384).
    Lz4 {
        frame_size: u16,
    },
    Zstd,
}

/// The values a document needs beyond its tree to reproduce the original bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Header {
    pub version: Version,
    pub format: Guid,
    pub compression: Compression,
    pub dict_id: u16,
}

/// Node type codes 1 to 27 as stored in the type stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum WireType {
    Null = 1,
    Bool = 2,
    Int64 = 3,
    UInt64 = 4,
    Double = 5,
    String = 6,
    Blob = 7,
    Array = 8,
    Object = 9,
    ArrayTyped = 10,
    Int32 = 11,
    UInt32 = 12,
    True = 13,
    False = 14,
    Int64Zero = 15,
    Int64One = 16,
    DoubleZero = 17,
    DoubleOne = 18,
    Float = 19,
    Int16 = 20,
    UInt16 = 21,
    Int8 = 22,
    UInt8 = 23,
    ArrayTypedByteLength = 24,
    ArrayTypedAux = 25,
    UInt32Zero = 26,
    UInt32One = 27,
}

impl WireType {
    pub fn from_code(code: u8) -> Option<Self> {
        use WireType::*;
        Some(match code {
            1 => Null,
            2 => Bool,
            3 => Int64,
            4 => UInt64,
            5 => Double,
            6 => String,
            7 => Blob,
            8 => Array,
            9 => Object,
            10 => ArrayTyped,
            11 => Int32,
            12 => UInt32,
            13 => True,
            14 => False,
            15 => Int64Zero,
            16 => Int64One,
            17 => DoubleZero,
            18 => DoubleOne,
            19 => Float,
            20 => Int16,
            21 => UInt16,
            22 => Int8,
            23 => UInt8,
            24 => ArrayTypedByteLength,
            25 => ArrayTypedAux,
            26 => UInt32Zero,
            27 => UInt32One,
            _ => return None,
        })
    }

    pub fn code(self) -> u8 {
        self as u8
    }

    /// Typed arrays: one element type, then the values.
    pub fn is_typed_array(self) -> bool {
        matches!(self, WireType::ArrayTyped | WireType::ArrayTypedByteLength | WireType::ArrayTypedAux)
    }

    /// Types whose value is the code itself and that store nothing in the lanes.
    pub fn is_constant(self) -> bool {
        use WireType::*;
        matches!(self, Null | True | False | Int64Zero | Int64One | DoubleZero | DoubleOne | UInt32Zero | UInt32One)
    }
}

/// The flag byte after a type byte with bit 0x80: an ordinal, not a bit set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Flag {
    Resource = 1,
    ResourceName = 2,
    Panorama = 3,
    SoundEvent = 4,
    Subclass = 5,
    EntityName = 6,
    Localize = 7,
}

impl Flag {
    pub fn from_code(code: u8) -> Option<Self> {
        use Flag::*;
        Some(match code {
            1 => Resource,
            2 => ResourceName,
            3 => Panorama,
            4 => SoundEvent,
            5 => Subclass,
            6 => EntityName,
            7 => Localize,
            _ => return None,
        })
    }

    pub fn code(self) -> u8 {
        self as u8
    }

    /// The loader's check: subclass only on objects, every other flag only on strings.
    pub fn allowed_on(self, ty: WireType) -> bool {
        match self {
            Flag::Subclass => ty == WireType::Object,
            _ => ty == WireType::String,
        }
    }
}

/// One node exactly as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub ty: WireType,
    pub flag: Option<Flag>,
    pub value: Val,
}

impl Node {
    pub fn new(ty: WireType, value: Val) -> Self {
        Node { ty, flag: None, value }
    }
}

/// A node's payload. Which variant goes with which type is fixed by [`WireType`].
#[derive(Debug, Clone)]
pub enum Val {
    /// Null and the constant types: the code carries the value.
    None,
    /// The raw byte of a `Bool` node.
    Bool(u8),
    Int(i64),
    UInt(u64),
    Float(f32),
    Double(f64),
    String(String),
    Blob(Vec<u8>),
    Array(Vec<Node>),
    Typed(Typed),
    Object(Vec<(String, Node)>),
}

/// A typed array: every item shares `elem` and `flag`.
#[derive(Debug, Clone, PartialEq)]
pub struct Typed {
    pub elem: WireType,
    pub flag: Option<Flag>,
    pub items: Vec<Val>,
}

// Floats compare by bits so a decoded document equals itself.
impl PartialEq for Val {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Val::None, Val::None) => true,
            (Val::Bool(a), Val::Bool(b)) => a == b,
            (Val::Int(a), Val::Int(b)) => a == b,
            (Val::UInt(a), Val::UInt(b)) => a == b,
            (Val::Float(a), Val::Float(b)) => a.to_bits() == b.to_bits(),
            (Val::Double(a), Val::Double(b)) => a.to_bits() == b.to_bits(),
            (Val::String(a), Val::String(b)) => a == b,
            (Val::Blob(a), Val::Blob(b)) => a == b,
            (Val::Array(a), Val::Array(b)) => a == b,
            (Val::Typed(a), Val::Typed(b)) => a == b,
            (Val::Object(a), Val::Object(b)) => a == b,
            _ => false,
        }
    }
}

/// The string table in its stored order. Writing keeps these ids and appends new strings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Strings(Vec<String>);

impl Strings {
    pub fn new() -> Self {
        Strings(Vec::new())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, id: usize) -> Option<&str> {
        self.0.get(id).map(String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    pub fn as_slice(&self) -> &[String] {
        &self.0
    }
}

impl From<Vec<String>> for Strings {
    fn from(list: Vec<String>) -> Self {
        Strings(list)
    }
}

/// A decoded block with nothing folded away.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub header: Header,
    pub strings: Strings,
    pub root: Node,
}

impl Document {
    /// A document with an empty string table: writing interns strings in the saver's order.
    pub fn new(header: Header, root: Node) -> Self {
        Document { header, strings: Strings::new(), root }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_round_trips() {
        for code in 1..=27u8 {
            assert_eq!(WireType::from_code(code).map(WireType::code), Some(code));
        }
        assert_eq!(WireType::from_code(0), None);
        assert_eq!(WireType::from_code(28), None);
        for code in 1..=7u8 {
            assert_eq!(Flag::from_code(code).map(Flag::code), Some(code));
        }
        assert_eq!(Flag::from_code(0), None);
        assert_eq!(Flag::from_code(8), None);
    }

    #[test]
    fn flags_follow_the_loader() {
        assert!(Flag::Resource.allowed_on(WireType::String));
        assert!(!Flag::Resource.allowed_on(WireType::Object));
        assert!(Flag::Subclass.allowed_on(WireType::Object));
        assert!(!Flag::Subclass.allowed_on(WireType::String));
        assert!(!Flag::Localize.allowed_on(WireType::Int32));
    }

    #[test]
    fn floats_compare_by_bits() {
        assert_eq!(Val::Double(f64::NAN), Val::Double(f64::NAN));
        assert_ne!(Val::Double(0.0), Val::Double(-0.0));
        assert_ne!(Val::Int(1), Val::UInt(1));
    }
}
