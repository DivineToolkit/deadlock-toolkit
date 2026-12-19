//! Byte order marks and UTF-16. The parser sees UTF-8 bytes; text without a BOM is kept as it is, valid UTF-8 or not.

use std::borrow::Cow;

use crate::error::{Error, Result};

/// How a file stores its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Encoding {
    /// No byte order mark. The bytes need not be valid UTF-8.
    Utf8,
    Utf8Bom,
    /// Little-endian UTF-16 with a byte order mark.
    Utf16Le,
}

const BOM8: &[u8] = b"\xEF\xBB\xBF";
const BOM16: &[u8] = b"\xFF\xFE";

impl Encoding {
    /// The encoding and the text as UTF-8 bytes, without the BOM.
    pub(crate) fn decode(bytes: &[u8]) -> Result<(Encoding, Cow<'_, [u8]>)> {
        if let Some(body) = bytes.strip_prefix(BOM8) {
            return Ok((Encoding::Utf8Bom, Cow::Borrowed(body)));
        }
        let Some(body) = bytes.strip_prefix(BOM16) else { return Ok((Encoding::Utf8, Cow::Borrowed(bytes))) };
        if body.len() % 2 != 0 {
            return Err(Error::OddUtf16);
        }
        let mut out = String::with_capacity(body.len());
        let mut units = 0;
        for c in char::decode_utf16(body.as_chunks::<2>().0.iter().map(|&u| u16::from_le_bytes(u))) {
            let c = c.map_err(|_| Error::BadUtf16 { at: BOM16.len() + 2 * units })?;
            units += c.len_utf16();
            out.push(c);
        }
        Ok((Encoding::Utf16Le, Cow::Owned(out.into_bytes())))
    }

    /// Appends `body` (UTF-8 bytes) in this encoding, BOM first.
    pub(crate) fn encode(self, body: &[u8], out: &mut Vec<u8>) {
        match self {
            Encoding::Utf8 => out.extend_from_slice(body),
            Encoding::Utf8Bom => {
                out.extend_from_slice(BOM8);
                out.extend_from_slice(body);
            }
            Encoding::Utf16Le => {
                out.extend_from_slice(BOM16);
                // Valid UTF-8 by construction: decoded from UTF-16, and every edit takes a `&str`.
                for u in String::from_utf8_lossy(body).encode_utf16() {
                    out.extend_from_slice(&u.to_le_bytes());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(bytes: &[u8]) -> (Encoding, Vec<u8>) {
        let (enc, body) = Encoding::decode(bytes).unwrap();
        let mut out = Vec::new();
        enc.encode(&body, &mut out);
        assert_eq!(out, bytes);
        (enc, body.into_owned())
    }

    #[test]
    fn marks_are_found_and_written_back() {
        assert_eq!(round_trip(b"\"a\" {}"), (Encoding::Utf8, b"\"a\" {}".to_vec()));
        assert_eq!(round_trip(b"\xEF\xBB\xBF\"a\""), (Encoding::Utf8Bom, b"\"a\"".to_vec()));
        assert_eq!(round_trip(b"\xFF\xFE\"\0\xE9\0\x3D\xD8\x00\xDE"), (Encoding::Utf16Le, "\"\u{e9}\u{1f600}".as_bytes().to_vec()));
        assert_eq!(round_trip(b"\xFF\xFE"), (Encoding::Utf16Le, Vec::new()));
        assert_eq!(round_trip(b"caf\xE9"), (Encoding::Utf8, b"caf\xE9".to_vec()));
    }

    #[test]
    fn broken_utf16_is_an_error() {
        assert!(matches!(Encoding::decode(b"\xFF\xFEa"), Err(Error::OddUtf16)));
        assert!(matches!(Encoding::decode(b"\xFF\xFEa\0\x00\xDCb\0"), Err(Error::BadUtf16 { at: 4 })));
    }
}
