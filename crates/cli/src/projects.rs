//! `boite projects`: the projects of the user and how they are grouped, from a terminal or for an agent in its thread.

use crate::{
    boite::{Boite, Said, word},
    rows, usage,
};
use anyhow::Result;
use api::{
    Empty,
    agent::{self, AddProjectParams, AddedProject, CategoriesParams, Change, Grouped, Known},
    projects::{
        self, AddCategoryParams, AddParams, ArchiveParams, Category, CategoryParams, OrderParams, Project, ProjectKind,
        ProjectParams, RenameCategoryParams, SetCategoryParams,
    },
    threads::ThreadParams,
    worktrees::{Action, Cleanup, CleanupParams, Item, Recoveries, Recovery},
};
use serde_json::json;
use std::path;

const CATEGORY: &str = "projects category add <name> | rename <category> <name> | remove <category> | \
    order <category>... | set <project> <category> | clear <project>";

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    if let Some(thread_id) = boite.thread {
        let known = boite.call::<agent::Projects>(ThreadParams { thread_id }).await?;
        return Said::new(known.iter().map(line), &known);
    }
    let all = boite.call::<projects::List>(Empty {}).await?;
    let categories = boite.call::<projects::Categories>(Empty {}).await?;
    let kept = all.iter().filter(|project| project.archived != Some(true)).cloned();
    let lines = kept.map(|Project { id, name, path, repository, kind, category, .. }| {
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
    let category = category.as_ref().map(|name| format!(" category {}", json!(name))).unwrap_or_default();
    format!("{id} {} {path}{here}{git}{drafts}{category}", json!(name))
}

/// Those that were not put away.
async fn kept(boite: &Boite) -> Result<Vec<Project>> {
    let mut all = boite.call::<projects::List>(Empty {}).await?;
    all.retain(|project| project.archived != Some(true));
    Ok(all)
}

pub async fn add(boite: Boite) -> Result<Said> {
    let folder = boite.text(0, "projects add needs a folder")?.trim().to_string();
    let machine = boite.args.own("--machine");
    if machine.is_some() && boite.thread.is_none() {
        usage!("projects add --machine is for an agent in a thread; from a terminal, reach that machine with --core");
    }
    // A folder of another machine is a path there, which that one checks.
    let is_elsewhere = machine.is_some() || boite.args.has("--core");
    let path = if is_elsewhere { folder } else { path::absolute(folder)?.to_string_lossy().into_owned() };
    let name = boite.args.text("--name").map(Into::into);
    let lines = |id: String, name: &str, path: &str, repository: bool| {
        let git = if repository { "yes" } else { "no" };
        vec![format!("project: {id}"), format!("name: {name}"), format!("path: {path}"), format!("git: {git}")]
    };
    let Some(thread_id) = boite.thread else {
        let project = boite.call::<projects::Add>(AddParams { path, name }).await?;
        return Said::new(lines(project.id.to_string(), &project.name, &project.path, project.repository), &project);
    };
    let answer = boite.call::<agent::AddProject>(AddProjectParams { thread_id, path, name, machine }).await?;
    let AddedProject { project: Known { id, name, path, repository, .. }, added, machine } = &answer;
    let mut said = lines(id.to_string(), name, path, *repository);
    said.extend(machine.iter().map(|there| format!("machine: {there}")));
    said.push(match (added, machine) {
        (true, None) => "Added. boite thread new and boite thread move accept it by name, id or folder.".into(),
        (false, None) => "Already a project; nothing changed.".into(),
        (true, Some(there)) => {
            format!("Added on {there}. boite thread new --machine {there} accepts it by name, id or folder.")
        }
        (false, Some(there)) => format!("Already a project on {there}; nothing changed."),
    });
    Said::new(said, &answer)
}

pub async fn archive(boite: Boite) -> Result<Said> {
    put_away(boite, true).await
}

pub async fn unarchive(boite: Boite) -> Result<Said> {
    put_away(boite, false).await
}

async fn put_away(boite: Boite, archived: bool) -> Result<Said> {
    let Project { id, name, .. } = named(&boite).await?;
    let project = boite.call::<projects::Archive>(ArchiveParams { project_id: id, archived: Some(archived) }).await?;
    Said::new([format!("{}: {name}", if archived { "archived" } else { "unarchived" })], &project)
}

pub async fn remove(boite: Boite) -> Result<Said> {
    let Project { id, name, .. } = named(&boite).await?;
    let done = boite.call::<projects::Remove>(ProjectParams { project_id: id }).await?;
    Said::new([format!("removed: {name}; its folder stays on disk")], &done)
}

/// The project that the words name, for what only the owner does to one.
async fn named(boite: &Boite) -> Result<Project> {
    let typed = boite.text(0, &format!("{} needs a project", boite.called))?;
    boite.owner_only(&boite.called)?;
    let all = boite.call::<projects::List>(Empty {}).await?;
    rows::of_owner(&all, typed.trim()).cloned()
}

/// What Boite keeps of worktrees that are gone.
pub async fn recoveries(boite: Boite) -> Result<Said> {
    if !boite.is_owner() {
        usage!("projects recoveries is owner only");
    }
    if !boite.args.words.is_empty() {
        usage!("projects recoveries takes no arguments");
    }
    let kept = boite.call::<Recoveries>(Empty {}).await?;
    let line = |it: &Recovery| {
        let commit = it.commit.as_deref().unwrap_or("commit unknown");
        format!("{} (from {}, {commit})", it.recovery_path, it.path)
    };
    let lines = kept.iter().map(line).collect();
    Said::new(if kept.is_empty() { vec!["No worktree recoveries.".into()] } else { lines }, &kept)
}

/// What the cleanup of the worktrees would do, or what it did.
pub async fn cleanup(boite: Boite) -> Result<Said> {
    if !boite.is_owner() {
        usage!("projects cleanup is owner only");
    }
    let apply = match boite.args.words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => false,
        ["apply"] => true,
        _ => usage!("projects cleanup takes only apply"),
    };
    let report = boite.call::<Cleanup>(CleanupParams { apply }).await?;
    let mut lines: Vec<_> = report.items.iter().map(|item| swept(item, report.applied)).collect();
    let count = |action| report.items.iter().filter(|item| item.action == action).count();
    let (gone, retired) = (count(Action::Remove), count(Action::Retire));
    let done = if report.applied { "done" } else { "planned" };
    let kept = count(Action::Keep);
    lines.push(format!("{gone} to remove, {retired} to retire (branch kept), {kept} kept; {done}."));
    if !report.applied && gone + retired > 0 {
        lines.push("Run boite projects cleanup apply to do it.".into());
    }
    Said::new(lines, &report)
}

