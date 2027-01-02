//! How long conversations stay is [one choice](ConversationStorage), where there were three settings of days and modes.
//! Whoever set those and never chose has what comes nearest and keeps nothing for less long than before.

use crate::{
    error::Result,
    store::{Db, Tx},
    threads, transcripts,
};
use api::{
    Time,
    rules::{SyncKey, Whole},
    settings::{
        ConversationStorage, KeepWhen, Settings, StorageCleanup, TranscriptMode, TranscriptPolicy, TranscriptStorage,
    },
    trash::DeletionsUpdated,
};
use std::time::Duration;

pub const NAME: &str = "conversationStorage";
pub const CLEANUP: &str = "storageCleanup";
/// The settings that it took the place of.
pub const OLDER: [&str; 3] = ["threadDoneRetentionDays", "threadDeletionRetentionDays", "transcriptStorage"];
const MONTH: u32 = 30;
/// The Boite before this one has the same under this name.
pub const TURNED: &str = "thirty-days";

/// For whoever chose what to clean in words that this version cannot read. Its own rules may delete what they keep.
pub fn no_cleanup() -> StorageCleanup {
    StorageCleanup {
        worktree_keep_when: KeepWhen::AnyLocalFiles,
        worktree_idle_days: Whole(0),
        ..StorageCleanup::default()
    }
}

/// When this machine last turned from keeping everything to thirty days. Whatever was in the trash by then stays for as
/// long after it: a choice made by mistake erases nothing that day.
pub fn turned(db: &Db) -> Result<Time> {
    db.document(TURNED)
}

/// Whatever had it turn: the person, the machine that this one follows, an older app or an older Boite.
pub fn changed(tx: &mut Tx, before: &Settings, now: &Settings) -> Result<()> {
    let turn = (before.conversation_storage, now.conversation_storage);
    if turn == (ConversationStorage::Persistent, ConversationStorage::ThirtyDays) {
        let at = tx.now;
        tx.put_document(TURNED, &at)?;
    }
    if turn.0 != turn.1 {
        // When each of the deleted ones is erased goes by it.
        tx.emit(&DeletionsUpdated {});
    }
    Ok(())
}

/// Whether this machine has the choice for itself, whatever the one it follows says.
pub fn is_own(settings: &Settings) -> bool {
    settings.sync_overrides.0.iter().any(|key| key.0 == NAME || OLDER.contains(&&*key.0))
}

/// The person chose, here or for all the machines that follow one.
pub fn chosen(tx: &mut Tx) -> Result<()> {
    threads::hasten(tx)?;
    transcripts::chosen(tx, Duration::ZERO)
}

/// Has the older settings say what the choice does, and finds the choice in them for whoever never made it.
pub fn settle(settings: &mut Settings, is_chosen: bool) {
    if !is_chosen {
        settings.conversation_storage = nearest(settings);
    }
    // What was done with the files of agents was for each machine to say, and none followed another in it.
    let is_own = !is_chosen
        && settings.transcript_storage.is_some()
        && settings.conversation_storage == ConversationStorage::Persistent;
    let days = match settings.conversation_storage {
        ConversationStorage::Persistent => None,
        ConversationStorage::ThirtyDays => Some(Whole(MONTH)),
    };
    settings.thread_done_retention_days = days.unwrap_or(Whole(0));
    settings.thread_deletion_retention_days = days.unwrap_or(Whole(0));
    settings.transcript_storage = settings.transcript_storage.take().map(|kept| TranscriptStorage {
        custom: Some(TranscriptPolicy {
            idle_compact_days: idle(&kept),
            deleted_erase_days: days,
            ..TranscriptPolicy::default()
        }),
        mode: TranscriptMode::Custom,
        unlinked: false,
    });
    // A machine that had one of them for itself has the choice for itself.
    let own = &mut settings.sync_overrides.0;
    let many = own.len();
    own.retain(|key| !OLDER.contains(&&*key.0));
    if (is_own || own.len() < many) && own.iter().all(|key| key.0 != NAME) {
        own.push(SyncKey(NAME.into()));
    }
}

/// Thirty days only for whom all of it left as soon as that, or sooner. The machines that follow this one had its days and
/// not what it did with the files of agents: both have to say so.
fn nearest(settings: &Settings) -> ConversationStorage {
    let usual = Some(settings.thread_deletion_retention_days).filter(|days| days.0 > 0);
    let erased = settings.transcript_storage.as_ref().map_or(usual, |kept| match kept.mode {
        TranscriptMode::Delete => Some(Whole(7)),
        TranscriptMode::Classic | TranscriptMode::Storage => None,
        TranscriptMode::Custom => kept.custom.map_or(usual, |custom| custom.deleted_erase_days),
    });
    let is_done_soon = (1..=MONTH).contains(&settings.thread_done_retention_days.0);
    if is_done_soon && [usual, erased].iter().all(|days| days.is_some_and(|days| days.0 <= MONTH)) {
        ConversationStorage::ThirtyDays
    } else {
        ConversationStorage::Persistent
    }
}

