//! Header and the v2 sections after the data: chunk hashes, the MD5 trailer, the signature.

use std::fs::File;
use std::io::Read;

use md5::{Digest, Md5};

use crate::archive::{read_at, read_exact_or_truncated};
use crate::error::{Result, VpkError};
use crate::VPK_SIGNATURE;

pub const CHUNK_HASH_SIZE: usize = 28;
pub const TRAILER_SIZE: u32 = 48;
/// Most signature bytes `open` reads.
const SIGNATURE_CAP: u64 = 64 * 1024;
const SIG_SUBHEADER_SIZE: u64 = 20;
const SIG_SUBHEADER_MAGIC: u32 = 0x55AA_1234;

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
    /// The signature block, unparsed and read up to a fixed cap; the rest of the file is counted in `signature_trailing`.
    pub signature: Option<Vec<u8>>,
    /// The file is shorter than the header says: sections past its end were not read, or the signature is shorter than declared.
    pub truncated: bool,
    /// Bytes at the end of the chunk hash section that do not fill a whole record (not parsed).
    pub chunk_hashes_leftover: u32,
    /// File bytes after the signature block that were left unread.
    pub signature_trailing: u64,
    pub(crate) chunk_hashes_raw: Vec<u8>,
}

/// Result of [`crate::VpkArchive::verify_trailer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrailerCheck {
    /// No 48-byte trailer to check: a v1 archive (see `version`), a truncated v2 one (`Sections::truncated`), or a v2 one without the section.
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
        let mut s = Sections {
            header,
            chunk_hashes: Vec::new(),
            trailer: None,
            signature: None,
            truncated: false,
            chunk_hashes_leftover: 0,
            signature_trailing: 0,
            chunk_hashes_raw: Vec::new(),
        };
        if header.version == 1 {
            return Ok(s);
        }
        let chunk_at = s.chunk_hashes_at();
        let other_at = chunk_at + u64::from(header.chunk_hashes_size);
        let sig_at = other_at + u64::from(header.other_md5_size);
        // The chunk and MD5 sections must exist; a short signature is only flagged.
        if file_len < sig_at {
            s.truncated = true;
            return Ok(s);
        }
        let mut raw = vec![0u8; header.chunk_hashes_size as usize];
        read_at(file, &mut raw, chunk_at)?;
        s.chunk_hashes = raw.as_chunks::<CHUNK_HASH_SIZE>().0.iter().map(chunk_hash).collect();
        s.chunk_hashes_leftover = (raw.len() % CHUNK_HASH_SIZE) as u32;
        s.chunk_hashes_raw = raw;
        if header.other_md5_size == TRAILER_SIZE {
            let mut t = [0u8; 48];
            read_at(file, &mut t, other_at)?;
            s.trailer = Some(Trailer { tree_md5: md5_at(&t, 0), chunk_hashes_md5: md5_at(&t, 16), file_md5: md5_at(&t, 32) });
        }
        let remaining = file_len - sig_at;
        s.truncated = u64::from(header.signature_size) > remaining;
        let len = signature_len(file, sig_at, header.signature_size, remaining)?;
        if len > 0 {
            let mut sig = vec![0u8; len as usize];
            read_at(file, &mut sig, sig_at)?;
            s.signature = Some(sig);
        }
        s.signature_trailing = remaining - len;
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

