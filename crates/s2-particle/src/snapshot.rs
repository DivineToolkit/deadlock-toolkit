//! Particle snapshots (`vsnap_c`): per-particle attributes that effects start from or follow. Files are read, not written.
//!
//! `DATA` names the particle count, the attributes and a string list; `SNAP` holds the attribute arrays, LZ compressed
//! or stored. [`Snapshot::attributes`] is the file as written; [`Snapshot::column`] is the columns `particles.dll` makes
//! of it, with zeros standing in for the values it leaves unset.

use std::mem::size_of;

use s2_kv3::{DecodeOptions, Document, Node, NodeRef, Val};
use s2_resource::{FourCC, Resource};

/// Largest heap a snapshot is read into by default: 64 MiB (game files need under 1 MiB).
pub const MAX_HEAP: u64 = 64 << 20;

/// Memory bounds for reading; build with [`Limits::new`] or `Limits::default()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// Counts the decoded `DATA`, the unpacked `SNAP`, the attributes, the strings and the columns.
    pub max_heap_bytes: u64,
}

impl Limits {
    pub const fn new(max_heap_bytes: u64) -> Self {
        Limits { max_heap_bytes }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Limits::new(MAX_HEAP)
    }
}

struct Budget {
    limit: u64,
    used: u64,
}

impl Budget {
    // Called before the allocation it counts.
    fn charge(&mut self, count: usize, size: usize) -> Result<()> {
        self.used = self.used.saturating_add((count as u64).saturating_mul(size as u64));
        if self.used > self.limit {
            return Err(Error::TooLarge { need: self.used, limit: self.limit });
        }
        Ok(())
    }
}

/// The attribute number of the bone indices a skinned snapshot gives.
pub const BONE_INDICES: u8 = 31;
/// The attribute number of the first three bone weights.
pub const BONE_WEIGHTS: u8 = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Float,
    Vector,
    Int,
}

// The names the engine looks for, with the attribute number and what its column holds.
const NAMES: [(&str, u8, Kind); 31] = [
    ("position", 0, Kind::Vector),
    ("lifespan", 1, Kind::Float),
    ("velocity", 2, Kind::Vector),
    ("radius", 3, Kind::Float),
    ("rotation", 4, Kind::Float),
    ("rotation_speed", 5, Kind::Float),
    ("color", 6, Kind::Vector),
    ("opacity", 7, Kind::Float),
    ("creation_time", 8, Kind::Float),
    ("sequence_number", 9, Kind::Float),
    ("trail_length", 10, Kind::Float),
    ("particle_id", 11, Kind::Int),
    ("yaw", 12, Kind::Float),
    ("sequence_number1", 13, Kind::Float),
    ("hitbox", 14, Kind::Int),
    ("hitbox_offset", 15, Kind::Vector),
    ("alpha2", 16, Kind::Float),
    ("scratch_vec", 17, Kind::Vector),
    ("scratch_float", 18, Kind::Float),
    ("pitch", 20, Kind::Float),
    ("normal", 21, Kind::Vector),
    ("glow_rgb", 22, Kind::Vector),
    ("glow_alpha", 23, Kind::Float),
    ("force_scale", 34, Kind::Float),
    ("manual_animation_frame", 38, Kind::Float),
    ("shader_extra_data_1", 39, Kind::Float),
    ("shader_extra_data_2", 40, Kind::Float),
    ("box_mins", 41, Kind::Vector),
    ("box_maxs", 42, Kind::Vector),
    ("box_angles", 43, Kind::Vector),
    ("rope_segment_id", 47, Kind::Int),
];

