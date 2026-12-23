//! Where a conversation works. A folder or a worktree of its own is there before it is, and goes away again when it
//! never comes to be, also after a core that stopped in between.

use crate::{
    App,
    error::{Error, Result, log, refuse},
    incognito, projects,
    store::{Db, Document, Tx},
    worktrees::{self, Made, New},
};
use api::{
    ThreadId,
    projects::{Project, ProjectKind},
    threads::CreateParams,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tokio::task::spawn_blocking;

use super::UNTITLED;

/// What was made for one conversation, whose id is known by then.
#[derive(Clone, Serialize, Deserialize)]
pub struct Place {
    pub thread: ThreadId,
    pub cwd: String,
    /// The folder of the project.
    project: String,
    own: Own,
}

#[derive(Clone, Serialize, Deserialize)]
enum Own {
    /// It works where others do.
    Nothing,
    Folder,
    Worktree(Made),
}

/// Of each that has something of its own and no conversation yet.
impl Document for Option<Place> {
    const NAME: &'static str = "place";
    type Id = ThreadId;
}

impl Place {
    pub async fn make(app: &'static App, project: &Project, asked: &CreateParams) -> Result<Self> {
        let thread = ThreadId::new();
        let at = |cwd, own| Self { thread, cwd, project: project.path.clone(), own };
        let Some(worktree) = &asked.worktree else {
            let place = if asked.incognito {
                at(incognito::folder(app, project, asked, thread)?, Own::Folder)
            } else if let Some(cwd) = asked.cwd.as_deref().filter(|cwd| !cwd.is_empty()) {
                at(within(project, cwd)?, Own::Nothing)
            } else {
                let own = if project.kind == Some(ProjectKind::Drafts) { Own::Folder } else { Own::Nothing };
                at(projects::folder_of(project, asked.title.as_deref().unwrap_or(UNTITLED))?, own)
            };
            return place.noted(app);
        };
        refuse_worktree(project, asked)?;
        let new = New { branch: worktree.branch.clone(), title: asked.title.clone(), start: None };
        let made = worktrees::plan(app, project, new).await?;
        let place = at(made.path.clone(), Own::Worktree(made)).noted(app)?;
        if let Some(made) = place.made()
            && let Err(error) = worktrees::carry_out(app, &project.path, made).await
        {
            app.write(|tx| place.taken(tx))?;
            return Err(error);
        }
        Ok(place)
    }

    fn noted(self, app: &'static App) -> Result<Self> {
        if !matches!(self.own, Own::Nothing) {
            app.write(|tx| Some(self.clone()).put(tx, self.thread))?;
        }
        Ok(self)
    }

    /// The conversation is there, and has it from now on.
    pub fn taken(&self, tx: &mut Tx) -> Result<()> {
        if !matches!(self.own, Own::Nothing) {
            Option::<Self>::forget(tx, self.thread)?;
        }
        Ok(())
    }

    /// The worktree it is, if it is one.
    pub fn made(&self) -> Option<&Made> {
        match &self.own {
            Own::Worktree(made) => Some(made),
            Own::Nothing | Own::Folder => None,
        }
    }

    /// There is no such conversation, and never will be. What cannot be taken away now is at the next start.
    pub async fn give_up(self, app: &'static App) {
        if let Err(error) = self.take_away(app).await {
            log!("{}: what was made for a conversation stays until the next start: {error:?}", self.cwd);
        }
    }

    async fn take_away(&self, app: &'static App) -> Result<()> {
        if matches!(self.own, Own::Nothing) {
            return Ok(());
        }
        // Somebody may have found it, and works there.
        if !app.read(|view| is_used(view, Path::new(&self.cwd)))? {
            match self.made() {
                Some(made) => worktrees::undo(app, &self.project, made).await?,
                None => erase(self.cwd.clone().into()).await?,
            }
        }
        app.write(|tx| self.taken(tx))
    }
}

/// What a core that stopped had made for conversations that never came to be.
pub fn sweep(app: &'static App) -> Result<()> {
    let left = app.read(|view| {
        let ids = Option::<Place>::ids(view)?;
        ids.into_iter().map(|id| Option::<Place>::of(view, id)).collect::<Result<Vec<_>>>()
    })?;
    tokio::spawn(async move {
        for place in left.into_iter().flatten() {
            place.give_up(app).await;
        }
    });
    Ok(())
}

/// How many there are that no conversation has.
pub fn waiting(db: &Db) -> Result<usize> {
    Option::<Place>::ids(db).map(|ids| ids.len())
}

/// Erases a folder, which may be gone already.
pub async fn erase(folder: PathBuf) -> Result<()> {
    let erased = spawn_blocking(move || fs::remove_dir_all(folder)).await.map_err(anyhow::Error::from)?;
    match erased {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Whether a conversation or a project is in a folder.
fn is_used(db: &Db, folder: &Path) -> Result<bool> {
    let all = "SELECT data ->> 'cwd' FROM threads UNION ALL SELECT data ->> 'path' FROM projects";
    let all = db.all(all, [], |row| row.get::<_, String>(0))?;
    Ok(all.iter().any(|path| Path::new(path).starts_with(folder)))
}

fn refuse_worktree(project: &Project, asked: &CreateParams) -> Result<()> {
    if let Some(cwd) = &asked.cwd {
        refuse!({ "cwd": cwd }, "cwd and worktree exclude each other: a worktree is the working directory");
    }
    if asked.incognito {
        refuse!(
            { "field": "incognito", "expected": "absent or false with worktree" },
            "incognito and worktree exclude each other: an incognito conversation works in a folder the core makes"
        );
    }
    if project.kind == Some(ProjectKind::Drafts) {
        refuse!({ "projectId": project.id }, "a draft has no worktree: the drafts folder is not a git repository");
    }
    projects::refuse_gone(project)
}

/// Where a client wants the agent: in the project, for this is what may be worked in, and links do not lead out of it.
fn within(project: &Project, cwd: &str) -> Result<String> {
    let wrong = |why: &str| {
        let data = json!({
            "field": "cwd", "cwd": cwd, "projectPath": project.path, "expected": "a folder inside the project",
        });
        Error::Because(format!("cwd: {cwd} {why}."), data)
    };
    let folder = Path::new(&project.path).join(cwd);
    let real = folder.canonicalize().map_err(|_| wrong("does not exist"))?;
    if !real.is_dir() {
        return Err(wrong("is not a folder"));
    }
    let root = Path::new(&project.path).canonicalize().map_err(|_| wrong("has no project any more"))?;
    if real == root || !real.starts_with(root) {
        return Err(wrong("is not inside the project"));
    }
    // As it was named, for an agent finds its sessions by that.
    Ok(folder.components().collect::<PathBuf>().to_string_lossy().into())
}
