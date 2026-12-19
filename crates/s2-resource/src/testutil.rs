//! Hand-written resource files for tests.

/// Valve's layout, written out by hand: RERL right after the table (so its entries start at 12),
/// RED2 and DATA on 16-byte boundaries, the size field at the end of DATA, then a 4-byte tail.
pub fn valve_file() -> Vec<u8> {
    let mut f = Vec::new();
    // Size 117, header version 12, resource version 1, table at 8 + 8, 3 blocks.
    f.extend_from_slice(&[117, 0, 0, 0, 12, 0, 1, 0, 8, 0, 0, 0, 3, 0, 0, 0]);
    // Offsets count from their own field: 52 - 20, 96 - 32, 112 - 44.
    f.extend_from_slice(b"RERL\x20\0\0\0\x23\0\0\0");
    f.extend_from_slice(b"RED2\x40\0\0\0\x04\0\0\0");
    f.extend_from_slice(b"DATA\x44\0\0\0\x05\0\0\0");
    // RERL at 52: entries at 12, one entry, its name 8 bytes after the name field.
    f.extend_from_slice(&[12, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    f.extend_from_slice(&0xe2c9_38c2_debb_d292u64.to_le_bytes());
    f.extend_from_slice(&8u64.to_le_bytes());
    f.extend_from_slice(b"a.vmat\0");
    f.resize(96, 0);
    f.extend_from_slice(b"red2");
    f.resize(112, 0);
    f.extend_from_slice(b"data!");
    f.extend_from_slice(b"TAIL");
    f
}

/// The RERL block of [`valve_file`].
pub fn valve_rerl() -> &'static [u8] {
    b"\x0c\0\0\0\x01\0\0\0\0\0\0\0\x92\xd2\xbb\xde\xc2\x38\xc9\xe2\x08\0\0\0\0\0\0\0a.vmat\0"
}

/// A resource with `blocks` packed back to back after the table, for bad-input tests.
pub fn packed(blocks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let start = 16 + 12 * blocks.len();
    let mut f = Vec::new();
    let mut body = Vec::new();
    for (i, (kind, bytes)) in blocks.iter().enumerate() {
        let field = 16 + 12 * i + 4;
        f.extend_from_slice(*kind);
        f.extend_from_slice(&((start + body.len() - field) as u32).to_le_bytes());
        f.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        body.extend_from_slice(bytes);
    }
    let mut out = ((start + body.len()) as u32).to_le_bytes().to_vec();
    out.extend_from_slice(&[12, 0, 0, 0, 8, 0, 0, 0]);
    out.extend_from_slice(&(blocks.len() as u32).to_le_bytes());
    out.extend_from_slice(&f);
    out.extend_from_slice(&body);
    out
}

/// Overwrite four bytes at `at`.
pub fn put(file: &mut [u8], at: usize, value: u32) {
    file[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// A real block, a null entry (offset 0, declared size 200) and a second real block; no tail.
pub fn null_between() -> Vec<u8> {
    let mut f = vec![85, 0, 0, 0, 12, 0, 1, 0, 8, 0, 0, 0, 3, 0, 0, 0];
    // Offsets count from their own field: 64 - 20, none, 80 - 44.
    f.extend_from_slice(b"RED2\x2c\0\0\0\x04\0\0\0");
    f.extend_from_slice(b"MDAT\0\0\0\0\xc8\0\0\0");
    f.extend_from_slice(b"DATA\x24\0\0\0\x05\0\0\0");
    f.resize(64, 0);
    f.extend_from_slice(b"red2");
    f.resize(80, 0);
    f.extend_from_slice(b"data!");
    f
}

/// Only null entries: a table and nothing else.
pub fn only_nulls() -> Vec<u8> {
    let mut f = vec![40, 0, 0, 0, 12, 0, 1, 0, 8, 0, 0, 0, 2, 0, 0, 0];
    f.extend_from_slice(b"DATA\0\0\0\0\xff\xff\0\0");
    f.extend_from_slice(b"RED2\0\0\0\0\x07\0\0\0");
    f
}
