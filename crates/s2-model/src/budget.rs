//! Decoded bytes counted against the buffer limit of one call.

use crate::error::{Error, Result};

pub(crate) struct Budget {
    used: u64,
    limit: u64,
}

impl Budget {
    pub(crate) fn new(limit: u64) -> Self {
        Budget { used: 0, limit }
    }

    pub(crate) fn limit(&self) -> u64 {
        self.limit
    }

    /// Counts `bytes`, before they are allocated.
    pub(crate) fn charge(&mut self, bytes: u64) -> Result<()> {
        let need = self.used.saturating_add(bytes);
        if need > self.limit {
            return Err(Error::TooLarge { need, limit: self.limit });
        }
        self.used = need;
        Ok(())
    }
}
