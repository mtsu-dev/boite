//! Projects: the folders Boite works in, and the groups the person puts them in.

mod categories;
mod folders;
mod icon;
mod listed;

pub use categories::{
    CATEGORIES, add_category, follow_categories, order_categories, remove_category, rename_category, same, set_category,
};
pub use folders::{Disks, folder, folder_of, kind, look_at, there_is};
pub use icon::sweep as find_icons;
pub use listed::{add, at, drafts, follow, listed, remove, take_over};

use crate::{
    attachments::in_background,
    drafts as unsent,
    error::{Error, Result, refuse},
    find,
    mochis::triggers,
    router::{Ctx, Routes},
    store::{Db, Row, Tx},
};
use api::{
    Method, ProjectId, Time,
    projects::{
        Add, AddCategory, Archive, ArchiveParams, Browse, BrowseParams, Categories, Drafts, Icon, List, ListFiles,
        Look, Looked, OrderCategories, Project, ProjectKind, ProjectParams, RefreshIcon, Remove, RemoveCategory,
        Rename, RenameCategory, RenameParams, SetAutoArchiveMergedPr, SetAutoRemoveWorktrees, SetCategory,
        SetWorktreeDefault, SwitchParams, Updated,
    },
    threads::Thread,
};
use std::collections::HashMap;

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
    // A repository that was just made, or a folder that came back, shows in this very answer.
    routes.open::<List>(
        |app, _, _| {
            look_at(app, None)?;
            icon::sweep(app)
        },
        |view, _| list(view),
    );
    routes.call::<Add, _>(|ctx, asked| in_background(move || add(ctx, asked, |_, _| Ok(()))));
    routes.write::<Rename>(rename);
    routes.write::<Remove>(remove);
    routes.write::<Archive>(archive);
    routes.call::<SetWorktreeDefault, _>(|ctx, asked| in_background(move || set_worktree_default(ctx, asked)));
    routes.write::<SetAutoRemoveWorktrees>(|tx, SwitchParams { project_id, enabled }| {
        edit(tx, project_id, |project| project.auto_remove_worktrees = Some(enabled))
    });
    routes.write::<SetAutoArchiveMergedPr>(|tx, SwitchParams { project_id, enabled }| {
        edit(tx, project_id, |project| project.auto_archive_merged_pr = Some(enabled))
    });
    routes.call::<Look, _>(|ctx, ProjectParams { project_id }| {
        in_background(move || {
            look_at(ctx.app, Some(project_id))?;
            let Project { repository, missing, .. } = ctx.app.read(|view| view.get(project_id))?;
            Ok(Looked { repository, missing })
        })
    });
    routes.call::<Browse, _>(|ctx, BrowseParams { path }| in_background(move || folders::browse(ctx, path)));
    routes.call::<ListFiles, _>(|ctx, asked| async move {
        let project = ctx.app.read(|view| view.get::<Project>(asked.project_id))?;
        let limit = asked.limit.unwrap_or(OFFERED).clamp(1, MOST_OFFERED);
        find::files(ctx, project.path.into(), asked.query, limit).await
    });
    routes.call::<Drafts, _>(|ctx, _| in_background(move || drafts(ctx)));
    routes.read::<Icon>(icon::image);
    routes.call::<RefreshIcon, _>(icon::refresh);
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
    let read = |row: &rusqlite::Row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)));
    Ok(db.all(PUT_AWAY, [one], read)?.into_iter().collect())
}

/// The index `threads_placed` answers it alone.
const PUT_AWAY: &str = "SELECT project, count(*), count(done), max(moved)
    FROM projects CROSS JOIN threads ON project = projects.id AND archived = 1 AND beside = 0
    WHERE ?1 IS NULL OR projects.id = ?1 GROUP BY projects.id";