/// The attribute number the engine gives a snapshot attribute of this name, matched without case.
pub fn attribute_number(name: &str) -> Option<u8> {
    NAMES.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name)).map(|&(_, a, _)| a)
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Resource(#[from] s2_resource::ResourceError),
    #[error(transparent)]
    Kv3(#[from] s2_kv3::Error),
    #[error("no {0} block")]
    MissingBlock(FourCC),
    #[error("DATA {path}: {want}")]
    Field { path: String, want: &'static str },
    #[error("{0} particles: the engine takes 1 to 2147483647")]
    NoParticles(u64),
    #[error("no attribute the engine knows")]
    NoAttributes,
    #[error("SNAP: {0}")]
    Compression(&'static str),
    #[error("the snapshot needs {need} heap bytes, the limit is {limit}")]
    TooLarge { need: u64, limit: u64 },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// One particle's bones: indices into the snapshot's strings (0xFFFF none) and weights as stored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skinning {
    pub bones: [u16; 4],
    /// The engine ignores the fourth.
    pub weights: [f32; 4],
}

impl Skinning {
    /// The weights the engine skins with: the fourth is what the first three leave of 1.
    pub fn used_weights(&self) -> [f32; 4] {
        let [a, b, c, _] = self.weights;
        [a, b, c, (1.0 - a - b - c).clamp(0.0, 1.0)]
    }
}

/// The array of one attribute, by the type the file names.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Data {
    /// `int`.
    Int(Vec<i32>),
    /// `float`.
    Float(Vec<f32>),
    /// `float3` or `vector`.
    Float3(Vec<[f32; 3]>),
    /// `skinning`.
    Skinning(Vec<Skinning>),
    /// `string` or `bone`: one 32-bit value each.
    String(Vec<u32>),
}

/// One entry of `DATA.attributes`.
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    pub name: String,
    pub type_name: String,
    pub data_offset: i64,
    pub data_size: i64,
    /// `None` when the engine skips the array: an unknown type, a size that is not one element per particle, or
    /// bytes outside `SNAP`.
    pub data: Option<Data>,
}

/// One attribute as the engine holds it, one value per particle.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Column {
    Float(Vec<f32>),
    Vector(Vec<[f32; 3]>),
    Int(Vec<i32>),
    Bones(Vec<[u16; 4]>),
}

impl Column {
    fn len(&self) -> usize {
        match self {
            Column::Float(v) => v.len(),
            Column::Vector(v) => v.len(),
            Column::Int(v) => v.len(),
            Column::Bones(v) => v.len(),
        }
    }
}

/// A compiled particle snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    count: usize,
    attributes: Vec<Attribute>,
    strings: Vec<String>,
    columns: Vec<(u8, Column)>,
}

impl Snapshot {
    /// Refuses what the engine refuses in `DATA` and `SNAP`, among them no particles and no attribute it knows. The
    /// resource version is not checked: what the engine accepts there was not read.
    pub fn read(bytes: &[u8]) -> Result<Self> {
        Self::read_with(bytes, Limits::default())
    }

    pub fn read_with(bytes: &[u8], limits: Limits) -> Result<Self> {
        let res = Resource::parse(bytes)?;
        let block = |kind| res.find(kind).map(|(_, b)| b).ok_or(Error::MissingBlock(kind));
        let options = DecodeOptions { max_heap_bytes: Some(limits.max_heap_bytes), ..Default::default() };
        let doc = s2_kv3::decode_with(block(FourCC::DATA)?, options)?;
        let mut budget = Budget { limit: limits.max_heap_bytes, used: 0 };
        budget.charge(heap(&doc), 1)?;
        let data = unpack(block(FourCC::SNAP)?, &mut budget)?;
        let root = NodeRef { ty: doc.root.ty, flag: doc.root.flag, value: &doc.root.value };
        let count = member(root, "num_particles").and_then(|n| n.as_u64()).ok_or_else(|| bad("num_particles", "a count"))?;
        // The engine holds the count in a signed 32-bit integer and refuses one below 1.
        let count = i32::try_from(count).ok().filter(|&n| n > 0).and_then(|n| usize::try_from(n).ok()).ok_or(Error::NoParticles(count))?;
        let list = member(root, "attributes").filter(is_array).ok_or_else(|| bad("attributes", "an array"))?;
        let mut attributes = Vec::new();
        for (i, a) in list.items().enumerate() {
            attributes.push(attribute(a, i, count, &data, &mut budget)?);
        }
        let mut strings = Vec::new();
        if let Some(list) = member(root, "string_list") {
            let wrong = || bad("string_list", "an array of strings");
            for n in Some(list).filter(is_array).ok_or_else(wrong)?.items() {
                let Val::String(text) = n.value else { return Err(wrong()) };
                budget.charge(size_of::<String>() + text.len(), 1)?;
                strings.push(text.clone());
            }
        }
        let columns = columns(count, &attributes, &mut budget)?;
        if columns.is_empty() {
            return Err(Error::NoAttributes);
        }
        Ok(Self { count, attributes, strings, columns })
    }