fn swept(item: &Item, applied: bool) -> String {
    let branch = item.branch.as_ref().map(|branch| format!(" ({branch})")).unwrap_or_default();
    let state = match &item.error {
        Some(error) => format!(" failed: {error}"),
        None if applied && item.action != Action::Keep && item.done != Some(true) => " not done".into(),
        None => String::new(),
    };
    format!("{} {} {}{branch}: {}{state}", word(&item.action), word(&item.kind), item.path, item.reason)
}

pub async fn categories(boite: Boite) -> Result<Said> {
    match boite.args.words.first() {
        None => change(boite, Change::List).await,
        Some(_) if boite.called == "projects categories" => {
            usage!("projects categories takes no arguments; {CATEGORY}")
        }
        Some(verb) => usage!("projects category: unknown action {verb}; {CATEGORY}"),
    }
}

pub async fn add_category(boite: Boite) -> Result<Said> {
    let name = boite.rest(0, "a name")?;
    change(boite, Change::Add { name }).await
}

pub async fn rename_category(boite: Boite) -> Result<Said> {
    let category = boite.word(0, "the category and its new name")?.into();
    let name = boite.rest(1, "a new name")?;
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
    let project = boite.word(0, "a project and a category")?.into();
    let category = Some(boite.rest(1, "a category")?);
    change(boite, Change::Set { project, category }).await
}

pub async fn clear_category(boite: Boite) -> Result<Said> {
    let project = boite.rest(0, "a project")?;
    change(boite, Change::Set { project, category: None }).await
}

async fn change(boite: Boite, action: Change) -> Result<Said> {
    let now = match boite.thread {
        Some(thread_id) => boite.call::<agent::Categories>(CategoriesParams { thread_id, action }).await?,
        None => change_own(&boite, action).await?,
    };
    if now.is_empty() {
        return Said::new(["No categories. boite projects category add <name> makes one.".into()], &now);
    }
    let lines = now.iter().map(|Grouped { id, name, projects }| {
        let names: Vec<_> = projects.iter().map(|name| json!(name).to_string()).collect();
        format!("{id} {}: {}", json!(name), if names.is_empty() { "no project".into() } else { names.join(", ") })
    });
    Said::new(lines, &now)
}

/// The owner has the methods of the sidebar, which take ids: the names typed in a terminal are looked up here.
async fn change_own(boite: &Boite, action: Change) -> Result<Vec<Grouped>> {
    let is = |name: &str, typed: &str| name.trim().to_lowercase() == typed.trim().to_lowercase();
    let all = boite.call::<projects::Categories>(Empty {}).await?;
    let named = |typed: &str| -> Result<String> {
        let found = all.iter().find(|one| one.id == typed).or_else(|| all.iter().find(|one| is(&one.name, typed)));
        match found {
            Some(category) => Ok(category.id.clone()),
            None => usage!("no category is named {}; boite projects categories lists them", json!(typed)),
        }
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
                [] => usage!("no project {project} in Boite; boite projects lists them"),
                _ => usage!("{} projects are named {project}; name one by its id", found.len()),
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
