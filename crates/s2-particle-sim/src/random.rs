//! Where random numbers come from: the table, by index or by the system's query counter, and the engine's second
//! generator, which initializers use for whole groups of four particles.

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
    fours: Fours,
}

impl Random {
    pub fn new(tables: Arc<Tables>, seed: u32) -> Random {
        Random { tables, seed: seed as i32, query: 0, ids: 0, slots: Vec::new(), salt: 0, fours: Fours::new(FOURS_START.wrapping_add(seed)) }
    }

    /// The engine's tables, for the noises that read them.
    pub fn tables(&self) -> &Tables {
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

    /// Puts the query counter somewhere and returns where it was, to draw the same numbers again.
    #[doc(hidden)]
    pub fn go_to(&mut self, query: i32) -> i32 {
        std::mem::replace(&mut self.query, query)
    }

    /// The number the query counter gives at `query`.
    pub fn drawn(&self, query: i32) -> f32 {
        self.at(self.seed.wrapping_add(query))
    }

    /// The next number for each of four neighbours from the engine's second generator, for code that runs in groups of four.
    pub fn four(&mut self) -> [f32; 4] {
        self.fours.next()
    }

    /// The next particle id.
    pub(crate) fn next_id(&mut self) -> i32 {
        let id = self.ids.wrapping_add(self.seed) & 0xFFF;
        self.ids = self.ids.wrapping_add(1);
        id
    }

    /// Draws the integer each constant random input keeps for the life of the system.
    pub(crate) fn draw_slots(&mut self, count: usize) {
        self.slots.clear();
        self.draw_slots_to(count);
    }

    /// Draws those still missing up to `count`.
    pub(crate) fn draw_slots_to(&mut self, count: usize) {
        while self.slots.len() < count {
            let integer = (self.query() * -2_147_483_648.0) as i32;
            self.slots.push(integer);
        }
    }

    pub(crate) fn slot(&self, index: usize) -> i32 {
        self.slots.get(index).copied().unwrap_or(0)
    }
}

/// What the engine starts the second generator of each thread with (`D30D`).
const FOURS_START: u32 = 0x1234_5678;

/// Four sums of earlier numbers at a time (`373EF0`). The engine keeps one per thread for all effects, so what a cast gets
/// depends on everything before it; here each system has its own.
#[derive(Debug, Clone)]
struct Fours {
    earlier: [[f32; 4]; 55],
    from: usize,
    to: usize,
}

impl Fours {
    // `D300`
    fn new(mut state: u32) -> Fours {
        let mut earlier = [[0.0; 4]; 55];
        for v in earlier.as_flattened_mut() {
            *v = (state >> 16) as f32 / 65_536.0;
            state = state.wrapping_add(1).wrapping_mul(0xBB40_E62D);
        }
        Fours { earlier, from: 23, to: 54 }
    }

    fn next(&mut self) -> [f32; 4] {
        let (Some(a), Some(b)) = (self.earlier.get(self.from).copied(), self.earlier.get_mut(self.to)) else { return [0.0; 4] };
        for (b, a) in b.iter_mut().zip(a) {
            let sum = a + *b;
            *b = if sum >= 1.0 { sum - 1.0 } else { sum };
        }
        let drawn = *b;
        self.from = self.from.checked_sub(1).unwrap_or(54);
        self.to = self.to.checked_sub(1).unwrap_or(54);
        drawn
    }
}

#[cfg(test)]
impl Random {
    pub(crate) fn slots_for_test(&mut self, slots: &[i32]) {
        self.slots = slots.to_vec();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // D300, 373EF0
    #[test]
    fn fours_are_sums_of_earlier_ones() {
        let start = Fours::new(FOURS_START);
        // 0x12345678 and the three states after it, in 65536ths.
        assert_eq!(start.earlier[0].map(|v| (v * 65_536.0) as u32), {
            let next = |s: u32| s.wrapping_add(1).wrapping_mul(0xBB40_E62D);
            let (b, c) = (next(0x1234_5678), next(next(0x1234_5678)));
            [0x1234, b >> 16, c >> 16, next(c) >> 16]
        });
        let mut g = start.clone();
        let drawn: Vec<[f32; 4]> = (0..200).map(|_| g.next()).collect();
        let sum = |a: [f32; 4], b: [f32; 4]| std::array::from_fn(|k| (a[k] + b[k]).fract());
        assert_eq!(drawn[0], sum(start.earlier[23], start.earlier[54]));
        assert_eq!(drawn[23], sum(start.earlier[0], start.earlier[31]));
        assert_eq!(drawn[24], sum(drawn[0], start.earlier[30]));
        for n in 55..200 {
            assert_eq!(drawn[n], sum(drawn[n - 24], drawn[n - 55]), "{n}");
        }
    }
}