    /// One that no file holds, of columns by attribute number, each with one value for every particle. Of two columns with
    /// one number the first counts. [`attributes`](Self::attributes) and `strings` stay empty: they are what a file wrote.
    pub fn from_columns(columns: Vec<(u8, Column)>) -> Result<Self> {
        let count = columns.first().ok_or(Error::NoAttributes)?.1.len();
        if count == 0 {
            return Err(Error::NoParticles(0));
        }
        if let Some((n, _)) = columns.iter().find(|(_, c)| c.len() != count) {
            return Err(bad(&format!("attribute {n}"), "one value for every particle"));
        }
        Ok(Self { count, attributes: Vec::new(), strings: Vec::new(), columns })
    }

    /// `num_particles`.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The attributes in file order.
    pub fn attributes(&self) -> &[Attribute] {
        &self.attributes
    }

    /// The first attribute of this name, matched without case, as the engine finds it.
    pub fn attribute(&self, name: &str) -> Option<&Attribute> {
        find(&self.attributes, name)
    }

    /// `string_list`: the bone names skinning entries index.
    pub fn strings(&self) -> &[String] {
        &self.strings
    }

    /// The columns the engine makes, by attribute number.
    pub fn columns(&self) -> impl Iterator<Item = (u8, &Column)> {
        self.columns.iter().map(|(n, c)| (*n, c))
    }

    /// The column of an attribute number; `None` when the snapshot does not have it. Where the engine fills nothing
    /// (a skipped array, or a type that does not fit the column), it has allocated the storage without clearing it
    /// (`particles.dll` 0x180375A60): the zeros given here are a stand-in, not the engine's values.
    pub fn column(&self, attribute: u8) -> Option<&Column> {
        self.columns.iter().find(|(n, _)| *n == attribute).map(|(_, c)| c)
    }

    // The initializers walk an index that wraps at the count.
    fn entry(&self, index: usize) -> Option<usize> {
        index.checked_rem(self.count)
    }

    /// The value at `index`, wrapped at the count; `None` without a column of this type.
    pub fn float(&self, attribute: u8, index: usize) -> Option<f32> {
        match self.column(attribute)? {
            Column::Float(v) => v.get(self.entry(index)?).copied(),
            _ => None,
        }
    }

    /// Like [`Snapshot::float`].
    pub fn vector(&self, attribute: u8, index: usize) -> Option<[f32; 3]> {
        match self.column(attribute)? {
            Column::Vector(v) => v.get(self.entry(index)?).copied(),
            _ => None,
        }
    }

    /// Like [`Snapshot::float`].
    pub fn int(&self, attribute: u8, index: usize) -> Option<i32> {
        match self.column(attribute)? {
            Column::Int(v) => v.get(self.entry(index)?).copied(),
            _ => None,
        }
    }

    /// Like [`Snapshot::float`], for [`BONE_INDICES`].
    pub fn bones(&self, index: usize) -> Option<[u16; 4]> {
        match self.column(BONE_INDICES)? {
            Column::Bones(v) => v.get(self.entry(index)?).copied(),
            _ => None,
        }
    }
}

fn bad(path: &str, want: &'static str) -> Error {
    Error::Field { path: path.to_owned(), want }
}

fn find<'a>(attributes: &'a [Attribute], name: &str) -> Option<&'a Attribute> {
    attributes.iter().find(|a| a.name.eq_ignore_ascii_case(name))
}

// About the heap a decoded document holds: nodes, values, keys and text.
fn heap(doc: &Document) -> usize {
    doc.strings.iter().map(|s| s.len() + size_of::<String>()).sum::<usize>() + node_heap(&doc.root)
}

fn node_heap(n: &Node) -> usize {
    size_of::<Node>() + val_heap(&n.value)
}

fn val_heap(v: &Val) -> usize {
    match v {
        Val::String(s) => s.len(),
        Val::Array(a) => a.iter().map(node_heap).sum(),
        Val::Object(m) => m.iter().map(|(k, n)| k.len() + size_of::<String>() + node_heap(n)).sum(),
        Val::Typed(t) => t.items.iter().map(|i| size_of::<Val>() + val_heap(i)).sum(),
        Val::Blob(b) => b.len(),
        _ => 0,
    }
}

// The first member of this name.
fn member<'a>(n: NodeRef<'a>, key: &str) -> Option<NodeRef<'a>> {
    n.members().find(|(k, _)| *k == key).map(|(_, v)| v)
}

