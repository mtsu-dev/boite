//! The conversations of a project that a person took off the list. They leave `threads` as deleted ones do, so nothing
//! has to know that they exist, but nothing forgets them: they come back with the folder, each as it was.

use super::{
    archive,
    away::{leave, removed},
    new::created,
    tidy, updated,
};
use crate::{error::Result, import, mochis, panel_apps, store::Tx};
use api::{
    ProjectId, ThreadId,
    threads::{ArchiveParams, Thread},
    trash::DeletionsUpdated,
};

/// Puts them away, and gives those that were open.
pub fn shelve(tx: &mut Tx, project: ProjectId) -> Result<Vec<ThreadId>> {
    let open = tx.all("SELECT id FROM threads WHERE project = ?1 AND NOT archived", [project], |row| row.get(0))?;
    for &thread_id in &open {
        // An incognito one is gone for good now, and those it started with it.
        if tx.find::<Thread>(thread_id)?.is_some_and(|thread| !thread.archived) {
            archive(tx, ArchiveParams { thread_id, archived: Some(true), only_if_idle: false })?;
        }
    }
    for thread in tx.rows::<Thread>("WHERE project = ?1 ORDER BY rowid", [project])? {
        let was_open = open.contains(&thread.id);
        let kept = leave(tx, &thread, "Project removed")?;
        // Who shows it hears that it was archived before it hears that it is gone.
        if let Some(json) = tx.take_change(thread.id).filter(|_| was_open) {
            tx.emit(&updated(&json, None));
        }
        tx.execute("INSERT INTO shelved (id, data) VALUES (?1, ?2)", (thread.id, serde_json::to_string(&kept)?))?;
        removed(tx, thread.id, Some(true))?;
    }
    let deleted = "SELECT id, data, root, at FROM trash WHERE data ->> 'projectId' = ?1 ORDER BY rowid";
    tx.execute(&format!("INSERT INTO shelved (id, data, root, at) {deleted}"), [project])?;
    tx.execute("DELETE FROM trash WHERE data ->> 'projectId' = ?1", [project])?;
    tx.emit(&DeletionsUpdated {});
    Ok(open)
}

/// Brings them back, those that were deleted to be offered again.
pub fn unshelve(tx: &mut Tx, project: ProjectId, open: &[ThreadId]) -> Result<()> {
    let sql = "SELECT data FROM shelved WHERE project = ?1 AND root IS NULL ORDER BY rowid";
    let threads = tx.all(sql, [project], |row| row.get::<_, String>(0))?;
    let deleted = "SELECT id, data, root, at FROM shelved WHERE project = ?1 AND root IS NOT NULL ORDER BY rowid";
    tx.execute(&format!("INSERT INTO trash (id, data, root, at) {deleted}"), [project])?;
    tx.execute("DELETE FROM shelved WHERE project = ?1", [project])?;
    for thread in threads {
        let thread: Thread = serde_json::from_str(&thread)?;
        tx.put(&thread)?;
        panel_apps::bring_back(tx, thread.id)?;
        mochis::back_on_desks(tx, thread.id)?;
        created(tx, &thread)?;
        import::wake(tx, thread.id)?;
    }
    tx.emit(&DeletionsUpdated {});
    for &thread_id in open {
        if tx.find::<Thread>(thread_id)?.is_some() {
            archive(tx, ArchiveParams { thread_id, archived: Some(false), only_if_idle: false })?;
        }
    }
    tidy::hasten(tx)
}
