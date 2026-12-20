//! Sound event files (`vsndevts_c`): one table of fields per event name in the `DATA` block.

use std::collections::HashMap;

use s2_kv3::{DecodeOptions, Document, Node, NodeRef, Number, Path, Val, Value, WireType};
use s2_resource::{FourCC, Resource, ResourceBuf};

use crate::{Error, Limits, Result, Sound};

/// The only resource version the event loader reads.
pub const EVENTS_VERSION: u16 = 1;

/// A flag the compiler leaves at the root; the loader skips it.
pub const AUTO_DURATION_FLAG: &str = "_auto_calc_vnsd_duration_";

/// Seed of the event name hash.
pub const EVENT_HASH_SEED: u32 = 0x5352_4332;

/// MurmurHash2 (32-bit) of `bytes` with `seed`, as the engine hashes names.
pub fn murmur2(bytes: &[u8], seed: u32) -> u32 {
    const M: u32 = 0x5bd1_e995;
    let mut h = seed ^ bytes.len() as u32;
    let (blocks, tail) = bytes.as_chunks::<4>();
    for b in blocks {
        let mut k = u32::from_le_bytes(*b).wrapping_mul(M);
        k ^= k >> 24;
        h = h.wrapping_mul(M) ^ k.wrapping_mul(M);
    }
    match *tail {
        [a, b, c] => h = (h ^ (u32::from(c) << 16) ^ (u32::from(b) << 8) ^ u32::from(a)).wrapping_mul(M),
        [a, b] => h = (h ^ (u32::from(b) << 8) ^ u32::from(a)).wrapping_mul(M),
        [a] => h = (h ^ u32::from(a)).wrapping_mul(M),
        _ => {}
    }
    h = (h ^ (h >> 13)).wrapping_mul(M);
    h ^ (h >> 15)
}

/// The hash the engine stores and looks an event up by: MurmurHash2 of the ASCII-lowercased name.
pub fn event_hash(name: &str) -> u32 {
    murmur2(name.to_ascii_lowercase().as_bytes(), EVENT_HASH_SEED)
}

/// The compiler's duration for an event with no sound longer than 0: `len(line_text) * 0.05 + 0.5`, as f32.
pub fn text_duration(line_text: &str) -> f64 {
    f64::from(line_text.len() as f32 * 0.05 + 0.5)
}

/// One event: its name and fields.
#[derive(Debug, Clone, Copy)]
pub struct Event<'a> {
    pub name: &'a str,
    pub fields: NodeRef<'a>,
}

impl<'a> Event<'a> {
    pub fn field(&self, key: &str) -> Option<NodeRef<'a>> {
        self.fields.members().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    fn text(&self, key: &str) -> Option<&'a str> {
        self.field(key).and_then(|n| match n.value {
            Val::String(s) => Some(s.as_str()),
            _ => None,
        })
    }

    /// The template event it inherits from.
    pub fn base(&self) -> Option<&'a str> {
        self.text("base")
    }

    /// The operator stack it runs on.
    pub fn stack(&self) -> Option<&'a str> {
        self.text("type")
    }

    /// `vsnd_files`: one string or an array, uncompiled paths (`sounds/x.vsnd`).
    pub fn vsnd_files(&self) -> Vec<&'a str> {
        let Some(n) = self.field("vsnd_files") else { return Vec::new() };
        match n.value {
            Val::String(s) => vec![s.as_str()],
            _ => n
                .items()
                .filter_map(|i| match i.value {
                    Val::String(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect(),
        }
    }

    pub fn vsnd_duration(&self) -> Option<f64> {
        self.field("vsnd_duration").and_then(|n| n.as_f64())
    }

    pub fn volume(&self) -> Option<f64> {
        self.field("volume").and_then(|n| n.as_f64())
    }

    pub fn pitch(&self) -> Option<f64> {
        self.field("pitch").and_then(|n| n.as_f64())
    }

    pub fn hash(&self) -> u32 {
        event_hash(self.name)
    }
}

/// Two different event names with one hash, from different (or the same) files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collision {
    pub name: String,
    pub file: String,
    pub other: String,
    pub other_file: String,
}

/// The event names of the files loaded together, by hash: the engine refuses a name whose hash another name has.
#[derive(Debug, Clone, Default)]
pub struct EventIndex {
    by_hash: HashMap<u32, (String, String)>,
}