fn is_array(n: &NodeRef<'_>) -> bool {
    matches!(n.value, Val::Array(_) | Val::Typed(_))
}

fn attribute(a: NodeRef<'_>, i: usize, count: usize, data: &[u8], budget: &mut Budget) -> Result<Attribute> {
    let path = |key| format!("attributes[{i}].{key}");
    let text = |key| match member(a, key).map(|n| n.value) {
        Some(Val::String(s)) => Ok(s.as_str()),
        _ => Err(bad(&path(key), "a string")),
    };
    let number = |key| member(a, key).and_then(|n| n.as_i64()).ok_or_else(|| bad(&path(key), "an integer"));
    let (name, type_name) = (text("name")?, text("type")?);
    let (data_offset, data_size) = (number("data_offset")?, number("data_size")?);
    budget.charge(size_of::<Attribute>() + name.len() + type_name.len(), 1)?;
    let element = match type_name {
        "int" | "float" | "string" | "bone" => Some(4),
        "float3" | "vector" => Some(12),
        "skinning" => Some(24),
        _ => None,
    };
    let bytes = element.filter(|&e| usize::try_from(data_size).ok() == count.checked_mul(e)).and_then(|_| {
        let from = usize::try_from(data_offset).ok()?;
        data.get(from..from.checked_add(usize::try_from(data_size).ok()?)?)
    });
    if let Some(b) = bytes {
        budget.charge(b.len(), 1)?;
    }
    let values = bytes.map(|b| match type_name {
        "int" => Data::Int(words(b).map(u32::cast_signed).collect()),
        "float" => Data::Float(words(b).map(f32::from_bits).collect()),
        "float3" | "vector" => Data::Float3(b.as_chunks::<12>().0.iter().map(|c| three(words(c))).collect()),
        "skinning" => Data::Skinning(b.as_chunks::<24>().0.iter().map(skinning).collect()),
        _ => Data::String(words(b).collect()),
    });
    Ok(Attribute { name: name.to_owned(), type_name: type_name.to_owned(), data_offset, data_size, data: values })
}

fn words(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
    b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c))
}

fn three(mut w: impl Iterator<Item = u32>) -> [f32; 3] {
    std::array::from_fn(|_| f32::from_bits(w.next().unwrap_or(0)))
}

fn skinning(c: &[u8; 24]) -> Skinning {
    let bones = std::array::from_fn(|k| u16::from_le_bytes([c[2 * k], c[2 * k + 1]]));
    let mut w = words(&c[8..]);
    Skinning { bones, weights: std::array::from_fn(|_| f32::from_bits(w.next().unwrap_or(0))) }
}

fn columns(count: usize, attributes: &[Attribute], budget: &mut Budget) -> Result<Vec<(u8, Column)>> {
    let mut out = Vec::new();
    for &(name, number, kind) in &NAMES {
        let Some(a) = find(attributes, name) else { continue };
        budget.charge(
            count,
            match kind {
                Kind::Float | Kind::Int => 4,
                Kind::Vector => size_of::<[f32; 3]>(),
            },
        )?;
        let column = match kind {
            Kind::Float => Column::Float(match &a.data {
                Some(Data::Float(v)) => v.clone(),
                Some(Data::Int(v)) => v.iter().map(|&x| x as f32).collect(),
                _ => vec![0.0; count],
            }),
            Kind::Int => Column::Int(match &a.data {
                Some(Data::Int(v)) => v.clone(),
                Some(Data::Float(v)) => v.iter().map(|&x| truncate(x)).collect(),
                _ => vec![0; count],
            }),
            Kind::Vector => Column::Vector(match &a.data {
                Some(Data::Float3(v)) => v.clone(),
                _ => vec![[0.0; 3]; count],
            }),
        };
        out.push((number, column));
    }
    let skinned = find(attributes, "skinning");
    let Some(source) = skinned.or_else(|| find(attributes, "hitbox")) else { return Ok(out) };
    budget.charge(count, size_of::<[u16; 4]>() + size_of::<[f32; 3]>())?;
    let (bones, weights) = match &source.data {
        Some(Data::Skinning(v)) if skinned.is_some() => {
            (v.iter().map(|s| s.bones).collect(), v.iter().map(|s| [s.weights[0], s.weights[1], s.weights[2]]).collect())
        }
        // A `hitbox` array without `skinning` is one bone each.
        Some(Data::String(v)) if skinned.is_none() => (v.iter().map(|&x| [x as u16, u16::MAX, u16::MAX, u16::MAX]).collect(), vec![[1.0, 0.0, 0.0]; v.len()]),
        _ => (vec![[0; 4]; count], vec![[0.0; 3]; count]),
    };
    out.push((BONE_INDICES, Column::Bones(bones)));
    out.push((BONE_WEIGHTS, Column::Vector(weights)));
    out.sort_by_key(|c| c.0);
    Ok(out)
}

