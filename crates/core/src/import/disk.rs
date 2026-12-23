//! How much of the disk what comes in may take.

use super::Old;
use crate::{
    error::{Result, refuse},
    update,
};
use std::io::{self, ErrorKind};

/// What the disk keeps free for everything else, whoever asks.
const ROOM: u64 = 200 << 20;
/// What it keeps free, or a twentieth of it if that is more, from what nobody waits for.
const SPARE: u64 = 5 << 30;

impl Old {
    /// Whether the disk has room for what nobody waits for.
    pub(super) fn has_spare(&self) -> bool {
        let chosen = update::debug("BOITE_SPARE_DISK").and_then(|bytes| bytes.parse().ok());
        let spare = |total: u64| chosen.unwrap_or(SPARE.max(total / 20));
        host::room(&self.app.dir).is_none_or(|(free, total)| free >= spare(total))
    }

    pub(super) fn room(&self) -> Result<()> {
        if host::room(&self.app.dir).is_some_and(|(free, _)| free < ROOM) {
            refuse!(
                "The disk is full, so what was said before in your conversations cannot come in. Free {} MB, and it does.",
                ROOM >> 20
            );
        }
        Ok(())
    }
}

/// Whether the disk takes nothing more, which is no fault of what was to be written.
pub fn is_full(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::ReadOnlyFilesystem)
}
