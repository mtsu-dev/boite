//! What stays on the disk, where and for how long.

use crate::{
    is_false, none,
    rules::{Folder, FolderName, Items, Whole},
};
use serde::{Deserialize, Serialize};

/// What becomes of a conversation that nobody needs any more.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConversationStorage {
    /// What was said in it is never erased by itself.
    Persistent,
    /// One that is done is deleted after 30 days, and one that was deleted is erased 30 days later.
    ThirtyDays,
}

/// How an older version kept the files that agents have of old conversations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranscriptStorage {
    pub mode: TranscriptMode,
    /// Kept when another mode is picked.
    #[serde(default, skip_serializing_if = "none")]
    pub custom: Option<TranscriptPolicy>,
    /// What no conversation uses is packed by itself once idle, in the folders of the person's own logins too.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unlinked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TranscriptMode {
    Delete,
    Classic,
    Storage,
    Custom,
}

/// Days before each step. `null` never takes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TranscriptPolicy {
    pub idle_compact_days: Option<Whole<0, 3650>>,
    pub deleted_compact_days: Option<Whole<0, 3650>>,
    pub deleted_erase_days: Option<Whole<0, 3650>>,
    pub images_erase_days: Option<Whole<0, 3650>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "mode")]
pub enum WorktreeStorage {
    /// Inside each project.
    Project { directory: Option<Folder> },
    /// All of them in one folder.
    Shared { directory: Folder },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct StorageCleanup {
    pub worktree_keep_when: KeepWhen,
    /// Zero never cleans one.
    pub worktree_idle_days: Whole<0, 3650>,
    pub scratch_folders: Items<Folder, 16>,
    pub scratch_after_days: Whole<1, 3650>,
    /// The names of the folders that stay.
    pub scratch_keep: Items<FolderName, 500>,
}

impl Default for StorageCleanup {
    fn default() -> Self {
        Self {
            worktree_keep_when: KeepWhen::UncommittedChanges,
            worktree_idle_days: Whole(14),
            scratch_folders: Items::default(),
            scratch_after_days: Whole(7),
            scratch_keep: Items::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeepWhen {
    UncommittedChanges,
    AnyLocalFiles,
}
