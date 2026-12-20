use s2_resource::{FourCC, Resource, ResourceBuf};

use crate::{Data, Kind, Result};

/// A compiled Panorama file: the container read in place and its DATA split into parts.
#[derive(Debug, Clone)]
pub struct File<'a> {
    resource: Resource<'a>,
    kind: Kind,
    data: Data,
    replaced: Vec<(FourCC, Vec<u8>)>,
}

impl<'a> File<'a> {
    /// Reads the container and splits DATA; `kind` comes from the file's extension ([`Kind::from_path`]).
    pub fn parse(bytes: &'a [u8], kind: Kind) -> Result<Self> {
        let resource = Resource::parse(bytes)?;
        let data = Data::parse(resource.data()?, kind, resource.version())?;
        Ok(Self { resource, kind, data, replaced: Vec::new() })
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The container as read; edits do not show here.
    pub fn resource(&self) -> &Resource<'a> {
        &self.resource
    }

    pub fn data(&self) -> &Data {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut Data {
        &mut self.data
    }

    /// A block's bytes as they will be written: replaced, else as read.
    pub fn block(&self, kind: FourCC) -> Option<&[u8]> {
        match self.replaced.iter().find(|(k, _)| *k == kind) {
            Some((_, b)) => Some(b),
            None => self.resource.find(kind).map(|(_, b)| b),
        }
    }

    /// Replaces the first block of this kind with bytes on write (DATA is written from [`File::data`]).
    pub fn set_block(&mut self, kind: FourCC, bytes: impl Into<Vec<u8>>) -> Result<()> {
        if self.resource.find(kind).is_none() {
            return Err(s2_resource::ResourceError::MissingBlock(kind).into());
        }
        let bytes = bytes.into();
        match self.replaced.iter_mut().find(|(k, _)| *k == kind) {
            Some(slot) => slot.1 = bytes,
            None => self.replaced.push((kind, bytes)),
        }
        Ok(())
    }

    /// The container with DATA and every replaced block in place, the others as they were.
    pub fn to_buf(&self) -> Result<ResourceBuf> {
        let mut buf = self.resource.to_buf();
        buf.replace_kind(FourCC::DATA, self.data.to_bytes())?;
        for (kind, bytes) in &self.replaced {
            buf.replace_kind(*kind, bytes.clone())?;
        }
        Ok(buf)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.to_buf()?.encode())
    }
}
