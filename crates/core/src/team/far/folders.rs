//! A folder of another machine that an agent makes a project there.

use super::{Wish, admit, ask, called, named, wire::Folder};
use crate::{
    App, Caller, agent,
    error::{Result, refuse},
    group::{self, Member, ask as operations},
    projects,
    router::Ctx,
    turns,
};
use api::{
    ThreadId,
    agent::{AddedProject, Known},
    messages::{Part, Text},
    projects::AddParams,
};
use tokio::task::spawn_blocking;

/// Has a machine make one of its folders a project, for an agent that may do so here.
pub async fn add(ctx: Ctx, thread: ThreadId, folder: Folder, machine: &str) -> Result<AddedProject> {
    let app = ctx.app;
    let to = app.read(|view| named(view, machine, "agent.addProject"))?;
    let wish = Wish {
        what: "add projects for another machine",
        lets: "add projects there",
        why: "what the project is for",
        then: String::new(),
    };
    let AddedProject { project, added, .. } = ask::<operations::AddProject>(app, &to, &folder, wish).await?;
    if added {
        app.write_for(ctx.caller, Some(ctx.client), |tx| {
            let text = format!("The agent added the project {} ({}) on {}.", project.name, project.path, to.card.name);
            turns::note(tx, thread, Part::Text(Text { text, ..Text::default() }))
        })?;
    }
    let machine = app.read(|view| Ok(called(&group::others(view, app)?, &to)))?;
    Ok(AddedProject { project: Known { current: false, ..project }, added, machine: Some(machine) })
}

/// The other end of that. A folder that is a project already stays as it is.
pub async fn hear(app: &'static App, from: Member, Folder { path, name }: Folder) -> Result<AddedProject> {
    app.read(|view| admit(view, &from))?;
    let expected = "an absolute path to an existing directory on this machine";
    let path = path.trim();
    if !std::path::Path::new(path).is_absolute() {
        let got = path.chars().take(200).collect::<String>();
        refuse!({ "field": "path", "expected": expected }, "project.add.path must be {expected}, got {got}");
    }
    let path = path.to_owned();
    spawn_blocking(move || {
        let folder = projects::folder(&path, |_| Ok(()))?.to_string_lossy().into_owned();
        let known = app.read(|view| projects::at(view, &folder))?;
        let added = known.is_none();
        let project = match known {
            Some(project) => project,
            None => {
                let ctx = Ctx { app, caller: Caller::Core, client: super::threads::NOBODY };
                projects::add(ctx, AddParams { path, name }, |tx, _| admit(tx, &from))?
            }
        };
        let project = app.read(|view| agent::told(view, project, false))?;
        Ok(AddedProject { project, added, machine: None })
    })
    .await?
}
