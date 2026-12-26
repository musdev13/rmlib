//! Progress and cancellation of backups and restores.

use std::cell::Cell;

use super::error::WorldError;
use crate::core::cancellation::CancellationToken;

/// In bytes. A backup also reads its archive back, so `total` is twice the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct WorldProgress {
    pub done: u64,
    pub total: u64,
}

impl WorldProgress {
    pub fn percent(&self) -> u8 {
        self.parts(100) as u8
    }

    fn parts(&self, of: u128) -> u128 {
        u128::from(self.done) * of / u128::from(self.total.max(1))
    }
}

pub(super) struct Work<'a> {
    cancellation: CancellationToken,
    on_progress: &'a dyn Fn(WorldProgress),
    done: Cell<u64>,
    total: Cell<u64>,
    /// The thousandths that were told last.
    told: Cell<u128>,
}

impl<'a> Work<'a> {
    pub fn new(cancellation: &CancellationToken, on_progress: &'a dyn Fn(WorldProgress)) -> Self {
        Self {
            cancellation: cancellation.clone(),
            on_progress,
            done: Cell::new(0),
            total: Cell::new(0),
            told: Cell::new(0),
        }
    }

    /// Only the first call counts: a restore has counted the backup it makes already.
    pub fn expect(&self, bytes: u64) {
        if self.total.get() == 0 {
            self.total.set(bytes);
        }
    }

    pub fn advance(&self, bytes: u64) -> Result<(), WorldError> {
        self.check()?;
        let total = self.total.get();
        // A file can have grown meanwhile
        let done = self.done.get().saturating_add(bytes).min(total);
        self.done.set(done);
        let progress = WorldProgress { done, total };
        let parts = progress.parts(1000);
        if parts != self.told.replace(parts) {
            (self.on_progress)(progress);
        }
        Ok(())
    }

    pub fn check(&self) -> Result<(), WorldError> {
        match self.cancellation.is_cancelled() {
            true => Err(WorldError::Cancelled),
            false => Ok(()),
        }
    }
}

impl Work<'static> {
    pub fn silent() -> Self {
        Self::new(&CancellationToken::new(), &|_| {})
    }
}
