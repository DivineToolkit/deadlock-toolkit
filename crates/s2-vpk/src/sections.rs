//! Header and the v2 sections after the data: chunk hashes, the MD5 trailer, the signature.

use std::fs::File;
use std::io::Read;

use md5::{Digest, Md5};

use crate::archive::{read_at, read_exact_or_truncated};
use crate::error::{Result, VpkError};
use crate::VPK_SIGNATURE;

pub const CHUNK_HASH_SIZE: usize = 28;
pub const TRAILER_SIZE: u32 = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: u32,
    pub tree_size: u32,
    /// v2 only: data embedded in the dir file after the tree.
    pub file_data_size: u32,
    pub chunk_hashes_size: u32,
    pub other_md5_size: u32,
    pub signature_size: u32,
}

impl Header {
    pub fn byte_len(&self) -> u64 {
        if self.version == 1 {
            12
        } else {
            28
        }
    }

    pub(crate) fn read(r: &mut impl Read) -> Result<Self> {
        let mut head = [0u8; 12];
        read_exact_or_truncated(r, &mut head)?;
        let word = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let sig = word(&head, 0);
        if sig != VPK_SIGNATURE {
            return Err(VpkError::BadSignature(sig));
        }
        let version = word(&head, 4);
        let tree_size = word(&head, 8);
        match version {
            1 => Ok(Self { version, tree_size, file_data_size: 0, chunk_hashes_size: 0, other_md5_size: 0, signature_size: 0 }),
            2 => {
                let mut extra = [0u8; 16];
                read_exact_or_truncated(r, &mut extra)?;
                Ok(Self {
                    version,
                    tree_size,
                    file_data_size: word(&extra, 0),
                    chunk_hashes_size: word(&extra, 4),
                    other_md5_size: word(&extra, 8),
                    signature_size: word(&extra, 12),
                })
            }
            v => Err(VpkError::UnsupportedVersion(v)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashKind {
    Md5,
    /// BLAKE3 truncated to 16 bytes.
    Blake3,
    Other(u16),
}

/// One 28-byte chunk hash record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkHash {
    pub archive: u16,
    pub kind: HashKind,
    pub offset: u32,
    pub length: u32,
    pub digest: [u8; 16],
}

/// The 48-byte other-MD5 section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trailer {
    pub tree_md5: [u8; 16],
    pub chunk_hashes_md5: [u8; 16],
    /// Over header, tree, data, chunk hashes and the first 32 trailer bytes.
    pub file_md5: [u8; 16],
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Sections {
    pub header: Header,
    pub chunk_hashes: Vec<ChunkHash>,
    pub trailer: Option<Trailer>,
    /// Everything from the signature section to the end of the file, unparsed.
    pub signature: Option<Vec<u8>>,
    /// The file is shorter than the header says; the sections were not read.
    pub truncated: bool,
    pub(crate) chunk_hashes_raw: Vec<u8>,
}

/// Result of [`crate::VpkArchive::verify_trailer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrailerCheck {
    /// No 48-byte trailer to check.
    Absent,
    Checked {
        tree: bool,
        chunk_hashes: bool,
        file: bool,
    },
}

impl TrailerCheck {
    pub fn all_ok(&self) -> bool {
        matches!(self, TrailerCheck::Checked { tree: true, chunk_hashes: true, file: true })
    }
}

impl Sections {
    /// Where the chunk hash section starts in the dir file.
    pub fn chunk_hashes_at(&self) -> u64 {
        self.header.byte_len() + u64::from(self.header.tree_size) + u64::from(self.header.file_data_size)
    }

    pub(crate) fn read(file: &File, header: Header, file_len: u64) -> Result<Self> {
        let mut s = Sections { header, chunk_hashes: Vec::new(), trailer: None, signature: None, truncated: false, chunk_hashes_raw: Vec::new() };
        if header.version == 1 {
            return Ok(s);
        }
        let chunk_at = s.chunk_hashes_at();
        let other_at = chunk_at + u64::from(header.chunk_hashes_size);
        let sig_at = other_at + u64::from(header.other_md5_size);
        // Declared sizes are checked against the real length before anything is allocated.
        if file_len < sig_at + u64::from(header.signature_size) {
            s.truncated = true;
            return Ok(s);
        }
        if !(header.chunk_hashes_size as usize).is_multiple_of(CHUNK_HASH_SIZE) {
            return Err(VpkError::BadTree("chunk hash section is not a whole number of records"));
        }
        let mut raw = vec![0u8; header.chunk_hashes_size as usize];
        read_at(file, &mut raw, chunk_at)?;
        s.chunk_hashes = raw.as_chunks::<CHUNK_HASH_SIZE>().0.iter().map(chunk_hash).collect();
        s.chunk_hashes_raw = raw;
        if header.other_md5_size == TRAILER_SIZE {
            let mut t = [0u8; 48];
            read_at(file, &mut t, other_at)?;
            s.trailer = Some(Trailer { tree_md5: md5_at(&t, 0), chunk_hashes_md5: md5_at(&t, 16), file_md5: md5_at(&t, 32) });
        }
        if header.signature_size > 0 {
            let mut sig = vec![0u8; (file_len - sig_at) as usize];
            read_at(file, &mut sig, sig_at)?;
            s.signature = Some(sig);
        }
        Ok(s)
    }

    /// Recompute the three trailer MD5s. Reads the dir file up to the trailer.
    pub(crate) fn verify(&self, file: &File, tree: &[u8]) -> Result<TrailerCheck> {
        let Some(t) = self.trailer else { return Ok(TrailerCheck::Absent) };
        let tree_ok = md5(tree) == t.tree_md5;
        let chunks_ok = md5(&self.chunk_hashes_raw) == t.chunk_hashes_md5;
        let mut whole = Md5::new();
        let end = self.chunk_hashes_at() + u64::from(self.header.chunk_hashes_size);
        let mut buf = vec![0u8; 1 << 20];
        let mut at = 0u64;
        while at < end {
            let n = (end - at).min(buf.len() as u64) as usize;
            read_at(file, &mut buf[..n], at)?;
            whole.update(&buf[..n]);
            at += n as u64;
        }
        whole.update(t.tree_md5);
        whole.update(t.chunk_hashes_md5);
        let file_ok = <[u8; 16]>::from(whole.finalize()) == t.file_md5;
        Ok(TrailerCheck::Checked { tree: tree_ok, chunk_hashes: chunks_ok, file: file_ok })
    }
}

pub(crate) fn md5(bytes: &[u8]) -> [u8; 16] {
    Md5::digest(bytes).into()
}

fn md5_at(b: &[u8], at: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&b[at..at + 16]);
    out
}

fn chunk_hash(r: &[u8; CHUNK_HASH_SIZE]) -> ChunkHash {
    let kind = match u16::from_le_bytes([r[2], r[3]]) {
        0 => HashKind::Md5,
        1 => HashKind::Blake3,
        k => HashKind::Other(k),
    };
    ChunkHash {
        archive: u16::from_le_bytes([r[0], r[1]]),
        kind,
        offset: u32::from_le_bytes([r[4], r[5], r[6], r[7]]),
        length: u32::from_le_bytes([r[8], r[9], r[10], r[11]]),
        digest: md5_at(r, 12),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tmp_dir;
    use crate::VpkArchive;

    /// A dir file with every v2 section, laid out like pak01 (signature size 20, more bytes after).
    fn full_archive() -> (Vec<u8>, [u8; 16], [u8; 16], [u8; 16]) {
        let data = b"HELLO".to_vec();
        let mut tree = b"txt\0a\0b\0".to_vec();
        tree.extend_from_slice(&crate::crc32(&data).to_le_bytes());
        tree.extend_from_slice(&[0, 0, 0xFF, 0x7F, 0, 0, 0, 0, 5, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0]);
        let mut chunks = Vec::new();
        for (archive, kind, offset) in [(0x7FFFu16, 1u16, 0u32), (0, 0, 1 << 20)] {
            chunks.extend_from_slice(&archive.to_le_bytes());
            chunks.extend_from_slice(&kind.to_le_bytes());
            chunks.extend_from_slice(&offset.to_le_bytes());
            chunks.extend_from_slice(&(1u32 << 20).to_le_bytes());
            chunks.extend_from_slice(&[kind as u8; 16]);
        }
        let mut out = Vec::new();
        for v in [VPK_SIGNATURE, 2, tree.len() as u32, data.len() as u32, chunks.len() as u32, 48, 20] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&tree);
        out.extend_from_slice(&data);
        out.extend_from_slice(&chunks);
        let (tree_md5, chunks_md5) = (md5(&tree), md5(&chunks));
        out.extend_from_slice(&tree_md5);
        out.extend_from_slice(&chunks_md5);
        let file_md5 = md5(&out);
        out.extend_from_slice(&file_md5);
        out.extend_from_slice(&[7u8; 30]);
        (out, tree_md5, chunks_md5, file_md5)
    }

    #[test]
    fn reads_every_v2_section() {
        let dir = tmp_dir("sections");
        let (bytes, tree_md5, chunks_md5, file_md5) = full_archive();
        let path = dir.join("pak01_dir.vpk");
        std::fs::write(&path, &bytes).unwrap();
        let v = VpkArchive::open(&path).unwrap();
        let s = v.sections();
        assert_eq!((s.header.file_data_size, s.header.chunk_hashes_size, s.header.signature_size), (5, 56, 20));
        assert_eq!(s.chunk_hashes.len(), 2);
        assert_eq!(s.chunk_hashes[0], ChunkHash { archive: 0x7FFF, kind: HashKind::Blake3, offset: 0, length: 1 << 20, digest: [1; 16] });
        assert_eq!(s.chunk_hashes[1].kind, HashKind::Md5);
        assert_eq!(s.trailer, Some(Trailer { tree_md5, chunk_hashes_md5: chunks_md5, file_md5 }));
        assert_eq!(s.signature.as_deref(), Some(&[7u8; 30][..]));
        assert!(v.verify_trailer().unwrap().all_ok());
        assert_eq!(v.read(v.get("a/b.txt").unwrap()).unwrap(), b"HELLO");
    }

    #[test]
    fn verify_reports_each_bad_hash() {
        let dir = tmp_dir("sections-bad");
        let (mut bytes, ..) = full_archive();
        let trailer_at = bytes.len() - 30 - 48;
        bytes[trailer_at] ^= 1;
        bytes[trailer_at + 47] ^= 1;
        let path = dir.join("pak01_dir.vpk");
        std::fs::write(&path, &bytes).unwrap();
        let v = VpkArchive::open(&path).unwrap();
        assert_eq!(v.verify_trailer().unwrap(), TrailerCheck::Checked { tree: false, chunk_hashes: true, file: false });
    }

    #[test]
    fn short_file_is_marked_truncated() {
        let dir = tmp_dir("sections-short");
        let (bytes, ..) = full_archive();
        let path = dir.join("pak01_dir.vpk");
        std::fs::write(&path, &bytes[..bytes.len() - 30 - 48]).unwrap();
        let v = VpkArchive::open(&path).unwrap();
        assert!(v.sections().truncated);
        assert_eq!(v.verify_trailer().unwrap(), TrailerCheck::Absent);
    }

    #[test]
    fn v1_has_no_trailer() {
        let dir = tmp_dir("sections-none");
        let v1 = VpkArchive::open(crate::testutil::build(&dir, &crate::testutil::sample(), 1)).unwrap();
        assert_eq!(v1.verify_trailer().unwrap(), TrailerCheck::Absent);
        assert_eq!(v1.sections().header.byte_len(), 12);
    }

    #[test]
    fn huge_declared_sizes_error_or_truncate_without_allocating() {
        let dir = tmp_dir("sections-huge");
        let (bytes, ..) = full_archive();
        // chunk hash size (offset 16) and tree size (offset 8) set to near u32::MAX
        for (at, truncated_ok) in [(16usize, true), (8, false)] {
            let mut b = bytes.clone();
            b[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            let path = dir.join(format!("pak{at:02}_dir.vpk"));
            std::fs::write(&path, &b).unwrap();
            match VpkArchive::open(&path) {
                Ok(v) => assert!(truncated_ok && v.sections().truncated),
                Err(e) => assert!(!truncated_ok, "{e}"),
            }
        }
    }

    #[test]
    fn chunk_hash_size_must_be_whole_records() {
        let dir = tmp_dir("sections-ragged");
        let (mut bytes, ..) = full_archive();
        bytes[16..20].copy_from_slice(&55u32.to_le_bytes());
        let path = dir.join("pak01_dir.vpk");
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(VpkArchive::open(&path), Err(crate::VpkError::BadTree(_))));
    }
}
