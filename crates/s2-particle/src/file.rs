use s2_kv3::{DecodeOptions, Document, Version};
use s2_resource::{FourCC, Resource, ResourceBuf, ResourceError};

use crate::view::{self, System};
use crate::{Error, Format, Result};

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
}

impl ParticleFile {
    /// Reads what the particle loader reads: resource version 1, a DATA block, a `CParticleSystemDefinition`
    /// whose function lists hold objects with `_class` or nulls.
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
        Ok(ParticleFile { buf: res.to_buf(), data, doc, blocks })
    }

    /// The file with the DATA block encoded again; an unchanged file gives its original bytes.
    pub fn write(&self) -> Result<Vec<u8>> {
        view::check(&self.doc.root)?;
        let mut buf = self.buf.clone();
        buf.replace(self.data, self.doc.encode()?)?;
        Ok(buf.encode())
    }

    /// The particle format version the DATA GUID names.
    pub fn format(&self) -> Format {
        Format::of(self.doc.header.format)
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
        &mut self.doc
    }

    /// The definition as stored.
    pub fn system(&self) -> System<'_> {
        System::new(&self.doc.root)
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
