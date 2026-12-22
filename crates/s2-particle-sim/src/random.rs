//! The two ways a system draws from the random table: by index, and by its query counter.

use std::sync::Arc;

use crate::tables::Tables;

/// A system's random state.
#[derive(Debug, Clone)]
pub struct Random {
    tables: Arc<Tables>,
    seed: i32,
    query: i32,
    ids: i32,
    slots: Vec<i32>,
    pub(crate) salt: i32,
}

impl Random {
    pub fn new(tables: Arc<Tables>, seed: u32) -> Random {
        Random { tables, seed: seed as i32, query: 0, ids: 0, slots: Vec::new(), salt: 0 }
    }

    pub(crate) fn tables(&self) -> &Tables {
        &self.tables
    }

    pub fn seed(&self) -> i32 {
        self.seed
    }

    /// How many numbers the query counter has given.
    pub fn queries(&self) -> i32 {
        self.query
    }

    /// The counter new particle ids come from.
    pub fn id_counter(&self) -> i32 {
        self.ids
    }

    /// 17 for each function that ran before the current one in its loop.
    pub fn salt(&self) -> i32 {
        self.salt
    }

    /// The table at `index`, wrapped.
    pub fn at(&self, index: i32) -> f32 {
        self.tables.random(index)
    }

    /// The next number of the query counter.
    pub fn query(&mut self) -> f32 {
        let query = self.reserve(1);
        self.drawn(query)
    }

    /// Moves the query counter on by `n` and returns where it was, for [`Random::drawn`].
    pub fn reserve(&mut self, n: usize) -> i32 {
        let first = self.query;
        self.query = self.query.wrapping_add(n as i32);
        first
    }

    /// The number the query counter gives at `query`.
    pub fn drawn(&self, query: i32) -> f32 {
        self.at(self.seed.wrapping_add(query))
    }

    /// The next particle id.
    pub(crate) fn next_id(&mut self) -> i32 {
        let id = self.ids.wrapping_add(self.seed) & 0xFFF;
        self.ids = self.ids.wrapping_add(1);
        id
    }

    /// Draws the integer each constant random input keeps for the life of the system.
    pub(crate) fn draw_slots(&mut self, count: usize) {
        self.slots = (0..count).map(|_| (self.query() * -2_147_483_648.0) as i32).collect();
    }

    pub(crate) fn slot(&self, index: usize) -> i32 {
        self.slots.get(index).copied().unwrap_or(0)
    }
}

#[cfg(test)]
impl Random {
    pub(crate) fn slots_for_test(&mut self, slots: &[i32]) {
        self.slots = slots.to_vec();
    }
}
