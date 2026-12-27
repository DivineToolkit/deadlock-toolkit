use s2_kv3::{Compression, DecodeOptions, Document, Guid, Header, Node, Value, Version};
use s2_resource::{rerl, FourCC, Resource, ResourceBuf, ResourceError};

use crate::convert::{self, Upgraded};
use crate::view::{self, System};
use crate::{side, Error, Format, Result, BEHAVIOR_VERSION, DEFINITION_CLASS};

/// Largest KV3 heap a DATA block may decode into by default: 64 MiB (game files need under 1 MiB).
pub const MAX_HEAP: u64 = 64 << 20;

/// Memory bounds for reading; build with [`Limits::new`] or `Limits::default()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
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

/// A compiled particle system: the container with its other blocks kept as bytes, and the DATA block decoded.
#[derive(Debug, Clone)]
pub struct ParticleFile {
    buf: ResourceBuf,
    data: usize,
    doc: Document,
    blocks: Vec<(FourCC, Option<Vec<u8>>)>,
    tail: Vec<u8>,
    /// The colour sites of the tree as it is; every edit drops it.
    #[cfg(feature = "schema")]
    pub(crate) color_index: Option<crate::typed::ColorIndex>,
    /// The sides moved initializers were on; see [`ParticleFile::move_function`].
    #[cfg(feature = "schema")]
    pub(crate) sides: crate::typed::Sides,
}

impl ParticleFile {
    /// A system that emits and draws nothing, laid out as the current compiler does: a definition with only its behavior
    /// version, and the side block [`ParticleFile::write`] keeps in step with it. Everything else is the engine's default.
    pub fn new() -> Result<Self> {
        let block = |format: Option<Guid>, members: Vec<(&str, Value)>| {
            let header = Header {
                version: Version::V5,
                format: format.ok_or(Error::Unconvertible(Format::CURRENT))?,
                compression: Compression::Lz4 { frame_size: 16384 },
                dict_id: 0,
            };
            let root = Value::Object(members.into_iter().map(|(k, v)| (k.to_owned(), v)).collect());
            Ok::<_, Error>(Document::new(header, Node::from_value(&root, Version::V5)?).encode()?)
        };
        let none = || Value::Array(Vec::new());
        let mut buf = ResourceBuf::new(1);
        let side = vec![
            ("m_InputDependencies", none()),
            ("m_AdditionalInputDependencies", none()),
            ("m_ArgumentDependencies", none()),
            ("m_SpecialDependencies", none()),
            ("m_SpecialInputDependencies", none()),
            ("m_AdditionalRelatedFiles", none()),
            ("m_ChildResourceList", none()),
            ("m_WeakReferenceList", none()),
            ("m_SearchableUserData", Value::Object(vec![("IsChildResource".to_owned(), Value::Int(0))])),
            ("m_SubassetReferences", Value::Null),
            ("m_SubassetDefinitions", Value::Null),
        ];
        buf.push(FourCC::RED2, block(Some(Guid::GENERIC), side)?)?;
        let data = vec![("_class", Value::String(DEFINITION_CLASS.to_owned())), ("m_nBehaviorVersion", Value::Int(BEHAVIOR_VERSION))];
        buf.push(FourCC::DATA, block(Format::CURRENT.guid(), data)?)?;
        Self::read(&buf.encode())
    }

    /// Reads what the particle loader reads: resource version 1, a DATA block, a `CParticleSystemDefinition`
    /// whose function lists hold objects with `_class` or nulls. A file in a format the engine cannot convert reads
    /// (it is kept byte for byte) but refuses [`ParticleFile::upgrade`] and the typed view.
    pub fn read(bytes: &[u8]) -> Result<Self> {
        Self::read_with(bytes, Limits::default())
    }

    pub fn read_with(bytes: &[u8], limits: Limits) -> Result<Self> {
        let res = Resource::parse(bytes)?;
        if res.version() != 1 {
            return Err(Error::ResourceVersion(res.version()));
        }
        let (data, block) = res.find(FourCC::DATA).ok_or(ResourceError::MissingBlock(FourCC::DATA))?;
        let doc = s2_kv3::decode_with(block, DecodeOptions { max_heap_bytes: Some(limits.max_heap_bytes), ..Default::default() })?;
        view::check(&doc.root)?;
        let blocks = res.blocks().iter().enumerate().map(|(i, b)| (b.kind, res.block(i).map(<[u8]>::to_vec))).collect();
        Ok(ParticleFile {
            buf: res.to_buf(),
            data,
            doc,
            blocks,
            tail: res.trailing().to_vec(),
            #[cfg(feature = "schema")]
            color_index: None,
            #[cfg(feature = "schema")]
            sides: Default::default(),
        })
    }