/// The name of every project there is or was, and whether it was taken off the list.
pub fn names(db: &Db) -> Result<Vec<(ProjectId, String, bool)>> {
    let all = "SELECT id, data ->> 'name', 0 FROM projects
               UNION ALL SELECT data ->> '$.project.id', data ->> '$.project.name', 1 FROM documents
                WHERE id GLOB 'removed/*'";
    db.all(all, [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
}

/// A project as the clients receive it.
fn counted(project: Project, (archived, done, last): PutAway) -> Project {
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

fn shown(db: &Db, project: Project) -> Result<Project> {
    let away = put_away(db, Some(project.id))?.remove(&project.id).unwrap_or_default();
    Ok(counted(project, away))
}

fn list(db: &Db) -> Result<Vec<Project>> {
    let mut away = put_away(db, None)?;
    let projects = db.rows::<Project>("ORDER BY rowid", [])?.into_iter();
    let mut away = |project: &Project| away.remove(&project.id).unwrap_or_default();
    Ok(projects.map(|project| (away(&project), project)).map(|(away, project)| counted(project, away)).collect())
}

pub fn one(db: &Db, id: ProjectId) -> Result<Option<Project>> {
    db.find::<Project>(id)?.map(|project| shown(db, project)).transpose()
}

/// The project of a conversation, if it has one that is still on the list.
pub fn of(db: &Db, thread: &Thread) -> Result<Option<Project>> {
    Ok(thread.project_id.map(|id| db.find::<Project>(id)).transpose()?.flatten())
}

pub fn updated(db: &Db, id: ProjectId) -> Result<Option<Updated>> {
    Ok(one(db, id)?.map(Updated))
}

pub fn edit(tx: &mut Tx, id: ProjectId, change: impl FnOnce(&mut Project)) -> Result<Project> {
    let mut was_archived = false;
    let row = tx.edit(id, |project: &mut Project| {
        was_archived = project.archived.is_some();
        change(project);
    })?;
    if was_archived && row.archived.is_none() {
        unsent::back(tx, id)?;
    }
    one(tx, id)?.ok_or_else(|| Error::missing(Project::NAME, id))
}

/// A name as it is kept, or why it is none.
fn named(method: &str, name: &str, longest: usize) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.encode_utf16().count() > longest || name.contains(char::is_control) {
        let expected = format!("a string of 1 to {longest} characters after trimming, without control characters");
        refuse!({ "field": "name", "expected": expected }, "{method}.name must be {expected}");
    }
    Ok(name.into())
}

/// The project, unless it is the one that stays as it is, for that `why`.
fn not_drafts(db: &Db, id: ProjectId, why: &str) -> Result<Project> {
    let project = db.get::<Project>(id)?;
    if project.kind == Some(ProjectKind::Drafts) {
        refuse!({ "field": "projectId", "projectId": id, "expected": "a project other than the drafts" }, "{why}");
    }
    Ok(project)
}

fn rename(tx: &mut Tx, RenameParams { project_id, name }: RenameParams) -> Result<Project> {
    tx.get::<Project>(project_id)?;
    let name = named(Rename::NAME, &name, LONGEST_NAME)?;
    let project = not_drafts(tx, project_id, "the drafts project has a localized system name")?;
    if project.name == name {
        return shown(tx, project);
    }
    edit(tx, project_id, |project| project.name = name)
}

/// Only that it is away changes: its conversations, their processes and its folder stay as they are.
fn archive(tx: &mut Tx, ArchiveParams { project_id, archived }: ArchiveParams) -> Result<Project> {
    let archived = archived.unwrap_or(true).then_some(true);
    let project = match archived {
        Some(_) => {
            not_drafts(tx, project_id, "the drafts project cannot be archived: a thread with no folder lands in it")?
        }
        None => tx.get(project_id)?,
    };
    if project.archived == archived {
        return shown(tx, project);
    }
    edit(tx, project_id, |project| project.archived = archived)
}

fn set_worktree_default(ctx: Ctx, SwitchParams { project_id, enabled }: SwitchParams) -> Result<Project> {
    let project = ctx.app.read(|view| view.get::<Project>(project_id))?;
    if enabled {
        folders::look_for(ctx.app, &project)?;
    }
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let project = tx.get::<Project>(project_id)?;
        if enabled && (!project.repository || project.kind.is_some()) {
            refuse!(
                {
                    "field": "projectId", "projectId": project_id,
                    "expected": "a Git repository other than the drafts project"
                },
                "projects.setWorktreeDefault.projectId must name a Git repository"
            );
        }
        if (project.worktree_default == Some(true)) == enabled {
            return shown(tx, project);
        }
        edit(tx, project_id, |project| project.worktree_default = enabled.then_some(true))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_project_counts_opens_no_conversation() {
        let db = Db::empty();
        assert!(!db.opens(PUT_AWAY, "threads"));
        assert!(db.opens("SELECT count(data ->> 'title') FROM threads WHERE project = ?1", "threads"));
    }
}
