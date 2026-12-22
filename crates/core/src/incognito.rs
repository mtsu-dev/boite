//! Incognito conversations: in the drafts, in a folder of ours that nobody browses, and gone for good once they are put
//! away or their core ends.

use crate::{
    App,
    error::{Result, log, refuse},
    threads,
};
use api::{
    projects::{Project, ProjectKind},
    threads::CreateParams,
};
use std::{fs, path::PathBuf, time::Duration};
use tokio::{task::spawn_blocking, time::sleep};

/// How long the processes of a conversation have to leave its folder. What they still hold goes at the next start.
const LEAVE: Duration = Duration::from_millis(500);

fn root(app: &App) -> PathBuf {
    app.dir.join("incognito")
}

/// Makes the folder of a new one.
pub fn folder(app: &App, project: &Project, asked: &CreateParams) -> Result<String> {
    if project.kind != Some(ProjectKind::Drafts) {
        refuse!("An incognito conversation starts in the drafts only.");
    }
    if asked.cwd.is_some() || asked.worktree.is_some() {
        refuse!("An incognito conversation works in a folder that Boite makes for it, and nowhere else.");
    }
    let folder = root(app).join(String::from_utf8_lossy(&api::random::<8>("")).as_ref());
    fs::create_dir_all(&folder)?;
    Ok(folder.to_string_lossy().into())
}

/// Erases the folder of one that is gone, and never another.
pub fn erase(app: &'static App, folder: String) {
    let folder = PathBuf::from(folder);
    if folder.parent() != Some(&root(app)) {
        return;
    }
    tokio::spawn(async move {
        sleep(LEAVE).await;
        let erased = spawn_blocking(move || fs::remove_dir_all(folder)).await;
        if let Ok(Err(error)) = erased {
            log!("an incognito folder stays until the next start: {error}");
        }
    });
}

/// A core starts or ends: none is left.
pub fn sweep(app: &'static App) {
    if let Err(error) = app.write(threads::erase_incognito) {
        log!("incognito conversations: {error:?}");
    }
    let root = root(app);
    if root.exists()
        && let Err(error) = fs::remove_dir_all(&root)
    {
        log!("incognito folders: {error}");
    }
}
