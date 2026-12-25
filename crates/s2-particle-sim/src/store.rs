//! Particle storage: one column per attribute some function touches, constants for the rest.

use std::collections::HashMap;
use std::ops::Range;

use crate::attribute::{Attribute, AttributeKind, AttributeSet, ATTRIBUTES};
use crate::random::Random;

/// The most particles a system can hold (`m_nMaxParticles` is limited to this on load).
pub const MAX_PARTICLES: usize = 20_000;

/// The id kept of a particle of the parent that is gone.
pub const PARENT_GONE: i32 = i32::MIN;

/// One particle's value of an attribute.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Cell {
    Float(f32),
    Vector([f32; 3]),
    Int(i32),
    Bones([u16; 4]),
}

impl Cell {
    fn zero(kind: AttributeKind) -> Cell {
        match kind {
            AttributeKind::Float => Cell::Float(0.0),
            AttributeKind::Vector => Cell::Vector([0.0; 3]),
            AttributeKind::Bones => Cell::Bones([0; 4]),
            AttributeKind::Int | AttributeKind::Opaque => Cell::Int(0),
        }
    }

    fn float(self) -> f32 {
        match self {
            Cell::Float(v) => v,
            Cell::Int(v) => v as f32,
            Cell::Vector(v) => v[0],
            Cell::Bones(_) => 0.0,
        }
    }

    fn vector(self) -> [f32; 3] {
        match self {
            Cell::Vector(v) => v,
            c => [c.float(); 3],
        }
    }