/// How many signature bytes to read: the declared size, widened to a well-formed sub-header's key and signature, capped.
fn signature_len(file: &File, at: u64, declared: u32, remaining: u64) -> Result<u64> {
    if declared == 0 {
        return Ok(0);
    }
    let mut want = u64::from(declared);
    if remaining >= SIG_SUBHEADER_SIZE {
        let mut h = [0u8; SIG_SUBHEADER_SIZE as usize];
        read_at(file, &mut h, at)?;
        let word = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        let full = SIG_SUBHEADER_SIZE + u64::from(word(8)) + u64::from(word(12));
        if word(0) == SIG_SUBHEADER_MAGIC && full <= SIGNATURE_CAP {
            want = want.max(full);
        }
    }
    Ok(want.min(remaining).min(SIGNATURE_CAP))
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

    /// A v2 dir file with every section; `chunk_extra` ragged bytes end the chunk hash section.
    fn build_v2(chunk_extra: usize, sig_declared: u32, tail: &[u8]) -> (Vec<u8>, [u8; 16], [u8; 16], [u8; 16]) {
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
        chunks.extend(std::iter::repeat_n(0xAB, chunk_extra));
        let mut out = Vec::new();
        for v in [VPK_SIGNATURE, 2, tree.len() as u32, data.len() as u32, chunks.len() as u32, 48, sig_declared] {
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
        out.extend_from_slice(tail);
        (out, tree_md5, chunks_md5, file_md5)
    }

    /// A dir file with every v2 section, laid out like pak01 (signature size 20, more bytes after).
    fn full_archive() -> (Vec<u8>, [u8; 16], [u8; 16], [u8; 16]) {
        build_v2(0, 20, &[7u8; 30])
    }

    /// The 20-byte signature sub-header, then a key and a signature.
    fn signature_block(key: u32, sig: u32, body: usize) -> Vec<u8> {
        let mut b = Vec::new();
        for v in [0x55AA1234u32, 1, key, sig, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend(std::iter::repeat_n(9u8, body));
        b
    }

    fn open_bytes(name: &str, bytes: &[u8]) -> VpkArchive {
        let path = crate::testutil::tmp_dir(name).join("pak01_dir.vpk");
        std::fs::write(&path, bytes).unwrap();
        VpkArchive::open(&path).unwrap()
    }

    fn flip(name: &str, at: impl Fn(&Sections) -> u64) -> TrailerCheck {
        let (mut bytes, ..) = full_archive();
        let sections = open_bytes(name, &bytes).sections().clone();
        bytes[at(&sections) as usize] ^= 1;
        open_bytes(name, &bytes).verify_trailer().unwrap()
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
        assert_eq!(s.signature.as_deref(), Some(&[7u8; 20][..]));
        assert_eq!((s.signature_trailing, s.chunk_hashes_leftover, s.truncated), (10, 0, false));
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
        assert_eq!(v.version(), 2);
        assert_eq!(v.verify_trailer().unwrap(), TrailerCheck::Absent);
    }

    #[test]
    fn v2_without_trailer_is_absent_and_not_truncated() {
        let (mut bytes, ..) = full_archive();
        bytes[20..28].fill(0);
        bytes.truncate(28 + 29 + 5 + 56);
        let v = open_bytes("sections-notrailer", &bytes);
        assert_eq!((v.version(), v.sections().truncated, v.sections().trailer), (2, false, None));
        assert_eq!(v.verify_trailer().unwrap(), TrailerCheck::Absent);
    }

    #[test]
    fn v1_has_no_trailer() {
        let dir = tmp_dir("sections-none");
        let v1 = VpkArchive::open(crate::testutil::build(&dir, &crate::testutil::sample(), 1)).unwrap();
        assert_eq!(v1.verify_trailer().unwrap(), TrailerCheck::Absent);
        assert_eq!((v1.version(), v1.sections().truncated), (1, false));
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
    fn ragged_chunk_hash_section_still_opens() {
        let (bytes, tree_md5, chunks_md5, _) = build_v2(5, 0, &[]);
        let v = open_bytes("sections-ragged", &bytes);
        let s = v.sections();
        assert_eq!(s.header.chunk_hashes_size, 61);
        assert_eq!((s.chunk_hashes.len(), s.chunk_hashes_leftover), (2, 5));
        assert_eq!(s.trailer.map(|t| (t.tree_md5, t.chunk_hashes_md5)), Some((tree_md5, chunks_md5)));
        assert_eq!(v.read(v.get("a/b.txt").unwrap()).unwrap(), b"HELLO");
        // The digest covers the section exactly as stored, leftover included.
        assert!(v.verify_trailer().unwrap().all_ok());
    }

    #[test]
    fn small_declared_signature_leaves_the_rest_unread() {
        let (bytes, ..) = build_v2(0, 1, &vec![0u8; 1 << 20]);
        let s = open_bytes("sections-sig-small", &bytes).sections().clone();
        assert_eq!(s.signature.as_ref().map(Vec::len), Some(1));
        assert_eq!((s.signature_trailing, s.truncated), ((1 << 20) - 1, false));
    }

    #[test]
    fn absurd_sub_header_sizes_stay_bounded() {
        let (bytes, ..) = build_v2(0, 20, &signature_block(u32::MAX, u32::MAX, 100));
        let s = open_bytes("sections-sig-huge", &bytes).sections().clone();
        assert_eq!(s.signature.as_ref().map(Vec::len), Some(20));
        assert_eq!(s.signature_trailing, 100);
    }

    #[test]
    fn sub_header_extends_the_signature_to_the_full_block() {
        let (bytes, ..) = build_v2(0, 20, &signature_block(550, 512, 550 + 512));
        let s = open_bytes("sections-sig-pak", &bytes).sections().clone();
        assert_eq!(s.signature.as_ref().map(Vec::len), Some(1082));
        assert_eq!((s.signature_trailing, s.truncated), (0, false));
    }

    #[test]
    fn declared_signature_past_the_file_is_truncated_and_capped() {
        let (bytes, ..) = build_v2(0, 100, &[7u8; 30]);
        let s = open_bytes("sections-sig-short", &bytes).sections().clone();
        assert_eq!(s.signature.as_ref().map(Vec::len), Some(30));
        assert_eq!((s.signature_trailing, s.truncated), (0, true));
        assert!(open_bytes("sections-sig-short", &bytes).verify_trailer().unwrap().all_ok());

        let (bytes, ..) = build_v2(0, 1 << 20, &vec![7u8; 1 << 20]);
        let s = open_bytes("sections-sig-cap", &bytes).sections().clone();
        assert_eq!(s.signature.as_ref().map(Vec::len), Some(64 * 1024));
        assert_eq!((s.signature_trailing, s.truncated), (((1 << 20) - 64 * 1024) as u64, false));
    }

    #[test]
    fn flipped_tree_byte_fails_tree_and_file() {
        let got = flip("flip-tree", |s| s.header.byte_len() + 8);
        assert_eq!(got, TrailerCheck::Checked { tree: false, chunk_hashes: true, file: false });
    }

    #[test]
    fn flipped_file_data_byte_fails_only_file() {
        let got = flip("flip-data", |s| s.header.byte_len() + u64::from(s.header.tree_size));
        assert_eq!(got, TrailerCheck::Checked { tree: true, chunk_hashes: true, file: false });
    }

    #[test]
    fn flipped_chunk_hash_byte_fails_chunk_hashes_and_file() {
        let got = flip("flip-chunks", |s| s.chunk_hashes_at() + 3);
        assert_eq!(got, TrailerCheck::Checked { tree: true, chunk_hashes: false, file: false });
    }
}
