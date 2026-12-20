//! Value edits: the bytes between one pair's quotes change, nothing else.

use crate::error::EditError;
use crate::file::{Issue, LocFile, Locfail};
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

/// Which `LOCFAIL`s an edit may leave: those the file has, those the file and a base have, or any.
#[derive(Clone, Copy)]
enum Allow<'a> {
    Own,
    Base(&'a LocFile),
    Any,
}

impl LocFile {
    /// Sets the value of a stored name by editing the pair that decides it.
    pub fn set(&mut self, name: &str, text: &str) -> Result<(), EditError> {
        self.set_with(name, text, Allow::Own)
    }

    /// [`LocFile::set`] that also lets through the `LOCFAIL`s `base` has, so the base's own value can be set back.
    pub fn set_against(&mut self, base: &LocFile, name: &str, text: &str) -> Result<(), EditError> {
        self.set_with(name, text, Allow::Base(base))
    }

    /// [`LocFile::set`] without the `LOCFAIL` check: the game stores the value whatever it logs.
    pub fn set_unchecked(&mut self, name: &str, text: &str) -> Result<(), EditError> {
        self.set_with(name, text, Allow::Any)
    }

    fn set_with(&mut self, name: &str, text: &str, allow: Allow) -> Result<(), EditError> {
        let pair = self.winner(name).ok_or_else(|| EditError::NotFound { name: name.to_owned() })?;
        self.set_value_with(pair, text, allow)
    }

    /// Sets the value of pair `index`. The edited file is read again and must give the same pairs, with this value,
    /// and no `LOCFAIL` the file did not have.
    pub fn set_value(&mut self, index: usize, text: &str) -> Result<(), EditError> {
        self.set_value_with(index, text, Allow::Own)
    }

    /// [`LocFile::set_value`] without the `LOCFAIL` check.
    pub fn set_value_unchecked(&mut self, index: usize, text: &str) -> Result<(), EditError> {
        self.set_value_with(index, text, Allow::Any)
    }

    fn set_value_with(&mut self, index: usize, text: &str, allow: Allow) -> Result<(), EditError> {
        let pair = self.pairs().get(index).ok_or(EditError::Index { index, len: self.pairs().len() })?;
        if pair.value_span.is_none() {
            return Err(EditError::NotQuoted);
        }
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
        self.splice(index, &encoded, text.as_bytes(), allow)
    }

    /// Puts back the value `base` holds for `name`, byte for byte as `base` writes it, into the pair that decides
    /// it here, whatever `LOCFAIL`s `base` has. After every edit is restored the file equals `base`.
    pub fn restore(&mut self, base: &LocFile, name: &str) -> Result<(), EditError> {
        let not_found = || EditError::NotFound { name: name.to_owned() };
        let here = self.winner(name).ok_or_else(not_found)?;
        let from = &base.pairs()[base.winner(name).ok_or_else(not_found)?];
        let span = from.value_span.clone().ok_or(EditError::NotQuoted)?;
        if self.pairs()[here].value_span.is_none() {
            return Err(EditError::NotQuoted);
        }
        let raw = &base.bytes[span];
        let encoded = match (base.encoding, self.encoding) {
            (Encoding::Utf16Le, Encoding::Utf16Le) => raw.to_vec(),
            (Encoding::Utf16Le, _) => {
                let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                String::from_utf16(&units).map_err(|_| EditError::Unreadable)?.into_bytes()
            }
            (_, Encoding::Utf16Le) => std::str::from_utf8(raw).map_err(|_| EditError::Unreadable)?.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            _ => raw.to_vec(),
        };
        let value = from.value_bytes().to_vec();
        self.splice(here, &encoded, &value, Allow::Base(base))
    }

    // Replaces the quoted bytes of pair `index`; the file read again must give `value` there and nothing else new.
    fn splice(&mut self, index: usize, encoded: &[u8], value: &[u8], allow: Allow) -> Result<(), EditError> {
        let len = self.pairs().len();
        let span = self.pairs()[index].value_span.clone().ok_or(EditError::NotQuoted)?;
        let mut bytes = Vec::with_capacity(self.bytes.len() + encoded.len());
        bytes.extend_from_slice(&self.bytes[..span.start]);
        bytes.extend_from_slice(encoded);
        bytes.extend_from_slice(&self.bytes[span.end..]);
        let new = LocFile::parse(&bytes, &self.options).map_err(|_| EditError::Unreadable)?;
        let same = new.pairs().len() == len
            && std::mem::discriminant(&new.stop()) == std::mem::discriminant(&self.stop())
            && new.pairs().iter().zip(self.pairs()).enumerate().all(|(i, (a, b))| {
                a.key_bytes() == b.key_bytes()
                    && a.condition() == b.condition()
                    && if i == index { a.value_bytes() == value } else { a.value_bytes() == b.value_bytes() }
            });
        if !same {
            return Err(EditError::Unreadable);
        }
        if !matches!(allow, Allow::Any) {
            let mut kept = locfails(self);
            if let Allow::Base(base) = allow {
                let mut have = kept.clone();
                for l in locfails(base) {
                    match have.iter().position(|&h| h == l) {
                        Some(i) => drop(have.remove(i)),
                        None => kept.push(l),
                    }
                }
            }
            let mut added = locfails(&new);
            for l in kept {
                if let Some(i) = added.iter().position(|&a| a == l) {
                    added.remove(i);
                }
            }
            if !added.is_empty() {
                return Err(EditError::Locfail { added });
            }
        }
        *self = new;
        Ok(())
    }
}

fn locfails(f: &LocFile) -> Vec<Locfail> {
    f.issues()
        .iter()
        .filter_map(|d| match d.issue {
            Issue::Locfail(l) => Some(l),
            _ => None,
        })
        .collect()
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
