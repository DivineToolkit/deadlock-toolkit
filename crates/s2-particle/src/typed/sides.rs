//! Which initializers of a system below behavior version 6 are before the position up to which the engine skips those that
//! set nothing new, through changes of the list.

/// The side each initializer was on when it last left the position itself. In place the position tells the side; once it
/// is elsewhere, nothing in the file does, and only this brings it back to the side it was on.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sides {
    /// The position these belong to; another one means it was set by hand.
    limit: usize,
    was_before: Vec<Option<bool>>,
}

impl Sides {
    /// For a list of `len` whose position is `limit` now.
    pub(super) fn at(mut self, limit: usize, len: usize) -> Sides {
        if self.limit != limit || self.was_before.len() != len {
            self = Sides { limit, was_before: vec![None; len] };
        }
        self
    }

    pub(super) fn limit(&self) -> usize {
        self.limit
    }

    /// The one at `from` goes to `to`; the position stays between the same others. On it, the one moved takes the side it
    /// left there, or keeps the one it has.
    pub(super) fn shift(&mut self, from: usize, to: usize) {
        let before = from < self.limit;
        // The position among the others alone.
        let limit = self.limit - usize::from(before);
        let was = match from == limit {
            true => Some(before),
            false => self.was_before.get(from).copied().flatten(),
        };
        self.remove(from);
        self.insert(to, was.or(Some(before)));
        if let Some(w) = self.was_before.get_mut(to) {
            *w = was;
        }
    }

    pub(super) fn remove(&mut self, at: usize) {
        self.limit -= usize::from(at < self.limit);
        if at < self.was_before.len() {
            self.was_before.remove(at);
        }
    }

    /// One more at `at`, on the side `before` when that is the position itself, else after it.
    pub(super) fn insert(&mut self, at: usize, before: Option<bool>) {
        self.limit += usize::from(at < self.limit || (at == self.limit && before == Some(true)));
        self.was_before.insert(at.min(self.was_before.len()), None);
    }
}