    fn int(self) -> i32 {
        match self {
            Cell::Int(v) => v,
            c => c.float() as i32,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Data {
    Float(Vec<f32>),
    Vector(Vec<[f32; 3]>),
    Int(Vec<i32>),
    Bones(Vec<[u16; 4]>),
}

impl Data {
    fn new(kind: AttributeKind) -> Data {
        match kind {
            AttributeKind::Float => Data::Float(Vec::new()),
            AttributeKind::Vector => Data::Vector(Vec::new()),
            AttributeKind::Bones => Data::Bones(Vec::new()),
            AttributeKind::Int | AttributeKind::Opaque => Data::Int(Vec::new()),
        }
    }

    // Columns only grow, so a removed particle's values stay behind as in the engine's memory.
    fn grow(&mut self, len: usize) {
        match self {
            Data::Float(v) if v.len() < len => v.resize(len, 0.0),
            Data::Vector(v) if v.len() < len => v.resize(len, [0.0; 3]),
            Data::Int(v) if v.len() < len => v.resize(len, 0),
            Data::Bones(v) if v.len() < len => v.resize(len, [0; 4]),
            _ => {}
        }
    }

    fn get(&self, i: usize) -> Option<Cell> {
        match self {
            Data::Float(v) => v.get(i).map(|x| Cell::Float(*x)),
            Data::Vector(v) => v.get(i).map(|x| Cell::Vector(*x)),
            Data::Int(v) => v.get(i).map(|x| Cell::Int(*x)),
            Data::Bones(v) => v.get(i).map(|x| Cell::Bones(*x)),
        }
    }

    fn set(&mut self, i: usize, cell: Cell) {
        match self {
            Data::Float(v) => {
                if let Some(x) = v.get_mut(i) {
                    *x = cell.float();
                }
            }
            Data::Vector(v) => {
                if let Some(x) = v.get_mut(i) {
                    *x = cell.vector();
                }
            }
            Data::Int(v) => {
                if let Some(x) = v.get_mut(i) {
                    *x = cell.int();
                }
            }
            Data::Bones(v) => {
                if let (Some(x), Cell::Bones(bones)) = (v.get_mut(i), cell) {
                    *x = bones;
                }
            }
        }
    }

    fn copy(&mut self, from: usize, to: usize) {
        if let Some(c) = self.get(from) {
            self.set(to, c);
        }
    }

    fn copy_front(&mut self, other: &Data, count: usize) {
        match (self, other) {
            (Data::Float(a), Data::Float(b)) => a.iter_mut().zip(b).take(count).for_each(|(a, b)| *a = *b),
            (Data::Vector(a), Data::Vector(b)) => a.iter_mut().zip(b).take(count).for_each(|(a, b)| *a = *b),
            (Data::Int(a), Data::Int(b)) => a.iter_mut().zip(b).take(count).for_each(|(a, b)| *a = *b),
            (Data::Bones(a), Data::Bones(b)) => a.iter_mut().zip(b).take(count).for_each(|(a, b)| *a = *b),
            _ => {}
        }
    }
}

/// Which columns a system needs, from what its functions read and write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Masks {
    /// Written by an emitter or initializer, or read as an id.
    pub live: AttributeSet,
    /// Written by anything that runs after creation.
    pub written: AttributeSet,
    /// Read as the value at creation.
    pub initial: AttributeSet,
}

/// The particles of one system.
#[derive(Debug, Clone, Default)]
pub struct Particles {
    count: usize,
    capacity: usize,
    masks: Masks,
    /// Four of each, one per lane, as the engine lays them out: a write that finds no column lands in one of them.
    defaults: Vec<[Cell; 4]>,
    current: Vec<Option<Data>>,
    initial: Vec<Option<Data>>,
    ahead: Option<Vec<Option<Data>>>,
    /// A number for the particle in each place that moves with it; unlike an id, no function sees it or keeps it alive.
    born: Vec<u64>,
    births: u64,
}

impl Particles {
    /// `defaults` gives the value of an attribute nothing sets.
    pub fn new(capacity: usize, masks: Masks, defaults: impl Fn(Attribute) -> Cell) -> Particles {
        let column = |used: AttributeSet, a: Attribute| used.contains(a).then(|| Data::new(a.kind()));
        Particles {
            count: 0,
            capacity,
            masks,
            defaults: Attribute::all().map(|a| [defaults(a); 4]).collect(),
            current: Attribute::all().map(|a| column(masks.live | masks.written, a)).collect(),
            initial: Attribute::all().map(|a| column(masks.live & masks.written & masks.initial, a)).collect(),
            ahead: None,
            born: Vec::new(),
            births: 0,
        }
    }

    /// The attributes that have columns from creation on.
    pub(crate) fn live(&self) -> AttributeSet {
        self.masks.live
    }

    /// Particles alive.
    pub fn len(&self) -> usize {
        self.count
    }

    /// The places up to the end of the last block of four. Operators and forces work on whole blocks, so the places
    /// without a particle change too, and a new particle starts with what is left there.
    pub fn lanes(&self) -> usize {
        self.count.next_multiple_of(4)
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Whether the attribute differs from particle to particle, rather than being the definition's constant.
    pub fn is_stored(&self, a: Attribute) -> bool {
        self.column(a).is_some()
    }

    fn column(&self, a: Attribute) -> Option<&Data> {
        self.current.get(a.index()).and_then(Option::as_ref)
    }

    fn default(&self, a: Attribute, i: usize) -> Cell {
        self.defaults.get(a.index()).map_or(Cell::Float(0.0), |lanes| lanes[i % 4])
    }

    pub fn get(&self, a: Attribute, i: usize) -> Cell {
        match self.column(a) {
            Some(d) => d.get(i).unwrap_or(Cell::zero(a.kind())),
            None => self.default(a, i),
        }
    }

    pub fn float(&self, a: Attribute, i: usize) -> f32 {
        self.get(a, i).float()
    }

    pub fn vector(&self, a: Attribute, i: usize) -> [f32; 3] {
        self.get(a, i).vector()
    }

    pub fn int(&self, a: Attribute, i: usize) -> i32 {
        self.get(a, i).int()
    }

    /// Without a column the value goes to the default of the particle's lane, which every fourth particle shares (`3D770`).
    pub fn set(&mut self, a: Attribute, i: usize, cell: Cell) {
        if let Some(d) = self.current.get_mut(a.index()).and_then(Option::as_mut) {
            d.set(i, cell);
        } else if let Some(lanes) = self.defaults.get_mut(a.index()) {
            lanes[i % 4] = cell;
        }
    }

    pub fn set_float(&mut self, a: Attribute, i: usize, v: f32) {
        self.set(a, i, Cell::Float(v));
    }

    pub fn set_vector(&mut self, a: Attribute, i: usize, v: [f32; 3]) {
        self.set(a, i, Cell::Vector(v));
    }

    /// The value the initializers left.
    pub fn initial(&self, a: Attribute, i: usize) -> Cell {
        if let Some(d) = self.initial.get(a.index()).and_then(Option::as_ref) {
            return d.get(i).unwrap_or(Cell::zero(a.kind()));
        }
        if self.masks.written.contains(a) && !self.masks.live.contains(a) {
            self.default(a, i)
        } else {
            self.get(a, i)
        }
    }

    /// Exchanges two attributes of one kind, and with them what is left in the places after the last block.
    pub fn swap(&mut self, a: Attribute, b: Attribute) {
        if a.kind() == b.kind() && self.is_stored(a) && self.is_stored(b) {
            self.current.swap(a.index(), b.index());
        }
    }

    /// Replaces the value the initializers left. The function must name the attribute in [`Access::live`], `writes` and
    /// `initial`; without all three there is no column for it.
    ///
    /// [`Access::live`]: crate::op::Access::live
    pub fn set_initial(&mut self, a: Attribute, i: usize, cell: Cell) {
        if let Some(d) = self.initial.get_mut(a.index()).and_then(Option::as_mut) {
            d.set(i, cell);
        }
    }

    pub fn initial_float(&self, a: Attribute, i: usize) -> f32 {
        self.initial(a, i).float()
    }

    pub fn initial_vector(&self, a: Attribute, i: usize) -> [f32; 3] {
        self.initial(a, i).vector()
    }

    /// Adds up to `n` particles with values left over from earlier ones; returns the new indices.
    pub(crate) fn create(&mut self, n: usize) -> Range<usize> {
        let first = self.count;
        self.count += n.min(self.capacity.saturating_sub(first));
        self.born.resize(self.born.len().max(self.count), 0);
        for born in &mut self.born[first..self.count] {
            self.births += 1;
            *born = self.births;
        }
        let len = self.count.next_multiple_of(4);
        for d in self.current.iter_mut().chain(&mut self.initial).chain(self.ahead.iter_mut().flatten()).flatten() {
            d.grow(len);
        }
        first..self.count
    }

    /// Gives the new particles the defaults of `set`, ids included. All but vectors go on to the end of the last block of
    /// four, so a fill of ids costs more than it assigns (`1ACC0`).
    pub(crate) fn fill_defaults(&mut self, set: AttributeSet, new: Range<usize>, time: f32, random: &mut Random) {
        for a in (set & (self.masks.live | self.masks.written)).iter() {
            let end = if a.kind() == AttributeKind::Vector { new.end } else { new.end.next_multiple_of(4) };
            for i in new.start..end {
                let cell = match a {
                    Attribute::ID => Cell::Int(random.next_id()),
                    Attribute::CREATION_TIME => Cell::Float(time),
                    _ => self.default(a, 0),
                };
                self.set(a, i, cell);
            }
        }
    }

    pub(crate) fn keep_initial(&mut self, new: Range<usize>) {
        for (current, initial) in self.current.iter().zip(&mut self.initial) {
            if let (Some(c), Some(d)) = (current, initial) {
                new.clone().for_each(|i| {
                    if let Some(cell) = c.get(i) {
                        d.set(i, cell);
                    }
                });
            }
        }
    }

    /// Removes the particles at `killed`, ascending (`4CFB0`).
    pub(crate) fn remove(&mut self, killed: &[usize], keep_order: bool) {
        if keep_order {
            let mut gone = killed.iter().copied().peekable();
            let mut to = 0;
            for from in 0..self.count {
                if gone.next_if_eq(&from).is_some() {
                    continue;
                }
                self.copy(from, to);
                to += 1;
            }
            self.count = to;
            return;
        }
        let mut killed = killed;
        while let [first, rest @ ..] = killed {
            if let [front @ .., last] = killed {
                if last + 1 == self.count {
                    self.count -= 1;
                    killed = front;
                    continue;
                }
            }
            self.count -= 1;
            self.copy(self.count, *first);
            killed = rest;
        }
    }

    pub(crate) fn birth(&self, i: usize) -> u64 {
        self.born.get(i).copied().unwrap_or(0)
    }

    fn copy(&mut self, from: usize, to: usize) {
        if from != to {
            self.born[to] = self.born[from];
            for d in self.current.iter_mut().chain(&mut self.initial).chain(self.ahead.iter_mut().flatten()).flatten() {
                d.copy(from, to);
            }
        }
    }

    /// Keeps the state before a step that runs past the frame, for drawing between the two.
    pub(crate) fn save_ahead(&mut self) {
        let count = self.count;
        let current = &self.current;
        let ahead = self.ahead.get_or_insert_with(|| {
            let len = count.next_multiple_of(4);
            Attribute::all()
                .zip(current)
                .map(|(a, c)| {
                    c.as_ref().map(|_| {
                        let mut d = Data::new(a.kind());
                        d.grow(len);
                        d
                    })
                })
                .collect()
        });
        for (old, now) in ahead.iter_mut().zip(current) {
            if let (Some(old), Some(now)) = (old, now) {
                old.copy_front(now, count);
            }
        }
    }

    pub(crate) fn drop_ahead(&mut self) {
        self.ahead = None;
    }

    /// The value before the last step, when that step ran past the frame.
    pub(crate) fn before(&self, a: Attribute, i: usize) -> Option<Cell> {
        let columns = self.ahead.as_ref()?;
        Some(columns.get(a.index()).and_then(Option::as_ref).map_or(self.default(a, i), |d| d.get(i).unwrap_or(Cell::zero(a.kind()))))
    }

    /// Finds the parent's particles again by the ids kept of them. One that is gone leaves its last index (`3712C`).
    pub(crate) fn follow(&mut self, parent: &Particles) {
        if self.is_empty() || !self.is_stored(Attribute::PARENT_ID) || !self.is_stored(Attribute::PARENT_INDEX) {
            return;
        }
        // Ids repeat; the first counts.
        let places: HashMap<i32, usize> = (0..parent.len()).rev().map(|i| (parent.int(Attribute::ID, i), i)).collect();
        for i in 0..self.count {
            let id = self.int(Attribute::PARENT_ID, i);
            if id == PARENT_GONE {
                continue;
            }
            match places.get(&id) {
                Some(place) => self.set(Attribute::PARENT_INDEX, i, Cell::Int(*place as i32)),
                None => self.set(Attribute::PARENT_ID, i, Cell::Int(PARENT_GONE)),
            }
        }
    }

    pub(crate) fn remove_all(&mut self) {
        self.count = 0;
    }

    pub(crate) fn clear(&mut self) {
        self.remove_all();
        self.ahead = None;
    }
}

const _: () = assert!(ATTRIBUTES <= 64);

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::tables::Tables;

    fn particles(ids: &[i32]) -> Particles {
        let live = Attribute::ID.set() | Attribute::RADIUS.set();
        let masks = Masks { live, written: Attribute::RADIUS.set(), initial: Attribute::RADIUS.set() };
        let mut p = Particles::new(100, masks, |a| Cell::zero(a.kind()));
        for (i, id) in p.create(ids.len()).zip(ids) {
            p.set(Attribute::ID, i, Cell::Int(*id));
            p.set_float(Attribute::RADIUS, i, *id as f32);
        }
        p.keep_initial(0..ids.len());
        p
    }

    fn ids(p: &Particles) -> Vec<i32> {
        (0..p.len())
            .map(|i| {
                assert_eq!(p.initial_float(Attribute::RADIUS, i), p.int(Attribute::ID, i) as f32);
                p.int(Attribute::ID, i)
            })
            .collect()
    }

    #[test]
    fn the_last_particle_fills_the_hole() {
        for (killed, left) in [
            (&[1][..], &[0, 5, 2, 3, 4][..]),
            (&[0, 5], &[4, 1, 2, 3]),
            (&[1, 3], &[0, 5, 2, 4]),
            (&[3, 4, 5], &[0, 1, 2]),
            (&[0, 3, 4], &[5, 1, 2]),
            (&[0, 1, 2, 3, 4, 5], &[]),
            (&[], &[0, 1, 2, 3, 4, 5]),
        ] {
            let mut p = particles(&[0, 1, 2, 3, 4, 5]);
            p.remove(killed, false);
            assert_eq!(ids(&p), left, "{killed:?}");
        }
    }

    #[test]
    fn order_can_be_kept() {
        let mut p = particles(&[0, 1, 2, 3, 4, 5]);
        p.remove(&[1, 4], true);
        assert_eq!(ids(&p), [0, 2, 3, 5]);
    }

    // 1ACC0
    #[test]
    fn a_fill_burns_ids_to_the_end_of_the_block() {
        let mut p = particles(&[]);
        let mut r = Random::new(Arc::new(Tables::substitute()), 0);
        for n in [3, 2] {
            let new = p.create(n);
            p.fill_defaults(Attribute::ID.set(), new, 0.0, &mut r);
        }
        assert_eq!((0..5).map(|i| p.int(Attribute::ID, i)).collect::<Vec<_>>(), [0, 1, 2, 4, 5]);
        assert_eq!(r.id_counter(), 9);
    }

    #[test]
    fn creation_stops_at_the_capacity() {
        let mut p = Particles::new(3, Masks::default(), |a| Cell::zero(a.kind()));
        assert_eq!(p.create(2), 0..2);
        assert_eq!(p.create(usize::MAX), 2..3);
        assert_eq!(p.create(1), 3..3);
    }

    // 3D770
    #[test]
    fn every_fourth_particle_shares_what_an_unstored_attribute_is_set_to() {
        let mut p = particles(&[7, 8, 9, 10, 11]);
        assert_eq!(p.float(Attribute::ALPHA, 0), 0.0);
        p.set_float(Attribute::ALPHA, 0, 3.0);
        assert_eq!([0, 1, 4].map(|i| p.float(Attribute::ALPHA, i)), [3.0, 0.0, 3.0]);
        assert!(!p.is_stored(Attribute::ALPHA));
    }

    #[test]
    fn each_particle_has_its_own_new_initial_value() {
        let mut p = particles(&[1, 2, 3, 4, 5]);
        p.set_initial(Attribute::RADIUS, 0, Cell::Float(9.0));
        assert_eq!([0, 1, 4].map(|i| p.initial_float(Attribute::RADIUS, i)), [9.0, 2.0, 5.0]);
        assert_eq!(p.float(Attribute::RADIUS, 0), 1.0);
    }

    // 1ACC0
    #[test]
    fn a_fill_goes_on_to_the_end_of_the_block_except_for_vectors() {
        let set = Attribute::ALPHA.set() | Attribute::POSITION.set();
        let mut p = Particles::new(8, Masks { live: set, ..Masks::default() }, |a| match a.kind() {
            AttributeKind::Vector => Cell::Vector([0.5; 3]),
            _ => Cell::Float(0.5),
        });
        let new = p.create(1);
        p.fill_defaults(set, new, 0.0, &mut Random::new(Arc::new(Tables::substitute()), 0));
        assert_eq!((p.lanes(), p.float(Attribute::ALPHA, 3)), (4, 0.5));
        assert_eq!([0, 1].map(|i| p.vector(Attribute::POSITION, i)), [[0.5; 3], [0.0; 3]]);
    }

    #[test]
    fn initial_of_an_uninitialized_written_attribute_is_the_default() {
        let masks = Masks { live: AttributeSet::EMPTY, written: Attribute::ALPHA.set(), initial: Attribute::ALPHA.set() };
        let mut p = Particles::new(4, masks, |_| Cell::Float(0.5));
        p.create(1);
        p.set_float(Attribute::ALPHA, 0, 0.1);
        assert_eq!((p.float(Attribute::ALPHA, 0), p.initial_float(Attribute::ALPHA, 0)), (0.1, 0.5));
    }
}
