//! The icon of a project, read from its folder: after it is added, when its owner asks, and once a run for the projects
//! that have none.

use super::one;
use crate::{
    App,
    error::{Error, Result, log, refuse},
    icons,
    router::Ctx,
    store::{Document, View},
};
use api::{
    ProjectId,
    projects::{IconImage, Project, ProjectIcon, ProjectParams},
};
use host::task::spawn_blocking;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::atomic::Ordering, time::Duration};
use tokio::time::timeout;

/// How long a folder may take.
const PATIENCE: Duration = Duration::from_secs(5);

/// The image of a project, as an address a client shows.
#[derive(Default, Serialize, Deserialize)]
struct Image(String);

impl Document for Image {
    const NAME: &'static str = "icon";
    type Id = ProjectId;
}

pub(super) fn image(view: &View, ProjectParams { project_id }: ProjectParams) -> Result<IconImage> {
    match view.get::<Project>(project_id)?.icon {
        Some(ProjectIcon::Image { version }) => Ok(IconImage { version, data_url: Image::of(view, project_id)?.0 }),
        _ => refuse!(
            { "field": "projectId", "projectId": project_id, "expected": "a project whose icon.kind is 'image'" },
            "projects.icon: this project has no image icon; its icon field says which kind it has"
        ),
    }
}

pub(super) async fn refresh(ctx: Ctx, ProjectParams { project_id }: ProjectParams) -> Result<Project> {
    look(ctx.app, project_id).await
}

async fn look(app: &'static App, id: ProjectId) -> Result<Project> {
    let path = app.read(|view| view.get::<Project>(id))?.path;
    let folder = path.clone();
    let Ok(found) = timeout(PATIENCE, spawn_blocking(move || icons::find(Path::new(&folder)))).await else {
        refuse!(
            { "says": "icon-slow", "field": "projectId", "projectId": id, "path": path },
            "the project's folder could not be read within {} ms; its icon is unchanged",
            PATIENCE.as_millis()
        );
    };
    let (icon, image) = found?.unzip();
    app.write(|tx| {
        let known = tx.get::<Project>(id)?;
        if known.icon != icon {
            match image.flatten() {
                Some(image) => Image(image).put(tx, id)?,
                None => Image::forget(tx, id)?,
            }
            tx.put(&Project { icon, ..known })?;
        }
        one(tx, id)?.ok_or_else(|| Error::missing("project", id))
    })
}

/// The projects that have none are looked at once a run, after somebody read the list.
pub fn sweep(app: &'static App) -> Result<()> {
    if app.disks.swept.load(Ordering::Relaxed) {
        return Ok(());
    }
    let none = "SELECT id FROM projects WHERE data ->> 'icon' IS NULL AND data ->> 'kind' IS NULL ORDER BY rowid";
    let projects = app.read(|view| view.all(none, [], |row| row.get(0)))?;
    if !app.disks.swept.swap(true, Ordering::Relaxed) {
        look_later(app, projects);
    }
    Ok(())
}

pub(super) fn look_later(app: &'static App, projects: Vec<ProjectId>) {
    host::task::spawn(async move {
        for id in projects {
            if let Err(Error::Internal(error)) = look(app, id).await {
                log!("icon: {error:?}");
            }
        }
    });
}