impl EventIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds every event of `events`, called `file`; returns the collisions found (a name seen before under the same
    /// spelling is not one).
    pub fn add(&mut self, file: &str, events: &SoundEvents) -> Vec<Collision> {
        let mut found = Vec::new();
        for e in events.events() {
            match self.by_hash.get(&e.hash()) {
                Some((other, other_file)) if other != e.name => {
                    found.push(Collision { name: e.name.to_owned(), file: file.to_owned(), other: other.clone(), other_file: other_file.clone() });
                }
                Some(_) => {}
                None => {
                    self.by_hash.insert(e.hash(), (e.name.to_owned(), file.to_owned()));
                }
            }
        }
        found
    }

    /// The indexed name that has `name`'s hash under another spelling.
    pub fn clash(&self, name: &str) -> Option<&str> {
        self.by_hash.get(&event_hash(name)).map(|(n, _)| n.as_str()).filter(|n| *n != name)
    }

    /// Distinct hashes held.
    pub fn len(&self) -> usize {
        self.by_hash.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_hash.is_empty()
    }
}

/// A sound event file, written back byte for byte; edits keep `RED2`'s list of event names in step.
#[derive(Debug, Clone)]
pub struct SoundEvents {
    buf: ResourceBuf,
    data_index: usize,
    data: Document,
    data_parsed: Document,
    red2_index: Option<usize>,
    red2: Option<Document>,
    red2_parsed: Option<Document>,
}

fn subasset_path() -> Path {
    Path::root().key("m_SubassetDefinitions").key("soundevent")
}

impl SoundEvents {
    pub fn parse(bytes: &[u8]) -> Result<SoundEvents> {
        Self::parse_with(bytes, Limits::default())
    }

    pub fn parse_with(bytes: &[u8], limits: Limits) -> Result<SoundEvents> {
        let res = Resource::parse(bytes)?;
        if res.version() != EVENTS_VERSION {
            return Err(Error::Version(res.version()));
        }
        let options = DecodeOptions { max_heap_bytes: Some(limits.max_kv3_heap), ..Default::default() };
        let (data_index, data) = res.find(FourCC::DATA).ok_or(Error::MissingBlock(FourCC::DATA))?;
        let data = s2_kv3::decode_with(data, options)?;
        if !matches!(data.root.value, Val::Object(_) | Val::None) {
            return Err(Error::NotTable("DATA"));
        }
        let (red2_index, red2) = match res.find(FourCC::RED2) {
            Some((i, b)) => (Some(i), Some(s2_kv3::decode_with(b, options)?)),
            None => (None, None),
        };
        Ok(SoundEvents { buf: res.to_buf(), data_index, data_parsed: data.clone(), data, red2_index, red2_parsed: red2.clone(), red2 })
    }

    pub fn data(&self) -> &Document {
        &self.data
    }

    /// Every event in stored order; non-table root members (the duration flag) are not events.
    pub fn events(&self) -> impl Iterator<Item = Event<'_>> + '_ {
        let members: &[(String, Node)] = match &self.data.root.value {
            Val::Object(m) => m,
            _ => &[],
        };
        members
            .iter()
            .filter(|(_, n)| n.ty == WireType::Object)
            .map(|(k, n)| Event { name: k.as_str(), fields: NodeRef { ty: n.ty, flag: n.flag, value: &n.value } })
    }

