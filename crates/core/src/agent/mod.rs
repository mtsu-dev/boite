//! An agent as a caller: what its process starts with to speak for its conversation, what it asks about itself, and what
//! it does with the conversation it is in.

mod done;
mod model;
mod start;

pub use done::{ended, read};
pub use model::{answered, moved, rested};
pub use start::{answer, note_letter, started_by};

use crate::{
    App, asks,
    error::{Result, refuse},
    router::Routes,
    server::CHANNEL,
    store::View,
};
use agents::Env;
use api::{
    ThreadId,
    agent::{
        Finish, InboxRow, Known, OwnParams, Place, Projects, Reading, SetModel, SpawnThread, State, StateParams,
        Version, Where, env,
    },
    projects::Project,
    threads::{Thread, ThreadStatus},
};
use std::env::{consts, join_paths, split_paths, var_os};

pub fn routes(routes: &mut Routes) {
    routes.read::<Where>(place);
    routes.read::<Projects>(projects);
    routes.read::<State>(state);
    routes.write::<Finish>(done::done);
    routes.call::<SpawnThread, _>(start::start);
    routes.call::<SetModel, _>(model::set);
}

/// The variables of an agent process: `own`, then the way back to this core. Its `boite` is this very program,
/// whatever other the machine has.
pub fn env(app: &App, thread: ThreadId, token: &str, mut own: Env) -> Result<Env> {
    let set = own.iter().rev().find(|(name, _)| name == "PATH").map(|(_, value)| value.clone().map(Into::into));
    let path = set.unwrap_or_else(|| var_os("PATH")).unwrap_or_default();
    let folders = app.program.parent().map(Into::into).into_iter().chain(split_paths(&path));
    own.extend([
        ("PATH".into(), Some(join_paths(folders)?.to_string_lossy().into_owned())),
        (env::URL.into(), Some(app.url.clone())),
        (env::TOKEN.into(), Some(token.into())),
        (env::THREAD.into(), Some(thread.to_string())),
    ]);
    Ok(own)
}

fn place(view: &View, OwnParams { thread_id }: OwnParams) -> Result<Place> {
    let thread = view.get::<Thread>(thread_id)?;
    let project = thread.project_id.map(|project| view.get::<Project>(project)).transpose()?;
    Ok(Place {
        thread_id,
        title: thread.title,
        project_id: thread.project_id,
        worktree: project.as_ref().is_some_and(|project| project.path != thread.cwd),
        project_path: project.map(|project| project.path),
        cwd: thread.cwd,
        branch: thread.branch,
        provider_id: thread.provider_id,
        model: thread.model.unwrap_or_else(|| "default".into()),
    })
}

fn projects(view: &View, OwnParams { thread_id }: OwnParams) -> Result<Vec<Known>> {
    let own = view.get::<Thread>(thread_id)?.project_id;
    let known = |Project { id, name, path, repository, .. }| Known {
        id,
        name,
        path,
        repository,
        drafts: false,
        current: Some(id) == own,
    };
    let kept = view.rows::<Project>("WHERE NOT coalesce(data ->> 'archived', 0) ORDER BY rowid", [])?;
    Ok(kept.into_iter().map(known).collect())
}

fn state(view: &View, StateParams { domain, .. }: StateParams) -> Result<Reading> {
    Ok(match domain.as_str() {
        "version" => Reading::Version {
            version: Version {
                version: env!("CARGO_PKG_VERSION").into(),
                channel: CHANNEL.into(),
                track: None,
                platform: consts::OS.into(),
                arch: consts::ARCH.into(),
                build: "executable".into(),
                bun: None,
            },
        },
        "inbox" => Reading::Inbox { inbox: inbox(view)? },
        _ => refuse!("This version of Boite reads version and inbox, not {domain}."),
    })
}

/// The conversations that wait for the user, then those with something new to read.
fn inbox(view: &View) -> Result<Vec<InboxRow>> {
    let mut rows = vec![];
    for thread in view.rows::<Thread>("WHERE NOT archived ORDER BY updated DESC", [])? {
        let (kind, section) = if !asks::permissions(view, Some(thread.id))?.is_empty() {
            ("permission", "needs")
        } else if thread.open_questions > 0 {
            ("question", "needs")
        } else if thread.unread && thread.status == ThreadStatus::Error {
            ("failed", "updates")
        } else if thread.unread && thread.status == ThreadStatus::Idle {
            ("done", "updates")
        } else {
            continue;
        };
        let project = thread.project_id.map(|project| view.get::<Project>(project)).transpose()?;
        rows.push(InboxRow {
            thread_id: thread.id,
            title: thread.title,
            project: project.map(|project| project.name),
            kind: kind.into(),
            section: section.into(),
            nested: false,
            at: thread.updated_at,
        });
    }
    rows.sort_by_key(|row| row.section != "needs");
    Ok(rows)
}
