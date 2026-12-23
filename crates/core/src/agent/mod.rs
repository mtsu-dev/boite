//! An agent as a caller: what its process starts with to speak for its conversation, what it asks about itself, and what
//! it does with the conversation it is in.

mod change;
mod done;
mod model;
mod projects;
mod start;
mod state;

pub use change::{answered, moved, rested};
pub use done::{ended, goes_on, read};
pub use start::{PROMPT, TITLE, answer, begin, note, note_letter, spawned, started_by};

use crate::{App, error::Result, router::Routes, store::View};
use agents::Env;
use api::{
    ThreadId,
    agent::{AddProject, Categories, Finish, Place, Projects, SetModel, SpawnThread, State, Where, env},
    threads::{Thread, ThreadParams},
};
use std::env::{join_paths, split_paths, var_os};

pub fn routes(routes: &mut Routes) {
    routes.read::<Where>(place);
    routes.read::<Projects>(projects::list);
    routes.call::<AddProject, _>(projects::add);
    routes.write::<Categories>(projects::categories);
    routes.call::<State, _>(state::read);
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
