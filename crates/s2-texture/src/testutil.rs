//! Textures built by hand for the tests.

use s2_resource::{FourCC, ResourceBuf};

/// The fields of a texture header and its extra data, laid out as the game's files are.
#[derive(Clone)]
pub struct Tex {
    pub flags: u16,
    pub width: u16,
    pub height: u16,
    pub depth: u16,
    pub format: u8,
    pub mips: u8,
    pub extra: Vec<(u32, Vec<u8>)>,
    pub reflectivity: [f32; 4],
    /// Bytes after the last payload.
    pub after: Vec<u8>,
}

impl Tex {
    pub fn new(format: u8, width: u16, height: u16, mips: u8) -> Self {
        Tex { flags: 0, width, height, depth: 1, format, mips, extra: Vec::new(), reflectivity: [0.5, 0.25, 0.125, 1.0], after: Vec::new() }
    }

    /// The DATA block: header, table at 40, payloads right after the table.
    pub fn data(&self) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&self.flags.to_le_bytes());
        for r in self.reflectivity {
            d.extend_from_slice(&r.to_le_bytes());
        }
        for v in [self.width, self.height, self.depth] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&[self.format, self.mips, 0, 0, 0, 0]);
        let count = self.extra.len() as u32;
        d.extend_from_slice(&(if count > 0 { 8u32 } else { 0 }).to_le_bytes());
        d.extend_from_slice(&count.to_le_bytes());
        let mut at = 40 + 12 * self.extra.len();
        for (i, (kind, payload)) in self.extra.iter().enumerate() {
            let field = 40 + 12 * i + 4;
            d.extend_from_slice(&kind.to_le_bytes());
            d.extend_from_slice(&((at - field) as u32).to_le_bytes());
            d.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            at += payload.len();
        }
        for (_, payload) in &self.extra {
            d.extend_from_slice(payload);
        }
        d.extend_from_slice(&self.after);
        d
    }

    /// A whole file: RED2 then DATA, then `pixels`.
    pub fn file(&self, pixels: &[u8]) -> Vec<u8> {
        file_with(&[(FourCC::RED2, b"red2".to_vec())], &self.data(), pixels)
    }
}

pub fn file_with(blocks: &[(FourCC, Vec<u8>)], data: &[u8], pixels: &[u8]) -> Vec<u8> {
    let mut buf = ResourceBuf::new(1);
    for (kind, bytes) in blocks {
        buf.push(*kind, bytes.clone()).unwrap();
    }
    buf.push(FourCC::DATA, data.to_vec()).unwrap();
    buf.set_tail(pixels.to_vec());
    buf.encode()
}

/// Bytes `0, 1, 2, ...` wrapping at 251, so no two mips look alike.
pub fn ramp(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| ((i + seed as usize) % 251) as u8).collect()
}

/// A compressed mip table payload: method, sizes offset (from its own field), count, then the sizes.
pub fn mip_table(method: u32, sizes: &[u32]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&method.to_le_bytes());
    p.extend_from_slice(&8u32.to_le_bytes());
    p.extend_from_slice(&(sizes.len() as u32).to_le_bytes());
    for s in sizes {
        p.extend_from_slice(&s.to_le_bytes());
    }
    p
}

pub fn lz4(src: &[u8]) -> Vec<u8> {
    let mut dst = vec![0u8; src.len() + src.len() / 255 + 16];
    // SAFETY: both buffers are valid for the lengths passed.
    let n = unsafe { lz4_sys::LZ4_compress_default(src.as_ptr().cast(), dst.as_mut_ptr().cast(), src.len() as i32, dst.len() as i32) };
    assert!(n > 0);
    dst.truncate(n as usize);
    dst
}

pub fn zstd(src: &[u8]) -> Vec<u8> {
    let mut dst = Vec::with_capacity(zstd_safe::compress_bound(src.len()));
    zstd_safe::compress(&mut dst, src, 3).unwrap();
    dst
}

/// An edit info listing these special dependencies, each with a fingerprint and user data, in the game's form.
pub fn edit_info(deps: &[(&str, u64, u64)]) -> Vec<u8> {
    use s2_kv3::{Compression, Document, Guid, Header, Node, Val, Version, WireType};
    let root = Node::new(
        WireType::Object,
        Val::Object(vec![
            ("m_InputDependencies".into(), Node::new(WireType::Array, Val::Array(Vec::new()))),
            ("m_SpecialDependencies".into(), crate::mips::specials(deps)),
        ]),
    );
    let header = Header { version: Version::V4, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
    Document::new(header, root).encode().unwrap()
}

/// A file whose edit info names these mip filters (`Texture Compiler Version Mip <name>`) between the compiler's
/// version and encode quality.
pub fn named_file(t: &Tex, mips: &[&str], pixels: &[u8]) -> Vec<u8> {
    let names: Vec<String> = mips.iter().map(|m| format!("Texture Compiler Version Mip {m}")).collect();
    let mut deps = vec![("Texture Compiler Version", 11, 0)];
    deps.extend(names.iter().map(|n| (n.as_str(), 1, 0)));
    deps.push(("Texture Encode Quality", 1, 3));
    file_with(&[(FourCC::RED2, edit_info(&deps))], &t.data(), pixels)
}