// As `cvttss2si`: out of range and NaN give the smallest integer.
fn truncate(x: f32) -> i32 {
    if (-2_147_483_648.0..2_147_483_648.0).contains(&x) {
        x as i32
    } else {
        i32::MIN
    }
}

// The `SNAP` block: a size word, then the bytes, stored (top bit) or compressed.
fn unpack(block: &[u8], budget: &mut Budget) -> Result<Vec<u8>> {
    let short = Error::Compression("the block ends early");
    let Some((head, rest)) = block.split_first_chunk::<4>() else { return Err(short) };
    let head = u32::from_le_bytes(*head);
    let size = (head & 0x7FFF_FFFF) as usize;
    if size == 0 {
        return Err(Error::Compression("no data"));
    }
    budget.charge(size, 1)?;
    if head >> 31 == 1 {
        return rest.get(..size).map(<[u8]>::to_vec).ok_or(short);
    }
    let mut at = rest.iter().copied();
    let mut next = || at.next().ok_or(Error::Compression("the block ends early"));
    // A match of two bytes gives at most 18.
    let mut out = Vec::with_capacity(size.min(block.len().saturating_mul(9)));
    let (mut flags, mut left) = (0u16, 0);
    while out.len() < size {
        if left == 0 {
            flags = u16::from_le_bytes([next()?, next()?]);
            left = 16;
        }
        if flags & 1 == 0 {
            out.push(next()?);
        } else {
            let v = u16::from_le_bytes([next()?, next()?]);
            let (distance, length) = (usize::from(v >> 4) + 1, usize::from(v & 15) + 3);
            let from = out.len().checked_sub(distance).ok_or(Error::Compression("a match starts before the data"))?;
            if out.len() + length > size {
                return Err(Error::Compression("a match ends past the size"));
            }
            for k in from..from + length {
                out.push(out[k]);
            }
        }
        flags >>= 1;
        left -= 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use s2_kv3::{Compression, Document, Guid, Header, Node, Value, Version};
    use s2_resource::ResourceBuf;

    fn obj(m: Vec<(&str, Value)>) -> Value {
        Value::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    fn s(t: &str) -> Value {
        Value::String(t.to_owned())
    }

    fn file(count: u64, attributes: &[(&str, &str, i64, i64)], strings: &[&str], snap: &[u8]) -> Vec<u8> {
        let list = attributes
            .iter()
            .map(|&(n, t, o, l)| obj(vec![("name", s(n)), ("type", s(t)), ("data_offset", Value::Int(o)), ("data_size", Value::Int(l))]))
            .collect();
        let root = obj(vec![
            ("num_particles", Value::UInt(count)),
            ("attributes", Value::Array(list)),
            ("string_list", Value::Array(strings.iter().map(|x| s(x)).collect())),
        ]);
        let header = Header { version: Version::V4, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
        let data = Document::new(header, Node::from_value(&root, Version::V4).unwrap()).encode().unwrap();
        let mut res = ResourceBuf::new(1);
        res.push(FourCC::DATA, data).unwrap();
        res.push(FourCC::SNAP, snap).unwrap();
        res.encode()
    }

    fn stored(body: &[u8]) -> Vec<u8> {
        let mut b = (body.len() as u32 | 0x8000_0000).to_le_bytes().to_vec();
        b.extend_from_slice(body);
        b
    }

    fn floats(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    fn reads_attributes_and_columns() {
        let mut body = floats(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        body.extend(floats(&[7.5, -2.5]));
        for bone in [0u16, 1] {
            body.extend([bone, u16::MAX, u16::MAX, u16::MAX].iter().flat_map(|x| x.to_le_bytes()));
            body.extend(floats(&[0.5, 0.25, 0.0, 9.0]));
        }
        let attributes = [("Position", "float3", 0, 24), ("radius", "float", 24, 8), ("skinning", "skinning", 32, 48), ("made_up", "float", 24, 8)];
        let snap = Snapshot::read(&file(2, &attributes, &["root", "head"], &stored(&body))).unwrap();
        assert_eq!((snap.count(), snap.strings().len(), snap.attributes().len()), (2, 2, 4));
        assert_eq!((snap.vector(0, 1), snap.vector(0, 2)), (Some([4.0, 5.0, 6.0]), Some([1.0, 2.0, 3.0])));
        assert_eq!((snap.float(3, 3), snap.int(3, 0), snap.float(7, 0)), (Some(-2.5), None, None));
        assert_eq!((snap.bones(1), snap.vector(BONE_WEIGHTS, 0)), (Some([1, u16::MAX, u16::MAX, u16::MAX]), Some([0.5, 0.25, 0.0])));
        assert_eq!(snap.columns().map(|c| c.0).collect::<Vec<_>>(), [0, 3, BONE_INDICES, BONE_WEIGHTS]);
        let Some(Data::Skinning(s)) = &snap.attribute("SKINNING").unwrap().data else { panic!("skinning") };
        assert_eq!(s[0].used_weights(), [0.5, 0.25, 0.0, 0.25]);
    }

    #[test]
    fn hitbox_strings_become_bones_and_columns_convert() {
        let mut body: Vec<u8> = [2u32, 1].iter().flat_map(|x| x.to_le_bytes()).collect();
        body.extend([3i32, -4].iter().flat_map(|x| x.to_le_bytes()));
        let attributes = [("hitbox", "string", 0, 8), ("radius", "int", 8, 8), ("yaw", "float", 0, 4), ("normal", "float", 0, 8)];
        let snap = Snapshot::read(&file(2, &attributes, &[], &stored(&body))).unwrap();
        assert_eq!((snap.bones(0), snap.vector(BONE_WEIGHTS, 1)), (Some([2, u16::MAX, u16::MAX, u16::MAX]), Some([1.0, 0.0, 0.0])));
        assert_eq!((snap.int(14, 0), snap.float(3, 1)), (Some(0), Some(-4.0)));
        // A wrong size leaves no data, a wrong type a column of zeros.
        assert_eq!((snap.attribute("yaw").unwrap().data.clone(), snap.float(12, 0)), (None, Some(0.0)));
        assert_eq!(snap.vector(21, 0), Some([0.0; 3]));
    }

    // Every column the engine has, each of a type it skips: all zeros, from a file of a few hundred bytes.
    #[test]
    fn columns_of_skipped_arrays_count_against_the_limit() {
        let mut names: Vec<&str> = NAMES.iter().map(|n| n.0).collect();
        names.push("skinning");
        let attributes: Vec<_> = names.iter().map(|&n| (n, "x", 0, 0)).collect();
        let bytes = file(1 << 20, &attributes, &[], &stored(&[0; 4]));
        assert!(bytes.len() < 4096);
        assert!(matches!(Snapshot::read(&bytes), Err(Error::TooLarge { .. })));
    }

    fn unpacked(block: &[u8]) -> Result<Vec<u8>> {
        unpack(block, &mut Budget { limit: MAX_HEAP, used: 0 })
    }

    fn over(bytes: &[u8], limit: u64) -> bool {
        assert!(Snapshot::read(bytes).is_ok());
        matches!(Snapshot::read_with(bytes, Limits::new(limit)), Err(Error::TooLarge { .. }))
    }

    #[test]
    fn the_unpacked_bytes_count_against_the_limit() {
        let bytes = file(1, &[("position", "float3", 0, 12)], &[], &stored(&[0; 200_000]));
        assert!(over(&bytes, 100_000));
    }

    #[test]
    fn every_copy_of_an_array_counts_against_the_limit() {
        let mut attributes = vec![("made_up", "float", 0, 4000); 200];
        attributes.push(("position", "x", 0, 0));
        assert!(over(&file(1000, &attributes, &[], &stored(&[0; 4000])), 400_000));
    }

    #[test]
    fn a_column_counts_against_the_limit() {
        let bytes = file(100_000, &[("position", "x", 0, 0)], &[], &stored(&[0; 4]));
        assert!(over(&bytes, 500_000));
    }

    #[test]
    fn bone_columns_count_against_the_limit() {
        let bytes = file(100_000, &[("skinning", "x", 0, 0)], &[], &stored(&[0; 4]));
        assert!(over(&bytes, 1_000_000));
    }

    #[test]
    fn data_is_decoded_within_the_limit() {
        let bytes = file(1, &[("position", "x", 0, 0)], &[], &stored(&[0; 4]));
        assert!(Snapshot::read_with(&bytes, Limits::new(64)).is_err());
    }

    #[test]
    fn what_the_engine_refuses_is_refused() {
        let none = file(0, &[("position", "float3", 0, 0)], &[], &stored(&[0; 4]));
        assert!(matches!(Snapshot::read(&none), Err(Error::NoParticles(0))));
        let negative = file(1 << 31, &[("position", "float3", 0, 0)], &[], &stored(&[0; 4]));
        assert!(matches!(Snapshot::read(&negative), Err(Error::NoParticles(_))));
        let unknown = file(1, &[("made_up", "float", 0, 4)], &[], &stored(&[0; 4]));
        assert!(matches!(Snapshot::read(&unknown), Err(Error::NoAttributes)));
        // Bone columns are attributes too.
        let bones = file(1, &[("skinning", "x", 0, 0)], &[], &stored(&[0; 4]));
        assert!(Snapshot::read(&bones).is_ok());
    }

    #[test]
    fn every_name_has_the_engines_number() {
        let names = [
            "position",
            "lifespan",
            "velocity",
            "radius",
            "rotation",
            "rotation_speed",
            "color",
            "opacity",
            "creation_time",
            "sequence_number",
            "trail_length",
            "particle_id",
            "yaw",
            "sequence_number1",
            "hitbox",
            "hitbox_offset",
            "alpha2",
            "scratch_vec",
            "scratch_float",
            "pitch",
            "normal",
            "glow_rgb",
            "glow_alpha",
            "force_scale",
            "manual_animation_frame",
            "shader_extra_data_1",
            "shader_extra_data_2",
            "box_mins",
            "box_maxs",
            "box_angles",
            "rope_segment_id",
        ];
        let numbers = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 21, 22, 23, 34, 38, 39, 40, 41, 42, 43, 47];
        for (name, number) in names.into_iter().zip(numbers) {
            assert_eq!(attribute_number(name), Some(number), "{name}");
            assert_eq!(attribute_number(&name.to_ascii_uppercase()), Some(number), "{name}");
        }
        assert_eq!((attribute_number("skinning"), attribute_number("")), (None, None));
    }

    #[test]
    fn a_float_that_fits_no_integer_reads_as_the_smallest() {
        let values = [f32::NAN, 3e9, -3e9, -2.7];
        let bytes = file(4, &[("particle_id", "float", 0, 16)], &[], &stored(&floats(&values)));
        let snap = Snapshot::read(&bytes).unwrap();
        assert_eq!(snap.column(11), Some(&Column::Int(vec![i32::MIN, i32::MIN, i32::MIN, -2])));
    }

    #[test]
    fn a_block_of_no_bytes_is_refused() {
        for block in [[0, 0, 0, 0], [0, 0, 0, 0x80]] {
            assert!(matches!(unpacked(&block), Err(Error::Compression(_))), "{block:?}");
        }
    }

    #[test]
    fn a_new_flag_word_follows_every_sixteen_items() {
        // Sixteen literals under one word, then a match of 3 at distance 16 under the next.
        let mut block = vec![19, 0, 0, 0, 0, 0];
        block.extend(*b"abcdefghijklmnop");
        block.extend([1, 0, 0xF0, 0x00]);
        assert_eq!(unpacked(&block).unwrap(), b"abcdefghijklmnopabc");
    }

    #[test]
    fn unpacks_literals_and_overlapping_matches() {
        // Flags: two literals, then a match of 6 at distance 2.
        let block = [8, 0, 0, 0, 0b100, 0, b'a', b'b', 0x13, 0x00];
        assert_eq!(unpacked(&block).unwrap(), b"abababab");
        assert!(matches!(unpacked(&[8, 0, 0, 0, 1, 0, 0x10, 0]), Err(Error::Compression(_))));
        assert!(matches!(unpacked(&[2, 0, 0, 0, 0b10, 0, b'a', 0x00, 0x00]), Err(Error::Compression(_))));
        assert!(matches!(unpacked(&[8, 0, 0, 0, 0, 0, b'a']), Err(Error::Compression(_))));
        assert!(matches!(unpacked(&[4, 0, 0, 0x80, 1]), Err(Error::Compression(_))));
    }
}
