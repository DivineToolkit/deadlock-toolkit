//! The heap one decode may use, derived from the length of the block as received.

use crate::error::{Error, Result};

// Every block gets at least this much, so tiny blocks never hit the budget.
pub(crate) const FLOOR: u64 = 1 << 20;
// Bytes of decoded heap per input byte; the corpus peaks far lower.
pub(crate) const PER_INPUT_BYTE: u64 = 4096;
/// The most heap one decode may use by default, whatever the block's length; the largest game block needs 66 MiB.
pub const MAX: u64 = 256 << 20;

/// Heap charged so far against a fixed limit; charges never exceed the limit.
#[derive(Debug)]
pub(crate) struct Budget {
    limit: u64,
    used: u64,
}

impl Budget {
    pub(crate) fn for_block(len: usize) -> Self {
        Budget::with_limit((len as u64).saturating_mul(PER_INPUT_BYTE).saturating_add(FLOOR).min(MAX))
    }

    /// The caller's own limit when given, else the length-derived default.
    pub(crate) fn for_options(len: usize, max_heap_bytes: Option<u64>) -> Self {
        max_heap_bytes.map_or_else(|| Budget::for_block(len), Budget::with_limit)
    }

    pub(crate) fn with_limit(limit: u64) -> Self {
        Budget { limit, used: 0 }
    }

    #[cfg(test)]
    pub(crate) fn limit(&self) -> u64 {
        self.limit
    }

    #[cfg(test)]
    pub(crate) fn used(&self) -> u64 {
        self.used
    }

    pub(crate) fn charge(&mut self, bytes: u64) -> Result<()> {
        match self.used.checked_add(bytes) {
            Some(used) if used <= self.limit => {
                self.used = used;
                Ok(())
            }
            _ => Err(Error::TooLarge { what: "decoded heap bytes", value: self.used.saturating_add(bytes), limit: self.limit }),
        }
    }

    /// Charges `n` values of type `T`.
    pub(crate) fn items<T>(&mut self, n: usize) -> Result<()> {
        self.charge((n as u64).saturating_mul(std::mem::size_of::<T>() as u64))
    }
}

/// An empty vector with room for exactly `n` items; allocation failure is an error.
pub(crate) fn vec_for<T>(n: usize, what: &'static str) -> Result<Vec<T>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| Error::Alloc { what, bytes: (n as u64).saturating_mul(std::mem::size_of::<T>() as u64) })?;
    Ok(v)
}

/// `n` zero bytes.
pub(crate) fn zeroed(n: usize, what: &'static str) -> Result<Vec<u8>> {
    let mut v = vec_for(n, what)?;
    v.resize(n, 0);
    Ok(v)
}

pub(crate) fn copy(src: &[u8], what: &'static str) -> Result<Vec<u8>> {
    let mut v = vec_for(src.len(), what)?;
    v.extend_from_slice(src);
    Ok(v)
}

pub(crate) fn string(src: &str, what: &'static str) -> Result<String> {
    let mut s = String::new();
    s.try_reserve_exact(src.len()).map_err(|_| Error::Alloc { what, bytes: src.len() as u64 })?;
    s.push_str(src);
    Ok(s)
}

/// Room for `more` bytes after the end of `v`, growing geometrically but never past `cap`.
pub(crate) fn grow(v: &mut Vec<u8>, more: usize, cap: usize, what: &'static str) -> Result<()> {
    let need = v.len().checked_add(more).filter(|&n| n <= cap).ok_or(Error::TooLarge {
        what,
        value: (v.len() as u64).saturating_add(more as u64),
        limit: cap as u64,
    })?;
    if need > v.capacity() {
        let target = v.capacity().saturating_mul(2).clamp(need, cap);
        v.try_reserve_exact(target - v.len()).map_err(|_| Error::Alloc { what, bytes: target as u64 })?;
    }
    Ok(())
}
