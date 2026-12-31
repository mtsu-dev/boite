//! Incognito conversations: in the drafts, in a folder of ours that nobody browses, and gone for good once they are put
//! away or their core ends.

use crate::{
    App,
    error::{Result, log, refuse},
    router::Ctx,
    store::{Db, Tx},
    threads,
};
use api::{
    ThreadId,
    projects::{Project, ProjectKind},
    threads::{CreateParams, Thread},
};
use host::task::{Task, spawn_blocking};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::sleep;

/// How long the processes of a conversation have to leave its files. What they still hold of its folder goes at the next
/// start.
pub const LEAVE: Duration = Duration::from_millis(500);

/// Where their folders are, and all that goes with them when a core starts.
pub fn root(app: &App) -> PathBuf {
    app.dir.join("incognito")
}

/// Makes the folder of a new one, which has its name.
pub fn folder(app: &App, project: &Project, asked: &CreateParams, thread: ThreadId) -> Result<String> {
    if project.kind != Some(ProjectKind::Drafts) {
        refuse!(
            { "projectId": project.id, "field": "incognito", "expected": "the drafts project" },
            "an incognito conversation starts in the drafts project only"
        );
    }
    if asked.cwd.as_ref().is_some_and(|cwd| !cwd.is_empty()) {
        refuse!(
            { "field": "cwd", "expected": "absent with incognito" },
            "incognito and cwd exclude each other: an incognito conversation works in a folder the core makes"
        );
    }
    let folder = root(app).join(thread.to_string());
    fs::create_dir_all(&folder)?;
    Ok(folder.to_string_lossy().into())
}

/// Whether a folder is of an incognito conversation, and so ours to erase.
fn is_ours(app: &App, folder: &Path) -> bool {
    folder.parent() == Some(&root(app))
}

/// The folders of the open conversations.
const FOLDERS: &str = "SELECT id, data ->> 'cwd' FROM threads INDEXED BY threads_folder WHERE NOT archived";

/// An open conversation that works in a folder, and is none of a family.
fn holder(db: &Db, folder: &str, family: &[ThreadId]) -> Result<Option<ThreadId>> {
    let others = db.all(FOLDERS, [], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    let is_in = |(id, cwd): &(ThreadId, String)| !family.contains(id) && Path::new(cwd).starts_with(folder);
    Ok(others.into_iter().find(is_in).map(|(id, _)| id))
}

/// Refuses to erase one while another conversation works in its folder.
pub fn refuse_shared(db: &Db, thread: &Thread, family: &[ThreadId]) -> Result<()> {
    if let Some(id) = holder(db, &thread.cwd, family)? {
        let title = db.get::<Thread>(id)?.title;
        refuse!(
            {
                "path": thread.cwd,
                "threadId": id,
                "threadTitle": title,
                "field": "path",
                "expected": "a folder no other conversation uses",
            },
            "thread \"{title}\" ({id}) works there: archive it first ({})", thread.cwd
        );
    }
    Ok(())
}

/// Erases the folder of one that is gone before whoever put it away is answered. What a process still holds is for
/// [`erase`].
async fn erase_first(app: &'static App, folder: &str) {
    let folder = PathBuf::from(folder);
    if is_ours(app, &folder) {
        let _ = threads::erase_folder(folder).await;
    }
}

/// Does what may put a conversation away for good, and has its folder gone before anybody hears of it.
pub async fn folder_first<T>(ctx: Ctx, id: ThreadId, change: impl FnOnce(&mut Tx) -> Result<T>) -> Result<T> {
    let before = ctx.app.read(|view| view.find::<Thread>(id))?;
    let done = ctx.app.write_for(ctx.caller, Some(ctx.client), change)?;
    if let Some(before) = before.filter(|before| before.incognito)
        && ctx.app.read(|view| view.find::<Thread>(id))?.is_none()
    {
        erase_first(ctx.app, &before.cwd).await;
    }
    Ok(done)
}

/// Erases the folder of one that is gone, and never another.
pub fn erase(app: &'static App, folder: String) {
    let folder = PathBuf::from(folder);
    if !is_ours(app, &folder) {
        return;
    }
    host::task::spawn(async move {
        sleep(LEAVE).await;
        if let Err(error) = threads::erase_folder(folder).await {
            log!("an incognito folder stays until the next start: {error:?}");
        }
    });
}

/// A core starts or ends: none is left.
pub fn forget_all(app: &'static App) {
    if let Err(error) = app.write(threads::erase_incognito) {
        log!("incognito conversations: {error:?}");
    }
}

/// Erases their folders, behind the start, which waits for no agent to leave.
pub fn erase_all(app: &App) -> Task<()> {
    let root = root(app);
    spawn_blocking(move || {
        if let Err(error) = host::remove_folder(&root) {
            log!("incognito folders: {error}");
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_works_in_a_folder_is_found_without_opening_a_conversation() {
        let db = Db::empty();
        let put = |archived: bool, cwd: &str| {
            let (id, row) = (ThreadId::new(), serde_json::json!({ "archived": archived, "cwd": cwd }));
            db.all("INSERT INTO threads (id, data) VALUES (?1, ?2)", (id, row.to_string()), |_| Ok(())).unwrap();
            id
        };
        let family = [put(false, "/in/one"), put(false, "/in/one/deeper")];
        put(false, "/in/one-more");
        put(false, "/in");
        put(true, "/in/one");
        assert_eq!(holder(&db, "/in/one", &family).unwrap(), None);
        let other = put(false, "/in/one//here/");
        assert_eq!(holder(&db, "/in/one", &family).unwrap(), Some(other));
        assert!(!db.opens(FOLDERS, "threads"), "{}", db.plan(FOLDERS));
    }
}
