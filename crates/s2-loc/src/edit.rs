//! Value edits: the bytes between one pair's quotes change, nothing else.

use crate::error::EditError;
use crate::file::LocFile;
use crate::scan::VALUE_ROOM;
use crate::Encoding;

/// `text` as the reader wants it in quotes: `"` and line feeds escaped, a backslash only where it would be read
/// as an escape or end the string.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\\' if matches!(chars.peek(), None | Some('n' | '"' | '\\')) => out.push_str("\\\\"),
            c => out.push(c),
        }
    }
    out
}

impl LocFile {
    /// Sets the value of a stored name by editing the pair that decides it.
    pub fn set(&mut self, name: &str, text: &str) -> Result<(), EditError> {
        let pair = self.winner(name).ok_or_else(|| EditError::NotFound { name: name.to_owned() })?;
        self.set_value(pair, text)
    }

    /// Sets the value of pair `index`. The edited file is read again and must give the same pairs, with this value.
    pub fn set_value(&mut self, index: usize, text: &str) -> Result<(), EditError> {
        let len = self.pairs().len();
        let pair = self.pairs().get(index).ok_or(EditError::Index { index, len })?;
        let span = pair.value_span.clone().ok_or(EditError::NotQuoted)?;
        if text.contains('\0') {
            return Err(EditError::Nul);
        }
        if text.len() >= VALUE_ROOM {
            return Err(EditError::TooLong { len: text.len(), max: VALUE_ROOM - 1 });
        }
        if pair.value_bytes() == text.as_bytes() {
            return Ok(());
        }
        let raw = escape(text);
        let encoded: Vec<u8> = match self.encoding {
            Encoding::Utf16Le => raw.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            _ => raw.into_bytes(),
        };
        let mut bytes = Vec::with_capacity(self.bytes.len() + encoded.len());
        bytes.extend_from_slice(&self.bytes[..span.start]);
        bytes.extend_from_slice(&encoded);
        bytes.extend_from_slice(&self.bytes[span.end..]);
        let new = LocFile::parse(&bytes, &self.options).map_err(|_| EditError::Unreadable)?;
        let same = new.pairs().len() == len
            && std::mem::discriminant(&new.stop()) == std::mem::discriminant(&self.stop())
            && new.pairs().iter().zip(self.pairs()).enumerate().all(|(i, (a, b))| {
                a.key_bytes() == b.key_bytes()
                    && a.condition() == b.condition()
                    && if i == index { a.value_bytes() == text.as_bytes() } else { a.value_bytes() == b.value_bytes() }
            });
        if !same {
            return Err(EditError::Unreadable);
        }
        *self = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn escapes() {
        assert_eq!(escape("a\"b\nc"), "a\\\"b\\nc");
        assert_eq!(escape("c:\\x\\y"), "c:\\x\\y");
        assert_eq!(escape("\\n \\\\ \\\" end\\"), "\\\\n \\\\\\ \\\\\\\" end\\\\");
        assert_eq!(escape("tab\there\r"), "tab\there\r");
    }
}
