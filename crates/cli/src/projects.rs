//! `boite projects`: the projects of the user and how they are grouped, from a terminal or for an agent in its thread.

use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{
    Empty,
    agent::{self, AddProjectParams, AddedProject, CategoriesParams, Change, Grouped, Known},
    projects::{
        self, AddCategoryParams, AddParams, Category, CategoryParams, OrderParams, Project, ProjectKind,
        RenameCategoryParams, SetCategoryParams,
    },
    threads::ThreadParams,
};
use std::path;

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    if let Some(thread_id) = boite.agent {
        let known = boite.call::<agent::Projects>(ThreadParams { thread_id }).await?;
        return Said::new(known.iter().map(line), &known);
    }
    let all = kept(&boite).await?;
    let categories = boite.call::<projects::Categories>(Empty {}).await?;
    let lines = all.iter().cloned().map(|Project { id, name, path, repository, kind, category, .. }| {
        let category = categories.iter().find(|one| Some(&one.id) == category.as_ref()).map(|one| one.name.clone());
        let drafts = kind == Some(ProjectKind::Drafts);
        line(&Known { id, name, path, repository, drafts, current: false, category })
    });
    Said::new(lines, &all)
}

fn line(Known { id, name, path, repository, drafts, current, category }: &Known) -> String {
    let word = |said: bool, word: &'static str| if said { word } else { "" };
    let (here, git, drafts) =
        (word(*current, " (this thread)"), word(!repository, " no-git"), word(*drafts, " drafts"));
    let category = category.as_ref().map(|name| format!(" category {name:?}")).unwrap_or_default();
    format!("{id} {name:?} {path}{here}{git}{drafts}{category}")
}

/// Those that were not put away.
async fn kept(boite: &Boite) -> Result<Vec<Project>> {
    let mut all = boite.call::<projects::List>(Empty {}).await?;
    all.retain(|project| project.archived != Some(true));
    Ok(all)
}

pub async fn add(boite: Boite) -> Result<Said> {
    let (typed, name) = (boite.rest(0, "a folder")?, boite.args.text("--name").map(Into::into));
    let machine = boite.args.text("--machine").map(str::to_owned);
    if machine.is_some() && boite.agent.is_none() {
        bail!("projects add --machine is for an agent in a thread; from a terminal, reach that machine with --core");
    }
    // A folder elsewhere goes as it was typed: only that machine can tell what it is there.
    let path = if machine.is_some() { typed } else { path::absolute(typed)?.to_string_lossy().into_owned() };
    let lines = |id: String, name: &str, path: &str, repository: bool| {
        let git = if repository { "yes" } else { "no" };
        vec![format!("project: {id}"), format!("name: {name}"), format!("path: {path}"), format!("git: {git}")]
    };
    let Some(thread_id) = boite.agent else {
        let project = boite.call::<projects::Add>(AddParams { path, name }).await?;
        return Said::new(lines(project.id.to_string(), &project.name, &project.path, project.repository), &project);
    };
    let answer = boite.call::<agent::AddProject>(AddProjectParams { thread_id, path, name, machine }).await?;
    let AddedProject { project: Known { id, name, path, repository, .. }, added, machine } = &answer;
    let mut said = lines(id.to_string(), name, path, *repository);
    said.extend(machine.iter().map(|name| format!("machine: {name}")));
    said.push(match (added, machine) {
        (true, None) => "Added. boite thread new accepts it by name, id or folder.".into(),
        (true, Some(on)) => {
            format!("Added on {on}. boite thread new --machine {on} accepts it by name, id or folder.")
        }
        (false, None) => "Already a project; nothing changed.".into(),
        (false, Some(on)) => format!("Already a project on {on}; nothing changed."),
    });
    Said::new(said, &answer)
}

pub async fn categories(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    change(boite, Change::List).await
}

pub async fn add_category(boite: Boite) -> Result<Said> {
    let name = boite.rest(0, "a name")?;
    change(boite, Change::Add { name }).await
}