    pub fn get(&self, name: &str) -> Option<Event<'_>> {
        self.events().find(|e| e.name == name)
    }

    /// `RED2`'s list of event names, when the file has one.
    pub fn subassets(&self) -> Option<Vec<&str>> {
        let n = self.red2.as_ref()?.get(&subasset_path())?;
        Some(
            n.items()
                .filter_map(|i| match i.value {
                    Val::String(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect(),
        )
    }

    // A file without events has a null root; only an insert makes it a table.
    fn members_mut(&mut self, create: bool) -> Result<&mut Vec<(String, Node)>> {
        if create && !matches!(self.data.root.value, Val::Object(_)) {
            self.data.root = Node::new(WireType::Object, Val::Object(Vec::new()));
        }
        match &mut self.data.root.value {
            Val::Object(m) => Ok(m),
            _ => Err(Error::NotTable("DATA")),
        }
    }

    fn event_mut(&mut self, name: &str) -> Result<&mut Vec<(String, Node)>> {
        let members = self.members_mut(false).map_err(|_| Error::NoEvent(name.to_owned()))?;
        let node = members.iter_mut().find(|(k, n)| k == name && n.ty == WireType::Object).map(|(_, n)| n);
        match node.map(|n| &mut n.value) {
            Some(Val::Object(m)) => Ok(m),
            _ => Err(Error::NoEvent(name.to_owned())),
        }
    }

    /// Sets one field of an event; a new field goes at the end in the saver's layout, a number into a number
    /// keeps its stored width (as [`Document::set_number`] does), anything else is replaced in the saver's layout.
    pub fn set_field(&mut self, name: &str, key: &str, value: &Value) -> Result<()> {
        let number = match *value {
            Value::Int(i) => Some(Number::Int(i)),
            Value::UInt(u) => Some(Number::UInt(u)),
            Value::Double(d) => Some(Number::Double(d)),
            _ => None,
        };
        let old = self.get(name).ok_or_else(|| Error::NoEvent(name.to_owned()))?.field(key).map(|n| n.ty);
        if let (Some(n), Some(ty)) = (number, old) {
            if is_number(ty) {
                self.data.set_number(&Path::root().key(name).key(key), n)?;
                return Ok(());
            }
        }
        let node = Node::from_value(value, self.data.header.version)?;
        let fields = self.event_mut(name)?;
        match fields.iter_mut().find(|(k, _)| k == key) {
            Some((_, old)) => *old = node,
            None => fields.push((key.to_owned(), node)),
        }
        Ok(())
    }

    /// Removes a field; `false` when the event did not have it.
    pub fn remove_field(&mut self, name: &str, key: &str) -> Result<bool> {
        let fields = self.event_mut(name)?;
        let before = fields.len();
        fields.retain(|(k, _)| k != key);
        Ok(fields.len() != before)
    }

    /// `vsnd_files`, kept a single string when it was one and one file is given.
    pub fn set_vsnd_files(&mut self, name: &str, files: &[&str]) -> Result<()> {
        let was_string = matches!(self.get(name).and_then(|e| e.field("vsnd_files")).map(|n| n.ty), Some(WireType::String));
        let value = match files {
            [one] if was_string => Value::String((*one).to_owned()),
            _ => Value::Array(files.iter().map(|f| Value::String((*f).to_owned())).collect()),
        };
        self.set_field(name, "vsnd_files", &value)
    }

    /// `vsnd_duration`, rounded to f32 as the compiler stores it.
    pub fn set_vsnd_duration(&mut self, name: &str, seconds: f64) -> Result<()> {
        self.set_field(name, "vsnd_duration", &Value::Double(f64::from(seconds as f32)))
    }

    /// Whether the compiler computes durations for this file: the root flag [`AUTO_DURATION_FLAG`], which counts
    /// as set when absent.
    pub fn auto_duration(&self) -> bool {
        self.data.get(&Path::root().key(AUTO_DURATION_FLAG)).and_then(|n| n.as_bool()).unwrap_or(true)
    }

    /// Sets `vsnd_duration` as the compiler does: the longest of the event's sounds. The compiler measures
    /// each source file (WAV: frames / rate), so for a sound compiled from a 44.1 kHz source this equals its
    /// `m_flDuration`; a sound replaced through this crate is its own source. `sounds` are the compiled files
    /// the event names. With no sound longer than 0 the compiler falls back to [`text_duration`] of `line_text`.
    /// Returns the value written, or `None` when the compiler would write nothing: the file's flag is off
    /// ([`SoundEvents::auto_duration`]), or the fallback has no `line_text`. [`SoundEvents::set_vsnd_duration`]
    /// writes a value regardless.
    pub fn update_duration(&mut self, name: &str, sounds: &[&Sound]) -> Result<Option<f64>> {
        let mut longest: Option<f64> = None;
        for s in sounds {
            let d = s.info()?.duration;
            longest = Some(longest.map_or(d, |l| l.max(d)));
        }
        let d = longest.ok_or_else(|| Error::Events(format!("no sounds given for {name:?}")))?;
        if !self.auto_duration() {
            return Ok(None);
        }
        let d = if d > 0.0 {
            f64::from(d as f32)
        } else {
            match self.get(name).and_then(|e| e.text("line_text")) {
                Some(text) if !text.is_empty() => text_duration(text),
                _ => return Ok(None),
            }
        };
        self.set_vsnd_duration(name, d)?;
        Ok(Some(d))
    }

    /// Adds an event at the end, with `fields` (a table) in the saver's layout, and lists it in `RED2`.
    /// A name already in the file, or with the hash of another name in it, is refused as the engine refuses it.
    pub fn insert(&mut self, name: &str, fields: &Value) -> Result<()> {
        if !matches!(fields, Value::Object(_)) {
            return Err(Error::Events(format!("the fields of {name:?} are not a table")));
        }
        let h = event_hash(name);
        if let Some(other) = self.events().find(|e| e.name == name || e.hash() == h) {
            return Err(if other.name == name {
                Error::EventExists(name.to_owned())
            } else {
                Error::HashCollision { name: name.to_owned(), other: other.name.to_owned() }
            });
        }
        let node = Node::from_value(fields, self.data.header.version)?;
        self.members_mut(true)?.push((name.to_owned(), node));
        if let Some(red2) = &mut self.red2 {
            if red2.get(&subasset_path()).is_some() {
                red2.push(&subasset_path(), Node::new(WireType::String, Val::String(name.to_owned())))?;
            }
        }
        Ok(())
    }

    /// As [`SoundEvents::insert`], and refuses a name whose hash another name in `index` (the files loaded together)
    /// already has. The same name in another file is allowed: the engine takes the later definition.
    pub fn insert_among(&mut self, name: &str, fields: &Value, index: &EventIndex) -> Result<()> {
        if let Some(other) = index.clash(name) {
            return Err(Error::HashCollision { name: name.to_owned(), other: other.to_owned() });
        }
        self.insert(name, fields)
    }

    /// Removes an event and its `RED2` entry.
    pub fn remove(&mut self, name: &str) -> Result<()> {
        let members = self.members_mut(false).map_err(|_| Error::NoEvent(name.to_owned()))?;
        let at = members.iter().position(|(k, n)| k == name && n.ty == WireType::Object).ok_or_else(|| Error::NoEvent(name.to_owned()))?;
        members.remove(at);
        if let Some(red2) = &mut self.red2 {
            let p = subasset_path();
            let index = red2.get(&p).and_then(|n| n.items().position(|i| matches!(i.value, Val::String(s) if s == name)));
            if let Some(i) = index {
                red2.remove(&p, i)?;
                red2.normalize();
            }
        }
        Ok(())
    }

    /// The file: the parsed bytes of each block that did not change.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut buf = self.buf.clone();
        if self.data != self.data_parsed {
            buf.replace(self.data_index, self.data.encode()?)?;
        }
        if let (Some(i), Some(red2)) = (self.red2_index, &self.red2) {
            if self.red2 != self.red2_parsed {
                buf.replace(i, red2.encode()?)?;
            }
        }
        Ok(buf.encode())
    }
}

fn is_number(ty: WireType) -> bool {
    use WireType as T;
    matches!(
        ty,
        T::Int8
            | T::Int16
            | T::Int32
            | T::Int64
            | T::UInt8
            | T::UInt16
            | T::UInt32
            | T::UInt64
            | T::Float
            | T::Double
            | T::Int64Zero
            | T::Int64One
            | T::UInt32Zero
            | T::UInt32One
            | T::DoubleZero
            | T::DoubleOne
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{kv3, obj, pcm16_file};

    fn file(events: Value, names: Option<&[&str]>) -> Vec<u8> {
        let defs = match names {
            Some(n) => obj(vec![("soundevent", Value::Array(n.iter().map(|s| Value::String((*s).into())).collect()))]),
            None => Value::Null,
        };
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::RED2, kv3(&obj(vec![("m_SubassetDefinitions", defs)]))).unwrap();
        buf.push(FourCC::DATA, kv3(&events)).unwrap();
        buf.encode()
    }

    fn sample() -> Vec<u8> {
        let ev = obj(vec![
            (
                "UI.Click",
                obj(vec![
                    ("base", Value::String("Base.UI".into())),
                    ("vsnd_files", Value::String("sounds/ui/click.vsnd".into())),
                    ("vsnd_duration", Value::Double(0.25)),
                    ("volume", Value::Double(0.5)),
                ]),
            ),
            (AUTO_DURATION_FLAG, Value::Bool(true)),
            (
                "UI.Two",
                obj(vec![("vsnd_files", Value::Array(vec![Value::String("a.vsnd".into()), Value::String("b.vsnd".into())])), ("pitch", Value::Double(1.5))]),
            ),
        ]);
        file(ev, Some(&["UI.Click", "UI.Two"]))
    }

    #[test]
    fn hash_is_murmur2_of_the_lowercased_name() {
        assert_eq!(murmur2(b"", 0), 0);
        assert_eq!(event_hash("UI.Click"), event_hash("ui.click"));
        assert_ne!(event_hash("ui.click"), event_hash("ui.clack"));
        // Every tail length goes through its own branch.
        let hs: Vec<u32> = ["abcd", "abcde", "abcdef", "abcdefg"].iter().map(|s| murmur2(s.as_bytes(), EVENT_HASH_SEED)).collect();
        assert!(hs.windows(2).all(|w| w[0] != w[1]));
    }

    #[test]
    fn hash_known_answers() {
        // Computed apart from this crate; the seed, the length mix, the lowercasing and every tail length matter.
        for (name, want) in [
            ("UI.Click", 0x2310_a9db),
            ("ui.click", 0x2310_a9db),
            ("a", 0x1e64_18e4),
            ("ab", 0x9285_f738),
            ("abc", 0x09f1_6337),
            ("abcd", 0x6605_2e4d),
            ("abcdef", 0xfa70_ca9d),
            ("abcdefg", 0x4b36_bb7e),
            // Names from the game's event files.
            ("Pocket.Wpn.Reload.Start", 0x230f_01d1),
            ("Generated.Vampirebat.Hero.Reveal.VO", 0x0006_986d),
            ("astro_ping_necro_almost_respawn_ping_2d", 0x7600_0004),
            ("Base.UI", 0x88ce_94ff),
            ("Player.Death", 0x02c4_36fe),
        ] {
            assert_eq!(event_hash(name), want, "{name}");
        }
        assert_eq!(murmur2(b"abc", 0), 0x1357_7c9b);
    }

    #[test]
    fn reads_events_and_their_fields() {
        let f = sample();
        let e = SoundEvents::parse(&f).unwrap();
        assert_eq!(e.to_bytes().unwrap(), f);
        let names: Vec<&str> = e.events().map(|e| e.name).collect();
        assert_eq!(names, ["UI.Click", "UI.Two"]);
        let c = e.get("UI.Click").unwrap();
        assert_eq!(
            (c.base(), c.vsnd_files(), c.vsnd_duration(), c.volume(), c.pitch()),
            (Some("Base.UI"), vec!["sounds/ui/click.vsnd"], Some(0.25), Some(0.5), None)
        );
        assert_eq!(e.get("UI.Two").unwrap().vsnd_files(), ["a.vsnd", "b.vsnd"]);
        assert_eq!(e.subassets().unwrap(), ["UI.Click", "UI.Two"]);
    }

    #[test]
    fn edits_write_back_and_a_no_op_is_identical() {
        let f = sample();
        let mut e = SoundEvents::parse(&f).unwrap();
        e.set_vsnd_duration("UI.Click", 0.25).unwrap();
        assert_eq!(e.to_bytes().unwrap(), f);
        e.set_vsnd_files("UI.Click", &["sounds/ui/new.vsnd"]).unwrap();
        e.set_vsnd_duration("UI.Click", 1.1).unwrap();
        e.set_field("UI.Two", "volume", &Value::Double(0.7)).unwrap();
        let again = SoundEvents::parse(&e.to_bytes().unwrap()).unwrap();
        let c = again.get("UI.Click").unwrap();
        assert_eq!((c.vsnd_files(), c.vsnd_duration()), (vec!["sounds/ui/new.vsnd"], Some(f64::from(1.1f32))));
        assert_eq!(c.field("vsnd_files").unwrap().ty, WireType::String);
        assert_eq!(again.get("UI.Two").unwrap().volume(), Some(0.7));
        assert!(e.set_field("Nope", "volume", &Value::Double(1.0)).is_err());
    }

    #[test]
    fn insert_and_remove_keep_red2_in_step() {
        let mut e = SoundEvents::parse(&sample()).unwrap();
        e.insert("UI.New", &obj(vec![("vsnd_files", Value::String("x.vsnd".into()))])).unwrap();
        assert!(matches!(e.insert("UI.New", &obj(vec![])), Err(Error::EventExists(_))));
        assert!(matches!(e.insert("ui.new", &obj(vec![])), Err(Error::HashCollision { .. })));
        assert!(e.insert("Bad", &Value::Int(1)).is_err());
        e.remove("UI.Click").unwrap();
        assert!(matches!(e.remove("UI.Click"), Err(Error::NoEvent(_))));
        let again = SoundEvents::parse(&e.to_bytes().unwrap()).unwrap();
        assert_eq!(again.events().map(|e| e.name).collect::<Vec<_>>(), ["UI.Two", "UI.New"]);
        assert_eq!(again.subassets().unwrap(), ["UI.Two", "UI.New"]);
        assert_eq!(again.data().get(&Path::root().key(AUTO_DURATION_FLAG)).and_then(|n| n.as_bool()), Some(true));
    }

    #[test]
    fn a_file_without_events_or_list() {
        let f = file(Value::Null, None);
        let mut e = SoundEvents::parse(&f).unwrap();
        assert_eq!((e.events().count(), e.subassets()), (0, None));
        assert!(e.remove("x").is_err());
        assert_eq!(e.to_bytes().unwrap(), f);
        e.insert("A", &obj(vec![])).unwrap();
        assert_eq!(SoundEvents::parse(&e.to_bytes().unwrap()).unwrap().events().count(), 1);
    }

    #[test]
    fn duration_follows_the_longest_sound() {
        let mut e = SoundEvents::parse(&sample()).unwrap();
        let short = Sound::parse(&pcm16_file(1, 441)).unwrap();
        let long = Sound::parse(&pcm16_file(2, 4410)).unwrap();
        assert_eq!(e.update_duration("UI.Two", &[&short, &long]).unwrap(), Some(f64::from(0.1f32)));
        assert_eq!(e.get("UI.Two").unwrap().vsnd_duration(), Some(f64::from(0.1f32)));
        assert!(e.update_duration("UI.Two", &[]).is_err());
        let empty = Sound::parse(&pcm16_file(1, 0)).unwrap();
        e.set_field("UI.Two", "line_text", &Value::String("Hello".into())).unwrap();
        assert_eq!(e.update_duration("UI.Two", &[&empty]).unwrap(), Some(f64::from(5.0f32 * 0.05 + 0.5)));
    }

    #[test]
    fn nothing_is_written_where_the_compiler_writes_nothing() {
        let empty = Sound::parse(&pcm16_file(1, 0)).unwrap();
        let long = Sound::parse(&pcm16_file(1, 4410)).unwrap();
        let mut e = SoundEvents::parse(&sample()).unwrap();
        // No line text, then an empty one: no fallback value.
        assert_eq!(e.update_duration("UI.Two", &[&empty]).unwrap(), None);
        e.set_field("UI.Two", "line_text", &Value::String(String::new())).unwrap();
        assert_eq!(e.update_duration("UI.Two", &[&empty]).unwrap(), None);
        assert_eq!(e.get("UI.Two").unwrap().vsnd_duration(), None);
        // A file with the flag off is left alone; an explicit set still writes.
        let off = file(obj(vec![("A", obj(vec![])), (AUTO_DURATION_FLAG, Value::Bool(false))]), None);
        let mut e = SoundEvents::parse(&off).unwrap();
        assert!(!e.auto_duration());
        assert_eq!(e.update_duration("A", &[&long]).unwrap(), None);
        assert_eq!(e.get("A").unwrap().vsnd_duration(), None);
        e.set_vsnd_duration("A", 0.1).unwrap();
        assert_eq!(e.get("A").unwrap().vsnd_duration(), Some(f64::from(0.1f32)));
        assert!(SoundEvents::parse(&sample()).unwrap().auto_duration());
        assert!(SoundEvents::parse(&file(Value::Null, None)).unwrap().auto_duration());
    }

    #[test]
    fn hashes_are_checked_across_files() {
        let one = SoundEvents::parse(&sample()).unwrap();
        let other = SoundEvents::parse(&file(obj(vec![("UI.Click", obj(vec![])), ("ui.CLICK", obj(vec![]))]), None)).unwrap();
        let mut index = EventIndex::new();
        assert!(index.add("a", &one).is_empty());
        // The same name again is an override, not a collision; another spelling of one is.
        let found = index.add("b", &other);
        assert_eq!(found, [Collision { name: "ui.CLICK".into(), file: "b".into(), other: "UI.Click".into(), other_file: "a".into() }]);
        assert_eq!((index.len(), index.clash("ui.click"), index.clash("UI.Click"), index.clash("UI.Three")), (2, Some("UI.Click"), None, None));
        let mut e = SoundEvents::parse(&file(Value::Null, None)).unwrap();
        assert!(matches!(e.insert_among("ui.click", &obj(vec![]), &index), Err(Error::HashCollision { .. })));
        e.insert_among("UI.Click", &obj(vec![]), &index).unwrap();
        e.insert_among("UI.Three", &obj(vec![]), &index).unwrap();
    }

    #[test]
    fn other_versions_are_refused() {
        let mut f = sample();
        f[6] = 2;
        assert!(matches!(SoundEvents::parse(&f), Err(Error::Version(2))));
        for n in 0..f.len() {
            let _ = SoundEvents::parse(&f[..n]);
        }
    }
}
