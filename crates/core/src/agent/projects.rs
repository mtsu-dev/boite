//! The projects of the user as an agent sees them, and what it does to their list: it makes a folder one, or groups
//! them, as a person does in the sidebar.

use super::start::may_reach;
use crate::{
    error::{Error, Result, refuse},
    mochis::{self, Mochi},
    projects,
    router::Ctx,
    store::{Db, Tx, View},
    team::{
        self,
        far::{self, wire::Folder},
    },
    threads, turns,
};
use api::{
    ThreadId,
    agent::{AddProjectParams, AddedProject, CategoriesParams, Change, Grouped, Known},
    messages::{Part, Text},
    projects::{
        AddCategoryParams, AddParams, Category, CategoryParams, OrderParams, Project, ProjectKind,
        RenameCategoryParams, SetCategoryParams,
    },
    threads::{Thread, ThreadParams},
};
use serde_json::json;
use tokio::task::spawn_blocking;

pub fn list(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<Vec<Known>> {
    let own = view.get::<Thread>(thread_id)?;
    let kept = view.rows::<Project>("WHERE NOT coalesce(data ->> 'archived', 0) ORDER BY rowid", [])?;
    kept.into_iter().map(|project| known(view, &own, project)).collect()
}

fn known(db: &Db, own: &Thread, project: Project) -> Result<Known> {
    let current = Some(project.id) == own.project_id;
    told(db, project, current)
}

pub fn told(db: &Db, project: Project, current: bool) -> Result<Known> {
    let Project { id, name, path, repository, kind, category, .. } = project;
    let categories: Vec<Category> = db.document(projects::CATEGORIES)?;
    Ok(Known {
        id,
        name,
        path,
        repository,
        drafts: kind == Some(ProjectKind::Drafts),
        current,
        category: categories.into_iter().find(|one| Some(&one.id) == category.as_ref()).map(|one| one.name),
    })
}

/// Only an agent that a person speaks to changes the list. Its mochi, when it is one.
fn caller(db: &Db, id: ThreadId, what: &str) -> Result<(Thread, Option<Mochi>)> {
    let thread = db.get::<Thread>(id)?;
    if team::is_child(db, &thread)? {
        refuse!("a delegated agent or workflow step cannot {what}; ask its parent");
    }
    if thread.archived {
        refuse!("an archived thread cannot {what}");
    }
    let mochi = if thread.agent_session_id.is_some() { mochis::of_thread(db, id)? } else { None };
    Ok((thread, mochi))
}

/// A mochi works in every project that is there, but for the drafts of its person.
fn refuse_closed(mochi: Option<&Mochi>, project: &Project) -> Result<()> {
    match mochi {
        Some(_) => match mochis::closed(project) {
            Some(why) => refuse!("{why}"),
            None => Ok(()),
        },
        None => Ok(()),
    }
}

fn may_add(db: &Db, id: ThreadId) -> Result<()> {
    let (thread, mochi) = caller(db, id, "add projects")?;
    match &mochi {
        Some(mochi) if mochi.profile.builtin.is_some() => {
            refuse!("{} is a built-in mochi: it adds no projects", mochi.name())
        }
        Some(mochi) if mochi.config().add_projects != Some(true) => refuse!(
            "the owner has not let {} add projects; ask with boite settings mochi request addProjects true --why \
             <reason>",
            mochi.name()
        ),
        Some(_) => Ok(()),
        None => may_reach(db, &thread, None, "add a project", "agent.addProject"),
    }
}

pub async fn add(ctx: Ctx, asked: AddProjectParams) -> Result<AddedProject> {
    let AddProjectParams { thread_id, path, name, machine } = asked;
    if let Some(machine) = machine {
        // The path is one of that machine, which is the one to look at it.
        ctx.app.read(|view| {
            if caller(view, thread_id, "add projects")?.1.is_some() {
                refuse!({ "field": "machine" }, "a mochi adds projects on its own machine only");
            }
            may_add(view, thread_id)
        })?;
        return far::folders::add(ctx, thread_id, Folder { path, name }, &machine).await;
    }
    spawn_blocking(move || {
        let folder = projects::folder(&path, |_| Ok(()))?.to_string_lossy().into_owned();
        // What is there already is told whatever this agent may do, and stays as it is.
        let found = ctx.app.read(|view| {
            let (thread, mochi) = caller(view, thread_id, "add projects")?;
            let Some(project) = projects::at(view, &folder)? else {
                // The folder of the drafts is there before it is a project.
                if mochi.is_some() && projects::kind(&folder) == Some(ProjectKind::Drafts) {
                    refuse!("{folder} is the Drafts folder: a mochi starts no thread there");
                }
                return Ok(None);
            };
            refuse_closed(mochi.as_ref(), &project)?;
            Ok(Some(AddedProject { project: known(view, &thread, project)?, added: false, machine: None }))
        })?;
        if let Some(found) = found {
            return Ok(found);
        }
        ctx.app.read(|view| may_add(view, thread_id))?;
        let project = projects::add(ctx, AddParams { path, name }, |tx, project| {
            may_add(tx, thread_id)?;
            let text = format!("The agent added the project {} ({}).", project.name, project.path);
            turns::note(tx, thread_id, Part::Text(Text { text, ..Text::default() }))
        })?;
        ctx.app.read(|view| {
            let thread = view.get::<Thread>(thread_id)?;
            Ok(AddedProject { project: known(view, &thread, project)?, added: true, machine: None })
        })
    })
    .await?
}

/// Reads the categories, or changes them first. They and the projects go by their id or by their name.
pub fn categories(tx: &mut Tx, CategoriesParams { thread_id, action }: CategoriesParams) -> Result<Vec<Grouped>> {
    let all: Vec<Category> = tx.document(projects::CATEGORIES)?;
    let named = |name: &str| match all.iter().find(|one| one.id == name).or_else(|| projects::same(&all, name.trim())) {
        Some(category) => Ok(category.id.clone()),
        None => Err(Error::Gone(
            format!("agent.projectCategories: no category is named {name:?}; boite projects categories lists them"),
            json!({ "field": "category", "expected": "a category name or id" }),
        )),
    };
    let mochi = match action {
        Change::List => None,
        _ => caller(tx, thread_id, "change project categories")?.1,
    };
    let check = |project: &Project| refuse_closed(mochi.as_ref(), project);
    match action {
        Change::List => {}
        Change::Add { name } => drop(projects::add_category(tx, AddCategoryParams { name })?),
        Change::Rename { category, name } => {
            projects::rename_category(tx, RenameCategoryParams { category_id: named(&category)?, name })?;
        }
        Change::Remove { category } => {
            let category_id = named(&category)?;
            in_category(tx, &category_id)?.iter().try_for_each(check)?;
            projects::remove_category(tx, CategoryParams { category_id })?;
        }
        Change::Order { categories } => {
            let mut category_ids: Vec<String> = vec![];
            for id in categories.iter().map(|name| named(name)).chain(all.iter().map(|one| Ok(one.id.clone()))) {
                let id = id?;
                if !category_ids.contains(&id) {
                    category_ids.push(id);
                }
            }
            projects::order_categories(tx, OrderParams { category_ids })?;
        }
        Change::Set { project, category } => {
            let project = threads::project(tx, &project)?;
            check(&project)?;
            let category_id = category.map(|name| named(&name)).transpose()?;
            projects::set_category(tx, SetCategoryParams { project_id: project.id, category_id })?;
        }
    }
    let all: Vec<Category> = tx.document(projects::CATEGORIES)?;
    let grouped = all.into_iter().map(|Category { id, name }| {
        let projects = in_category(tx, &id)?.into_iter().map(|project| project.name).collect();
        Ok(Grouped { id, name, projects })
    });
    grouped.collect()
}

fn in_category(db: &Db, id: &str) -> Result<Vec<Project>> {
    db.rows("WHERE data ->> 'category' = ?1 AND NOT coalesce(data ->> 'archived', 0) ORDER BY rowid", [id])
}
