use s2_resource::rerl::{self, ExtRef};
use s2_resource::{FourCC, Resource, ResourceBuf};

use crate::{Data, Error, Kind, Result};

/// A compiled Panorama file: the container read in place and its DATA split into parts.
#[derive(Debug, Clone)]
pub struct File<'a> {
    resource: Resource<'a>,
    kind: Kind,
    pub(crate) data: Data,
    // `None`: the block is dropped on write.
    pub(crate) replaced: Vec<(FourCC, Option<Vec<u8>>)>,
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

    /// DATA for direct edits. Table edits made here are not mirrored into `RERL`; see [`File::sync_images`].
    pub fn data_mut(&mut self) -> &mut Data {
        &mut self.data
    }

    /// A block's bytes as they will be written: replaced, else as read; `None` when absent or dropped.
    /// DATA is not looked up here: it is [`File::data`].
    pub fn block(&self, kind: FourCC) -> Option<&[u8]> {
        match self.replaced.iter().find(|(k, _)| *k == kind) {
            Some((_, b)) => b.as_deref(),
            None => self.resource.find(kind).map(|(_, b)| b),
        }
    }

    /// Replaces the first block of this kind with bytes on write. DATA is refused: it is written from
    /// [`File::data`] alone, so edit it through [`File::data_mut`]. `RERL` is better set with [`File::set_rerl`].
    pub fn set_block(&mut self, kind: FourCC, bytes: impl Into<Vec<u8>>) -> Result<()> {
        if kind == FourCC::DATA {
            return Err(Error::DataBlock);
        }
        if self.resource.find(kind).is_none() && !self.replaced.iter().any(|(k, _)| *k == kind) {
            return Err(s2_resource::ResourceError::MissingBlock(kind).into());
        }
        self.put(kind, Some(bytes.into()));
        Ok(())
    }

    fn put(&mut self, kind: FourCC, bytes: Option<Vec<u8>>) {
        match self.replaced.iter_mut().find(|(k, _)| *k == kind) {
            Some(slot) => slot.1 = bytes,
            None => self.replaced.push((kind, bytes)),
        }
    }

    /// The `RERL` entries as they will be written; empty when the file has none.
    pub fn rerl(&self) -> Result<Vec<ExtRef>> {
        Ok(self.block(FourCC::RERL).map(rerl::read).transpose()?.unwrap_or_default())
    }

    /// Writes `RERL` with these entries in this order: an empty list drops the block (Valve's files with no
    /// texture reference have none), a list for a file without one adds the block first, as Valve places it.
    /// The same entries as now leave the block's bytes as they are.
    pub fn set_rerl(&mut self, refs: &[ExtRef]) -> Result<()> {
        if self.rerl()? == refs {
            return Ok(());
        }
        let had = self.resource.find(FourCC::RERL).is_some();
        match (refs.is_empty(), had) {
            (true, false) => self.replaced.retain(|(k, _)| *k != FourCC::RERL),
            (true, true) => self.put(FourCC::RERL, None),
            (false, _) => self.put(FourCC::RERL, Some(rerl::write(refs))),
        }
        Ok(())
    }

    /// The container with DATA and every replaced block in place, the others as they were.
    pub fn to_buf(&self) -> Result<ResourceBuf> {
        let added_rerl = self.resource.find(FourCC::RERL).is_none() && self.block(FourCC::RERL).is_some();
        let mut buf = if added_rerl { self.with_rerl_slot()? } else { self.resource.to_buf() };
        buf.replace_kind(FourCC::DATA, self.data.to_bytes())?;
        for (kind, bytes) in &self.replaced {
            match bytes {
                Some(b) => {
                    buf.replace_kind(*kind, b.clone())?;
                }
                None => {
                    if let Some(at) = buf.find(*kind) {
                        buf.remove(at)?;
                    }
                }
            }
        }
        Ok(buf)
    }

    // The container with an empty RERL in front of the other blocks.
    fn with_rerl_slot(&self) -> Result<ResourceBuf> {
        let mut buf = ResourceBuf::new(self.resource.version());
        buf.push(FourCC::RERL, rerl::write(&[]))?;
        for (i, b) in self.resource.blocks().iter().enumerate() {
            let bytes = self.resource.block(i).ok_or(Error::NullBlock(b.kind))?;
            buf.push(b.kind, bytes)?;
        }
        buf.set_tail(self.resource.trailing());
        Ok(buf)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.to_buf()?.encode())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ImageRef;

    /// A container with these blocks in this order.
    pub(crate) fn container(version: u16, blocks: &[(FourCC, Vec<u8>)]) -> Vec<u8> {
        let mut buf = ResourceBuf::new(version);
        for (k, b) in blocks {
            buf.push(*k, b.clone()).unwrap();
        }
        buf.encode()
    }

    pub(crate) fn style(body: &str, images: &[(&str, u16, u16)], with_rerl: bool) -> Vec<u8> {
        let mut d = Data::new(Kind::Style, 3);
        d.set_body(body.as_bytes());
        d.set_images(images.iter().map(|(p, w, h)| ImageRef::new(*p, *w, *h, Some(1)).unwrap()).collect()).unwrap();
        let mut blocks = Vec::new();
        if with_rerl {
            let refs: Vec<ExtRef> = images.iter().filter(|i| i.0.ends_with(".vtex")).map(|i| ExtRef::named(i.0)).collect();
            blocks.push((FourCC::RERL, rerl::write(&refs)));
        }
        blocks.push((FourCC::RED2, vec![0; 16]));
        blocks.push((FourCC::DATA, d.to_bytes()));
        container(3, &blocks)
    }

    #[test]
    fn data_is_not_a_raw_block() {
        let bytes = style(".a{x: y;}", &[], false);
        let mut f = File::parse(&bytes, Kind::Style).unwrap();
        f.data_mut().set_body(&b".a{x: z;}"[..]);
        assert!(matches!(f.set_block(FourCC::DATA, b"junk".to_vec()), Err(Error::DataBlock)));
        let back = f.to_bytes().unwrap();
        assert_eq!(File::parse(&back, Kind::Style).unwrap().data().body(), b".a{x: z;}");
        assert!(f.set_block(FourCC::RED2, vec![1; 16]).is_ok());
        assert!(f.set_block(FourCC::LACO, vec![1]).is_err());
    }

    #[test]
    fn rerl_is_added_first_and_dropped_when_empty() {
        let bytes = style(".a{x: y;}", &[], false);
        let mut f = File::parse(&bytes, Kind::Style).unwrap();
        f.set_rerl(&[]).unwrap();
        assert_eq!(f.to_bytes().unwrap(), bytes);
        f.set_rerl(&[ExtRef::named("p/a_png.vtex")]).unwrap();
        let out = f.to_bytes().unwrap();
        let r = Resource::parse(&out).unwrap();
        let kinds: Vec<FourCC> = r.blocks().iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [FourCC::RERL, FourCC::RED2, FourCC::DATA]);
        assert_eq!(rerl::read(r.find(FourCC::RERL).unwrap().1).unwrap(), [ExtRef::named("p/a_png.vtex")]);
        let mut g = File::parse(&out, Kind::Style).unwrap();
        g.set_rerl(&[ExtRef::named("p/a_png.vtex")]).unwrap();
        assert_eq!(g.to_bytes().unwrap(), out);
        g.set_rerl(&[]).unwrap();
        assert_eq!(g.block(FourCC::RERL), None);
        assert_eq!(g.to_bytes().unwrap(), bytes);
    }
}
