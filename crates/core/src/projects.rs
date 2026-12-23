//! Projects: the folders Boite works in, and the groups the person puts them in.

mod categories;
mod folders;
mod listed;

pub use categories::{
    CATEGORIES, add_category, order_categories, remove_category, rename_category, same, set_category,
};
pub use folders::{folder, folder_of, kind, refuse_gone};
pub use listed::{add, at, drafts, listed, take_over};

use crate::{
    App,
    error::{Error, Result, log, refuse},
    find, icons,
    mochis::triggers,
    router::Routes,
    store::{Db, Document, Row, Tx},
};
use api::{
    ProjectId, Time,
    projects::{
        Add, AddCategory, Archive, ArchiveParams, Browse, BrowseParams, Categories, Drafts, Icon, IconImage, List,
        ListFiles, Look, OrderCategories, Project, ProjectIcon, ProjectKind, ProjectParams, RefreshIcon, Remove,
        RemoveCategory, Rename, RenameCategory, RenameParams, SetAutoArchiveMergedPr, SetAutoRemoveWorktrees,
        SetCategory, SetWorktreeDefault, SwitchParams, Updated,
    },
    threads::Thread,
};
use folders::{browse, look_again, look_at_all};
use listed::remove;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path};
use tokio::task::spawn_blocking;

const LONGEST_NAME: usize = 1024;
/// How many files a mention offers, unless it asks for more, and at most.
const OFFERED: usize = 50;
const MOST_OFFERED: usize = 200;

impl Row for Project {
    const TABLE: &'static str = "projects";
    const NAME: &'static str = "project";
    type Id = ProjectId;

    fn id(&self) -> ProjectId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.project_changed(self.id);
        tx.then(triggers::files::follow);
    }
}

pub fn routes(routes: &mut Routes) {
    // The answer says what is known of the folders. Those that changed since are told right after.
    routes.open::<List>(
        |app, _, _| {
            spawn_blocking(move || look_at_all(app));
            Ok(())
        },
        |view, _| list(view),
    );
    routes.call::<Add, _>(|ctx, asked| async move { spawn_blocking(move || add(ctx, asked, |_, _| Ok(()))).await? });
    routes.write::<Rename>(rename);
    routes.write::<Remove>(remove);
    routes.write::<Archive>(|tx, ArchiveParams { project_id, archived }| {
        let archived = archived.unwrap_or(true);
        if archived {
            not_drafts(tx, project_id, "cannot be archived: a thread with no folder lands in it")?;
        }
        edit(tx, project_id, |project| project.archived = archived.then_some(true))
    });
    routes.write::<SetWorktreeDefault>(|tx, SwitchParams { project_id, enabled }| {
        let project = tx.get::<Project>(project_id)?;
        if enabled && (!project.repository || project.kind.is_some()) {
            refuse!("{} is not a git repository: a worktree needs one.", project.name);
        }
        edit(tx, project_id, |project| project.worktree_default = Some(enabled))
    });
    routes.write::<SetAutoRemoveWorktrees>(|tx, SwitchParams { project_id, enabled }| {
        edit(tx, project_id, |project| project.auto_remove_worktrees = Some(enabled))
    });
    routes.write::<SetAutoArchiveMergedPr>(|tx, SwitchParams { project_id, enabled }| {
        edit(tx, project_id, |project| project.auto_archive_merged_pr = Some(enabled))
    });
    routes.call::<Look, _>(|ctx, ProjectParams { project_id }| async move {
        spawn_blocking(move || look_again(ctx.app, project_id)).await?
    });
    routes.call::<Browse, _>(|_, BrowseParams { path }| async move { spawn_blocking(move || browse(path)).await? });
    routes.call::<ListFiles, _>(|ctx, asked| async move {
        let project = ctx.app.read(|view| view.get::<Project>(asked.project_id))?;
        let limit = asked.limit.unwrap_or(OFFERED).clamp(1, MOST_OFFERED);
        find::files(ctx.app, project.path.into(), asked.query, limit).await
    });
    routes.call::<Drafts, _>(|ctx, _| async move { spawn_blocking(move || drafts(ctx)).await? });
    routes.read::<Icon>(|view, ProjectParams { project_id }| {
        let project = view.get::<Project>(project_id)?;
        let Some(ProjectIcon::Image { version }) = project.icon else {
            refuse!({ "field": "projectId" }, "{} has no image.", project.name);
        };
        Ok(IconImage { version, data_url: Image::of(view, project_id)?.0 })
    });
    routes.call::<RefreshIcon, _>(|ctx, ProjectParams { project_id }| async move {
        spawn_blocking(move || find_icon(ctx.app, project_id)).await?
    });
    routes.read::<Categories>(|view, _| view.document(CATEGORIES));
    routes.write::<AddCategory>(add_category);
    routes.write::<RenameCategory>(rename_category);
    routes.write::<RemoveCategory>(remove_category);
    routes.write::<OrderCategories>(order_categories);
    routes.write::<SetCategory>(set_category);
}

/// The archived conversations of a project, those that mochis started there included: how many, how many of them are done, and when one last moved.
type PutAway = (u32, u32, Option<Time>);