pub async fn rename_category(boite: Boite) -> Result<Said> {
    let (category, name) = (boite.word(0, "a category")?.into(), boite.rest(1, "its new name")?);
    change(boite, Change::Rename { category, name }).await
}

pub async fn remove_category(boite: Boite) -> Result<Said> {
    let category = boite.rest(0, "a category")?;
    change(boite, Change::Remove { category }).await
}

pub async fn order_categories(boite: Boite) -> Result<Said> {
    boite.word(0, "the categories in their new order")?;
    let categories = boite.args.words.clone();
    change(boite, Change::Order { categories }).await
}

pub async fn set_category(boite: Boite) -> Result<Said> {
    let (project, category) = (boite.word(0, "a project")?.into(), Some(boite.rest(1, "a category")?));
    change(boite, Change::Set { project, category }).await
}

pub async fn clear_category(boite: Boite) -> Result<Said> {
    let project = boite.rest(0, "a project")?;
    change(boite, Change::Set { project, category: None }).await
}

async fn change(boite: Boite, action: Change) -> Result<Said> {
    let now = match boite.agent {
        Some(thread_id) => boite.call::<agent::Categories>(CategoriesParams { thread_id, action }).await?,
        None => change_own(&boite, action).await?,
    };
    if now.is_empty() {
        return Said::new(["No categories. boite projects category add <name> makes one.".into()], &now);
    }
    let lines = now.iter().map(|Grouped { id, name, projects }| {
        let names: Vec<_> = projects.iter().map(|name| format!("{name:?}")).collect();
        format!("{id} {name:?}: {}", if names.is_empty() { "no project".into() } else { names.join(", ") })
    });
    Said::new(lines, &now)
}

/// The owner has the methods of the sidebar, which take ids: the names typed in a terminal are looked up here.
async fn change_own(boite: &Boite, action: Change) -> Result<Vec<Grouped>> {
    let is = |name: &str, typed: &str| name.trim().to_lowercase() == typed.trim().to_lowercase();
    let all = boite.call::<projects::Categories>(Empty {}).await?;
    let named = |typed: &str| {
        let found = all.iter().find(|one| one.id == typed).or_else(|| all.iter().find(|one| is(&one.name, typed)));
        let found = found.map(|category| category.id.clone());
        found.with_context(|| format!("no category is named {typed:?}; boite projects categories lists them"))
    };
    match action {
        Change::List => {}
        Change::Add { name } => drop(boite.call::<projects::AddCategory>(AddCategoryParams { name }).await?),
        Change::Rename { category, name } => {
            let category_id = named(&category)?;
            boite.call::<projects::RenameCategory>(RenameCategoryParams { category_id, name }).await?;
        }
        Change::Remove { category } => {
            let category_id = named(&category)?;
            boite.call::<projects::RemoveCategory>(CategoryParams { category_id }).await?;
        }
        Change::Order { categories } => {
            let mut category_ids = categories.iter().map(|typed| named(typed)).collect::<Result<Vec<_>>>()?;
            category_ids.extend(all.iter().map(|one| one.id.clone()));
            let mut seen = std::collections::HashSet::new();
            category_ids.retain(|id| seen.insert(id.clone()));
            boite.call::<projects::OrderCategories>(OrderParams { category_ids }).await?;
        }
        Change::Set { project, category } => {
            let mut found = kept(boite).await?;
            found.retain(|one| one.id.to_string() == project || is(&one.name, &project));
            let project_id = match &found[..] {
                [one] => one.id,
                [] => bail!("no project {project} in Boite"),
                _ => bail!("{} projects are named {project}; name one by its id", found.len()),
            };
            let category_id = category.map(|typed| named(&typed)).transpose()?;
            boite.call::<projects::SetCategory>(SetCategoryParams { project_id, category_id }).await?;
        }
    }
    let (now, kept) = (boite.call::<projects::Categories>(Empty {}).await?, kept(boite).await?);
    let grouped = now.into_iter().map(|Category { id, name }| {
        let own = kept.iter().filter(|project| project.category.as_ref() == Some(&id));
        Grouped { projects: own.map(|project| project.name.clone()).collect(), id, name }
    });
    Ok(grouped.collect())
}
