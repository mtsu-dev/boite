//! An agent as a caller: what its process starts with to speak for its conversation, what it asks about itself, and what
//! it does with the conversation it is in.

mod change;
mod done;
mod model;
mod projects;
mod start;

pub use change::{answered, moved, rested};
pub use done::{ended, goes_on, read};
pub use start::{PROMPT, TITLE, answer, begin, note, note_letter, spawned, started_by};

use crate::{
    App, asks,
    error::{Result, refuse},
    router::Routes,
    store::View,
};
use agents::Env;
use api::{
    ThreadId,
    agent::{
        AddProject, Categories, Finish, InboxRow, Place, Projects, Reading, SetModel, SpawnThread, State, StateParams,
        Version, Where, env,
    },
    threads::{Thread, ThreadParams, ThreadStatus},
};
use std::{
    env::{consts, join_paths, split_paths, var_os},
    ffi::{OsStr, OsString},
    path::PathBuf,
};

pub fn routes(routes: &mut Routes) {
    routes.read::<Where>(place);
    routes.read::<Projects>(projects::list);
    routes.call::<AddProject, _>(projects::add);
    routes.write::<Categories>(projects::categories);
    routes.read::<State>(state);
    routes.write::<Finish>(done::done);
    routes.call::<SpawnThread, _>(start::start);
    routes.call::<SetModel, _>(model::set);
}

/// The variables of an agent process: `own`, then the way back to this core.
pub fn env(app: &App, thread: ThreadId, token: &str, mut own: Env) -> Result<Env> {
    let set = own.iter().rev().find(|(name, _)| name == "PATH").map(|(_, value)| value.clone().map(Into::into));
    // Where an agent wants it in a variable of its own.
    for value in own.iter_mut().filter_map(|(_, value)| value.as_mut()) {
        *value = value.replace(agents::TOKEN, token);
    }
    own.extend(command(app, set.unwrap_or_else(|| var_os("PATH")).unwrap_or_default())?);
    own.extend([
        (env::URL.into(), Some(app.url.clone())),
        (env::TOKEN.into(), Some(token.into())),
        (env::THREAD.into(), Some(thread.to_string())),
    ]);
    Ok(own)
}

/// What makes `boite` this very program, whatever other the machine has on its `path`. A package can have the command
/// in another folder than the core, and says where.
pub fn command(app: &App, path: OsString) -> Result<Env> {
    let named = var_os("BOITE_CLI_DIR").filter(|folder| !folder.is_empty()).map(PathBuf::from);
    let folder = named.or_else(|| app.program.parent().map(Into::into));
    let path = join_paths(folder.into_iter().chain(split_paths(&path)))?;
    let text = |value: &OsStr| Some(value.to_string_lossy().into_owned());
    Ok(vec![("PATH".into(), text(&path)), (env::CORE.into(), text(app.program.as_os_str()))])
}

fn place(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<Place> {
    let thread = view.get::<Thread>(thread_id)?;
    let project = crate::projects::of(view, &thread)?;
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

fn state(view: &View, StateParams { domain, .. }: StateParams) -> Result<Reading> {
    Ok(match domain.as_str() {
        "version" => Reading::Version {
            version: Version {
                version: crate::update::VERSION.clone(),
                channel: view.app.channel.clone(),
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
        let project = crate::projects::of(view, &thread)?;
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