/// By project, or for one of them.
fn put_away(db: &Db, one: Option<ProjectId>) -> Result<HashMap<ProjectId, PutAway>> {
    let sql = "SELECT project, count(*), count(data ->> 'doneAt'),
                      max(coalesce(data ->> 'lastUserMessageAt', data ->> 'createdAt'))
                 FROM threads WHERE archived AND (parent IS NULL OR data ->> 'parentIsBot') AND project IS NOT NULL
                  AND (?1 IS NULL OR project = ?1)
                GROUP BY project";
    let read = |row: &rusqlite::Row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)));
    Ok(db.all(sql, [one], read)?.into_iter().collect())
}

/// The name of every project there is or was, and whether it was taken off the list.
pub fn names(db: &Db) -> Result<Vec<(ProjectId, String, bool)>> {
    let all = "SELECT id, data ->> 'name', 0 FROM projects
               UNION ALL SELECT data ->> '$.project.id', data ->> '$.project.name', 1 FROM documents
                WHERE id GLOB 'removed/*'";
    db.all(all, [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
}

/// A project as the clients receive it.
fn shown(project: Project, (archived, done, last): PutAway) -> Project {
    let some = |count| Some(count).filter(|count| *count > 0);
    Project {
        // The app shows each switch only for a core that says how it stands.
        auto_archive_merged_pr: Some(project.auto_archive_merged_pr.unwrap_or(true)),
        auto_remove_worktrees: Some(project.auto_remove_worktrees.unwrap_or(true)),
        archived_threads: some(archived),
        done_threads: some(done),
        archived_activity_at: last,
        ..project
    }
}

fn list(db: &Db) -> Result<Vec<Project>> {
    let mut away = put_away(db, None)?;
    let projects = db.rows::<Project>("ORDER BY rowid", [])?.into_iter();
    Ok(projects
        .map(|project| (away.remove(&project.id).unwrap_or_default(), project))
        .map(|(away, project)| shown(project, away))
        .collect())
}

pub fn one(db: &Db, id: ProjectId) -> Result<Option<Project>> {
    let away = put_away(db, Some(id))?.remove(&id).unwrap_or_default();
    Ok(db.find::<Project>(id)?.map(|project| shown(project, away)))
}

/// The project of a conversation, if it has one that is still on the list.
pub fn of(db: &Db, thread: &Thread) -> Result<Option<Project>> {
    Ok(thread.project_id.map(|id| db.find::<Project>(id)).transpose()?.flatten())
}

pub fn updated(db: &Db, id: ProjectId) -> Result<Option<Updated>> {
    Ok(one(db, id)?.map(Updated))
}

pub fn edit(tx: &mut Tx, id: ProjectId, change: impl FnOnce(&mut Project)) -> Result<Project> {
    tx.edit(id, change)?;
    one(tx, id)?.ok_or_else(|| Error::missing(Project::NAME, id))
}

/// A name as it is kept, or why it is none.
fn named(name: &str, longest: usize) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.encode_utf16().count() > longest {
        refuse!("name: expected 1 to {longest} characters");
    }
    Ok(name.into())
}

/// `why` is what cannot be done to the drafts.
fn not_drafts(db: &Db, id: ProjectId, why: &str) -> Result<Project> {
    let project = db.get::<Project>(id)?;
    if project.kind == Some(ProjectKind::Drafts) {
        refuse!(
            { "field": "projectId", "projectId": id, "expected": "a project other than the drafts" },
            "the drafts project {why}"
        );
    }
    Ok(project)
}

fn rename(tx: &mut Tx, RenameParams { project_id, name }: RenameParams) -> Result<Project> {
    not_drafts(tx, project_id, "has a localized system name")?;
    let name = named(&name, LONGEST_NAME)?;
    edit(tx, project_id, |project| project.name = name)
}

/// The image of a project, as an address a client shows.
#[derive(Default, Serialize, Deserialize)]
struct Image(String);

impl Document for Image {
    const NAME: &'static str = "icon";
    type Id = ProjectId;
}

/// The same for each project that came without one.
pub fn find_icons(app: &'static App) -> Result<()> {
    let without = "SELECT id FROM projects WHERE data ->> 'icon' IS NULL AND data ->> 'kind' IS NULL";
    for id in app.read(|view| view.all(without, [], |row| row.get(0)))? {
        find_icon(app, id).map(drop).unwrap_or_else(|error| log!("{id}: icon: {error:?}"));
    }
    Ok(())
}

fn find_icon(app: &'static App, id: ProjectId) -> Result<Project> {
    let project = app.read(|view| view.get::<Project>(id))?;
    let found = icons::find(Path::new(&project.path));
    app.write(|tx| {
        let (icon, image) = found.unzip();
        if let Some(image) = image.flatten() {
            Image(image).put(tx, id)?;
        }
        if tx.get::<Project>(id)?.icon != icon {
            tx.edit(id, |project: &mut Project| project.icon = icon)?;
        }
        one(tx, id)?.ok_or_else(|| Error::missing(Project::NAME, id))
    })
}
