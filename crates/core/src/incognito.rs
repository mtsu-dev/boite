//! Incognito conversations: in the drafts, in a folder of ours that nobody browses, and gone for good once they are put
//! away or their core ends.

use crate::{
    App, Caller,
    error::{Error, Result, log, refuse},
    hub::ClientId,
    router::Ctx,
    store::{Db, Tx},
    threads,
};
use api::{
    SessionId, ThreadId,
    devices::Role,
    projects::{Project, ProjectKind},
    threads::{CreateParams, Thread},
};
use host::task::{Task, spawn_blocking};
use serde_json::Value;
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

/// Keeps who started a private conversation: to any other device there is none. One below another is of the same device.
pub fn note(tx: &mut Tx, thread: &Thread) {
    if !thread.is_private() || tx.app.hub.lock().live().is_private(thread.id) {
        return;
    }
    let (id, parent, by) = (thread.id, thread.parent_thread_id, device(tx.caller));
    tx.live(move |live| {
        // What made it may have written it several times, and said in between [whose](note_for) it is.
        if !live.is_private(id) {
            let starter = parent.and_then(|parent| live.starter(parent)).or(by);
            live.keep_private(id, starter);
        }
    });
}

/// The same of one that the core makes for a client, out of what was written there.
pub fn note_for(tx: &mut Tx, thread: ThreadId, client: ClientId) {
    let by = tx.app.hub.lock().caller(client).and_then(device);
    tx.live(move |live| live.keep_private(thread, by));
}

fn device(caller: Caller) -> Option<SessionId> {
    if let Caller::Paired(own, Role::Device) = caller { Some(own) } else { None }
}

/// Those that outlive a core, which are below one on another machine.
pub fn know_left(app: &App, db: &Db) -> Result<()> {
    let left = db.all("SELECT id FROM threads INDEXED BY threads_placed WHERE private", [], |row| row.get(0))?;
    let mut hub = app.hub.lock();
    left.into_iter().for_each(|thread| hub.live_mut().keep_private(thread, None));
    Ok(())
}

/// The conversation a request names that its caller is not to know of, wherever the request has it. One that cannot be
/// looked through is refused: what answers it may skip over what this does not read.
pub fn named(hidden: &[ThreadId], params: &str) -> Result<Option<ThreadId>> {
    fn find(value: &Value, hidden: &[ThreadId]) -> Option<ThreadId> {
        let one = |text: &str| text.parse().ok().filter(|thread| hidden.contains(thread));
        match value {
            Value::String(text) => one(text),
            Value::Array(items) => items.iter().find_map(|item| find(item, hidden)),
            Value::Object(fields) => fields.iter().find_map(|(name, item)| one(name).or_else(|| find(item, hidden))),
            _ => None,
        }
    }
    let params =
        serde_json::from_str(params).map_err(|error| Error::Invalid(format!("params: expected JSON, {error}")))?;
    Ok(find(&params, hidden))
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

    /// Whoever reads the same request skips over what is not for it.
    #[test]
    fn a_request_that_cannot_be_looked_through_names_nobody_quietly() {
        let (hidden, other) = ([ThreadId::new()], ThreadId::new());
        let asked = |thread: ThreadId, more: &str| named(&hidden, &format!(r#"{{"threadId":"{thread}"{more}}}"#));
        assert_eq!(asked(hidden[0], "").unwrap(), Some(hidden[0]));
        assert_eq!(asked(other, "").unwrap(), None);
        assert!(asked(hidden[0], r#","x":1e999"#).is_err());
    }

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