    /// The file with DATA encoded again and the side blocks the compiler derives from it rebuilt: RERL from the
    /// flagged references (added before RED2 when the first one appears, dropped with the last) and, from `vpcf63`
    /// on, RED2's particle entries. An unchanged file gives its original bytes.
    pub fn write(&self) -> Result<Vec<u8>> {
        view::check(&self.doc.root)?;
        let data = self.doc.encode()?;
        let refs = side::rerl(&self.doc.root);
        let red2 = match self.block(FourCC::RED2) {
            Some(b) => side::red2(&self.doc, b, self.format())?,
            None => None,
        };
        // A RERL that does not parse is replaced like a stale one.
        let rerl_now = self.block(FourCC::RERL).map(|b| rerl::read(b).ok());
        let rerl_new = match (&rerl_now, refs.is_empty()) {
            (Some(Some(now)), _) if *now == refs => None,
            (None, true) => None,
            _ => Some(refs),
        };
        let mut buf = self.buf.clone();
        buf.replace(self.data, data.clone())?;
        if let (Some(bytes), Some(i)) = (&red2, buf.find(FourCC::RED2)) {
            buf.replace(i, bytes.clone())?;
        }
        match (rerl_new, buf.find(FourCC::RERL)) {
            (None, _) => {}
            (Some(refs), Some(i)) if refs.is_empty() => buf.remove(i)?,
            (Some(refs), Some(i)) => buf.replace(i, rerl::write(&refs))?,
            (Some(refs), None) => match self.with_rerl_first(&rerl::write(&refs), &data, red2.as_deref())? {
                Some(first) => buf = first,
                // A null block cannot be laid out again: RERL goes last.
                None => {
                    buf.push(FourCC::RERL, rerl::write(&refs))?;
                }
            },
        }
        Ok(buf.encode())
    }

    /// The container laid out again with RERL as its first block, as the compiler orders them; `None` when a block
    /// is null.
    fn with_rerl_first(&self, rerl: &[u8], data: &[u8], red2: Option<&[u8]>) -> Result<Option<ResourceBuf>> {
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::RERL, rerl.to_vec())?;
        for (kind, bytes) in &self.blocks {
            let bytes = match (*kind, red2, bytes) {
                (FourCC::DATA, _, _) => data,
                (FourCC::RED2, Some(red2), _) => red2,
                (_, _, Some(b)) => b,
                (_, _, None) => return Ok(None),
            };
            buf.push(*kind, bytes.to_vec())?;
        }
        buf.set_tail(self.tail.clone());
        Ok(Some(buf))
    }

    /// The particle format version the DATA GUID names.
    pub fn format(&self) -> Format {
        Format::of(self.doc.header.format)
    }

    /// Runs the engine's format converters on the tree, as the game does on load, and marks it `vpcf67`; a current
    /// file is left as it is. Fails, changing nothing, for a format the engine cannot convert.
    pub fn upgrade(&mut self) -> Result<Upgraded> {
        let from = self.format();
        if from.is_current() {
            return Ok(Upgraded { from, objects: 0 });
        }
        let mut root = self.doc.root.clone();
        let objects = convert::upgrade(&mut root, from, self.doc.header.version)?;
        self.doc.root = root;
        #[cfg(feature = "schema")]
        {
            self.color_index = None;
        }
        self.doc.header.format = Format::CURRENT.guid().unwrap_or(self.doc.header.format);
        Ok(Upgraded { from, objects })
    }

    /// KV3 v4 or v5; independent of the particle format.
    pub fn kv3_version(&self) -> Version {
        self.doc.header.version
    }

    /// The decoded DATA block.
    pub fn document(&self) -> &Document {
        &self.doc
    }

    #[cfg(feature = "schema")]
    pub(crate) fn document_mut(&mut self) -> &mut Document {
        self.color_index = None;
        &mut self.doc
    }

    /// The definition as stored.
    pub fn system(&self) -> System<'_> {
        System::new(&self.doc.root, self.format())
    }

    /// Asks for a new name for every resource reference ([`System::references`]) and returns how many changed; `None` and
    /// an empty name leave it. Works in every format. A name no file can hold is an error and changes nothing.
    pub fn rename_references(&mut self, mut rename: impl FnMut(&str) -> Option<String>) -> Result<usize> {
        let names: Vec<_> = self.system().references().iter().map(|r| rename(r.name)).collect();
        if let Some(bad) = names.iter().flatten().find(|n| n.contains('\0')) {
            return Err(Error::NulInName(bad.clone()));
        }
        let mut names = names.into_iter();
        let root = &mut self.doc.root;
        Ok(view::rename_refs(root.ty, root.flag, &mut root.value, &mut |_| names.next().flatten()))
    }

    /// The bytes of the first block of a kind as read (`RERL`, `RED2`); DATA as read, not as edited.
    pub fn block(&self, kind: FourCC) -> Option<&[u8]> {
        self.blocks.iter().find(|(k, b)| *k == kind && b.is_some()).and_then(|(_, b)| b.as_deref())
    }

    /// The block kinds in table order.
    pub fn block_kinds(&self) -> impl Iterator<Item = FourCC> + '_ {
        self.blocks.iter().map(|(k, _)| *k)
    }
}
