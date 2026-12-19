//! Case-insensitive substring search over one lowercase copy of every path.

use memchr::memmem;

use crate::entry::EntryTable;
use crate::error::Result;

/// Lowercased paths, back to back; entry `i` is `text[bounds[i]..bounds[i + 1]]`.
pub(crate) struct SearchIndex {
    text: String,
    bounds: Vec<u32>,
}

impl SearchIndex {
    pub fn build(entries: &EntryTable) -> Result<Self> {
        if entries.paths.is_ascii() {
            // ASCII lowercasing keeps every byte where it is, so the entry ranges carry over.
            let mut bounds: Vec<u32> = entries.records.iter().map(|r| r.path_start).collect();
            bounds.push(bound(entries.paths.len())?);
            return Ok(Self { text: entries.paths.to_ascii_lowercase(), bounds });
        }
        let mut text = String::with_capacity(entries.paths.len());
        let mut bounds = Vec::with_capacity(entries.len() + 1);
        bounds.push(0);
        for i in 0..entries.len() {
            text.push_str(&entries.path(i).to_lowercase());
            bounds.push(bound(text.len())?);
        }
        Ok(Self { text, bounds })
    }

    /// Entries whose lowercased path contains `query` lowercased, in entry order.
    pub fn find<'a>(&'a self, query: &str) -> SearchHits<'a> {
        let query = query.to_lowercase();
        SearchHits { index: self, finder: memmem::Finder::new(query.as_bytes()).into_owned(), pos: 0, next_entry: 0 }
    }
}

/// An offset into the search text as the `u32` the index stores.
fn bound(n: usize) -> Result<u32> {
    crate::tree::arena_u32(n)
}

pub(crate) struct SearchHits<'a> {
    index: &'a SearchIndex,
    finder: memmem::Finder<'static>,
    pos: usize,
    next_entry: usize,
}

impl Iterator for SearchHits<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        let bounds = &self.index.bounds;
        let count = bounds.len() - 1;
        let needle = self.finder.needle().len();
        if needle == 0 {
            let i = self.next_entry;
            self.next_entry += 1;
            return (i < count).then_some(i);
        }
        let hay = self.index.text.as_bytes();
        while let Some(found) = self.finder.find(&hay[self.pos..]) {
            let at = self.pos + found;
            let entry = bounds.partition_point(|&b| b as usize <= at) - 1;
            let end = bounds[entry + 1] as usize;
            if at + needle <= end {
                self.pos = end;
                return Some(entry);
            }
            // The match runs into the next path: no later match can fit in this one.
            self.pos = end;
        }
        self.pos = hay.len();
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{bound, SearchIndex};
    use crate::testutil::tmp_dir;
    use crate::{write_vpk, VpkArchive};

    #[test]
    fn offsets_past_four_gigabytes_are_an_error() {
        assert_eq!(bound(7).unwrap(), 7);
        assert_eq!(bound(u32::MAX as usize).unwrap(), u32::MAX);
        assert!(bound(u32::MAX as usize + 1).is_err());
    }

    #[test]
    fn hits_stay_inside_one_path() {
        let dir = tmp_dir("search-edges");
        let out = dir.join("pak01_dir.vpk");
        write_vpk(&out, &[("ab".into(), vec![]), ("cd".into(), vec![]), ("x/abab".into(), vec![])]).unwrap();
        let v = VpkArchive::open(&out).unwrap();
        let idx = SearchIndex::build(v.table()).unwrap();
        let hits = |q: &str| idx.find(q).map(|i| v.table().path(i).to_owned()).collect::<Vec<_>>();
        assert!(hits("bc").is_empty(), "no match across two paths");
        assert_eq!(hits("AB"), ["ab", "x/abab"]);
        assert_eq!(hits("").len(), 3);
        std::fs::remove_dir_all(dir).ok();
    }
}
