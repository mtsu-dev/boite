//! An agent as a caller: what its process starts with to speak for its conversation, what it asks about itself, and what
//! it does with the conversation it is in.

mod card;
mod change;
mod done;
pub mod door;
mod model;
mod projects;
pub mod start;
mod state;

pub use change::{answered, distrust, holds, moved, outdated, put_away, rested, stays};
pub use done::{ended, goes_on, held, read, works_on};
pub use projects::told;
pub use start::{
    By, PROMPT, TITLE, answer, begin, is_awaited, note, note_letter, spawned, start_with, started_by, started_there,
};

use crate::{App, error::Result, router::Routes, store::View};
use agents::Env;
use api::{
    ThreadId,
    agent::{AddProject, Categories, Finish, Place, Projects, SetModel, SpawnThread, State, Where, env},
    threads::{Thread, ThreadParams},
};
use std::{
    env::{join_paths, split_paths, var_os},
    ffi::{OsStr, OsString},
    path::PathBuf,
};

pub fn routes(routes: &mut Routes) {
    routes.read::<Where>(place);
    routes.open::<Projects>(|app, _, _| crate::projects::look_at(app, None), projects::list);
    routes.call::<AddProject, _>(projects::add);
    routes.write::<Categories>(projects::categories);
    routes.call::<State, _>(state::read);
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
        // A Boite that an agent starts to work on it has a folder of its own, not the one this core was given.
        ("BOITE_DATA_DIR".into(), None),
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
    let mut own = vec![("PATH".into(), text(&path)), (env::CORE.into(), text(app.program.as_os_str()))];
    own.extend(host::hushed().map(|(name, value)| (name.into(), value.map(Into::into))));
    Ok(own)
}

/// The program of an agent for the host. The echo is this very program, and the host starts what it runs itself: no
/// installer has to replace that one.
pub fn on_host(app: &App, program: String) -> String {
    if *app.program.as_os_str() == *program { String::new() } else { program }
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
        worktree_start: thread.worktree_start,
        provider_id: thread.provider_id,
        model: thread.model.unwrap_or_else(|| "default".into()),
    })
}
