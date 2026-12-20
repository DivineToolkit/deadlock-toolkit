//! Textures built by hand for the tests.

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
    /// Bytes after the last payload.
    pub after: Vec<u8>,
}

impl Tex {
    pub fn new(format: u8, width: u16, height: u16, mips: u8) -> Self {
        Tex { flags: 0, width, height, depth: 1, format, mips, extra: Vec::new(), after: Vec::new() }
    }

    /// The DATA block: header, table at 40, payloads right after the table.
    pub fn data(&self) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&self.flags.to_le_bytes());
        for r in [0.5f32, 0.25, 0.125, 1.0] {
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
}
