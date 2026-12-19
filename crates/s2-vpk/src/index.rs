use std::hash::BuildHasher;

use foldhash::fast::RandomState;
use hashbrown::HashTable;

use crate::entry::EntryTable;

/// Path -> first entry with that path.
pub(crate) struct PathIndex {
    table: HashTable<u32>,
    hasher: RandomState,
}

impl PathIndex {
    pub fn build(entries: &EntryTable) -> Self {
        let hasher = RandomState::default();
        let mut table: HashTable<u32> = HashTable::with_capacity(entries.len());
        for i in 0..entries.len() {
            let path = entries.path(i);
            let hash = hasher.hash_one(path);
            if table.find(hash, |&j| entries.path(j as usize) == path).is_none() {
                table.insert_unique(hash, i as u32, |&j| hasher.hash_one(entries.path(j as usize)));
            }
        }
        Self { table, hasher }
    }

    pub fn get(&self, entries: &EntryTable, path: &str) -> Option<usize> {
        let hash = self.hasher.hash_one(path);
        self.table.find(hash, |&j| entries.path(j as usize) == path).map(|&j| j as usize)
    }
}