/// After how many days without a word the files that its agents have of an open conversation were packed.
fn idle(kept: &TranscriptStorage) -> Option<Whole<0, 3650>> {
    match kept.mode {
        TranscriptMode::Storage => Some(Whole(MONTH)),
        TranscriptMode::Custom => kept.custom.and_then(|custom| custom.idle_compact_days),
        TranscriptMode::Delete | TranscriptMode::Classic => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConversationStorage::{Persistent, ThirtyDays};
    use serde_json::{Value, json};

    fn settled(kept: Value) -> Settings {
        let is_chosen = kept.get(NAME).is_some();
        let mut settings = serde_json::from_value(kept).unwrap();
        settle(&mut settings, is_chosen);
        settings
    }

    #[test]
    fn nobody_who_never_chose_loses_more_than_before() {
        let custom = |erase: Value| {
            let days = json!({
                "idleCompactDays": 9, "deletedCompactDays": 0, "deletedEraseDays": erase, "imagesEraseDays": 1
            });
            json!({ "mode": "custom", "custom": days })
        };
        for (kept, expected) in [
            (json!({}), ThirtyDays),
            (json!({ "threadDoneRetentionDays": 3, "threadDeletionRetentionDays": 30 }), ThirtyDays),
            (json!({ "threadDoneRetentionDays": 0 }), Persistent),
            (json!({ "threadDoneRetentionDays": 31 }), Persistent),
            (json!({ "threadDeletionRetentionDays": 0 }), Persistent),
            (json!({ "threadDeletionRetentionDays": 90 }), Persistent),
            (json!({ "transcriptStorage": { "mode": "delete" } }), ThirtyDays),
            (json!({ "transcriptStorage": { "mode": "delete" }, "threadDeletionRetentionDays": 0 }), Persistent),
            (json!({ "transcriptStorage": { "mode": "classic" } }), Persistent),
            (json!({ "transcriptStorage": { "mode": "storage" } }), Persistent),
            (json!({ "transcriptStorage": { "mode": "custom" } }), ThirtyDays),
            (json!({ "transcriptStorage": custom(json!(20)) }), ThirtyDays),
            (json!({ "transcriptStorage": custom(json!(31)) }), Persistent),
            (json!({ "transcriptStorage": custom(json!(null)) }), Persistent),
        ] {
            assert_eq!(settled(kept.clone()).conversation_storage, expected, "{kept}");
        }
    }

    #[test]
    fn the_older_settings_say_what_the_choice_does() {
        let days = |settings: &Settings| {
            let erased = settings.transcript_storage.as_ref().map(|kept| kept.custom.unwrap().deleted_erase_days);
            (settings.thread_done_retention_days.0, settings.thread_deletion_retention_days.0, erased)
        };
        let older =
            json!({ "threadDoneRetentionDays": 3, "transcriptStorage": { "mode": "storage", "unlinked": true } });
        let mut kept = settled(older.clone());
        assert_eq!(days(&kept), (0, 0, Some(None)));
        let packs = kept.transcript_storage.clone().unwrap();
        assert_eq!((packs.custom.unwrap().idle_compact_days, packs.unlinked), (Some(Whole(30)), false));
        settle(&mut kept, false);
        assert_eq!(days(&kept), (0, 0, Some(None)), "it finds the same in what it wrote");

        let mut chosen = older;
        chosen[NAME] = json!("thirty-days");
        assert_eq!(days(&settled(chosen)), (30, 30, Some(Some(Whole(30)))));
        assert_eq!(days(&settled(json!({ NAME: "persistent" }))), (0, 0, None));
    }

    #[test]
    fn a_machine_that_kept_one_of_them_for_itself_keeps_the_choice() {
        let own = |keys: Value| {
            let own = settled(json!({ "syncOverrides": keys })).sync_overrides.0;
            own.into_iter().map(|key| key.0).collect::<Vec<_>>()
        };
        assert_eq!(own(json!(["focusGuard", "threadDoneRetentionDays", OLDER[1]])), ["focusGuard", NAME]);
        assert_eq!(own(json!([NAME, "threadDoneRetentionDays"])), [NAME]);
        assert_eq!(own(json!(["focusGuard"])), ["focusGuard"]);
    }

    /// What was done with the files of agents was no business of the machine that it follows: that one erases after thirty
    /// days unless told otherwise.
    #[test]
    fn a_machine_that_kept_everything_by_itself_goes_on_doing_so() {
        let own = |mode: &str, more: Value| {
            let mut kept = json!({ "threadDoneRetentionDays": 3, "transcriptStorage": { "mode": mode } });
            kept.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            settled(kept).sync_overrides.0.into_iter().map(|key| key.0).collect::<Vec<_>>()
        };
        assert_eq!(own("storage", json!({})), [NAME]);
        assert_eq!(own("delete", json!({})), [""; 0]);
        assert_eq!(own("storage", json!({ NAME: "persistent" })), [""; 0], "whoever chose says it themselves");
        let mut kept = settled(json!({ "transcriptStorage": { "mode": "classic" } }));
        settle(&mut kept, false);
        assert_eq!(kept.sync_overrides.0.len(), 1, "it says so once");
    }
}
