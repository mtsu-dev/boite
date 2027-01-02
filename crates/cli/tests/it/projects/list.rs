//! What a person and their phone do to the list of projects.

use crate::{
    core::{Core, Folder, git, write},
    workspace::converse,
};
use api::{
    Empty, Problem, ProjectId,
    projects::{self, CategoriesChanged, Project, ProjectKind, Updated},
    threads::{self, Thread},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

async fn add(core: &Core, path: &Path) -> Project {
    core.ask::<projects::Add>(json!({ "path": path })).await
}

async fn listed(core: &Core, id: ProjectId) -> Project {
    let all = core.call::<projects::List>(Empty {}).await;
    all.into_iter().find(|project| project.id == id).unwrap()
}

/// The names of what the core said of projects since somebody last listened.
fn heard(core: &mut Core) -> Vec<String> {
    let names = core.heard().into_iter().map(|told| told.name);
    names.filter(|name| name.starts_with("project.")).collect()
}

fn why(problem: &Problem) -> (&str, &str) {
    let data = problem.data.as_ref().unwrap();
    (data["field"].as_str().unwrap(), data["reason"].as_str().unwrap_or_default())
}

#[tokio::test]
async fn a_project_is_put_away_and_named_and_every_client_hears_it_once() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let id = thread.project_id.unwrap();
    let with = |more: Value| {
        let mut params = json!({ "projectId": id });
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        params
    };
    heard(&mut core);
    for _ in 0..2 {
        assert_eq!(core.ask::<projects::Archive>(with(json!({}))).await.archived, Some(true));
        assert_eq!(core.ask::<projects::Rename>(with(json!({ "name": " Shop " }))).await.name, "Shop");
    }
    assert_eq!(heard(&mut core), ["project.updated", "project.updated"], "what is so already is no news");
    for name in ["Two\nlines", "A\u{7}bell", "\u{1b}[31mRed"] {
        let refused = core.refused::<projects::Rename>(with(json!({ "name": name }))).await;
        assert_eq!(why(&refused).0, "name");
        assert!(refused.message.ends_with("without control characters"), "{refused}");
        assert_eq!(why(&core.refused::<projects::AddCategory>(json!({ "name": name })).await).0, "name");
        let add = json!({ "path": folder.path(), "name": name });
        assert_eq!(why(&core.refused::<projects::Add>(add).await).0, "name");
    }
    assert_eq!(listed(&core, id).await.name, "Shop");
    assert!(!core.row(thread.id).await.archived, "its conversations stay as they are");

    core.stop().await;
    let mut core = Core::start(&folder).await;
    let kept = listed(&core, id).await;
    assert_eq!((&*kept.name, kept.archived), ("Shop", Some(true)));
    core.turn(thread.id, "again").await;
    assert_eq!(listed(&core, id).await.archived, Some(true), "it stays away while an old one goes on");
    converse(&core, &kept, json!({})).await.unwrap();
    core.hear::<Updated>(|told| told.0.archived.is_none()).await;

    // It counts what is put away in it, and says so each time.
    let archive = |archived: bool| json!({ "threadId": thread.id, "archived": archived });
    core.ask::<threads::Archive>(archive(true)).await;
    let told = core.hear::<Updated>(|told| told.0.archived_threads == Some(1)).await.0;
    let row = core.ask::<threads::Get>(json!({ "threadId": thread.id })).await;
    let row: Thread = serde_json::from_str(row.text()).unwrap();
    assert_eq!((told.archived_activity_at, row.archived_at.is_some()), (row.last_user_message_at, true));
    assert_eq!(told.done_threads, None, "a person put it away, and nobody said that it is done");
    core.ask::<threads::Archive>(archive(false)).await;
    let told = core.hear::<Updated>(|told| told.0.archived_threads.is_none()).await.0;
    assert_eq!(told.archived_activity_at, None);
    core.ask::<threads::Archive>(json!({ "threadId": thread.id, "onlyIfIdle": true })).await;
    let told = core.hear::<Updated>(|told| told.0.archived_threads == Some(1)).await.0;
    assert_eq!(told.done_threads, Some(1));

    for (name, params) in [("", json!({ "name": "  " })), ("long", json!({ "name": "x".repeat(1025) }))] {
        let problem = core.refused::<projects::Rename>(with(params)).await;
        assert_eq!(why(&problem).0, "name", "{name}: {problem}");
    }
    let drafts = core.call::<projects::Drafts>(Empty {}).await;
    assert_eq!(drafts.kind, Some(ProjectKind::Drafts));
    let about = json!({ "projectId": drafts.id, "name": "Mine" });
    for (problem, says) in [
        (core.refused::<projects::Archive>(about.clone()).await, "the drafts project cannot be archived"),
        (core.refused::<projects::Remove>(about.clone()).await, "the drafts project cannot be removed"),
        (core.refused::<projects::Rename>(about).await, "the drafts project has a localized system name"),
    ] {
        assert!(problem.message.starts_with(says), "{problem}");
    }
    core.stop().await;
}

#[tokio::test]
async fn the_folder_of_the_drafts_is_theirs_however_it_came_on_the_list() {
    let folder = Folder::new();
    let [first, second] = ["First", "Second"].map(|name| folder.path().join(name));
    fs::create_dir_all(&first).unwrap();
    let env = |drafts: &Path| [("BOITE_DRAFTS_DIR", drafts.to_string_lossy().into_owned())];
    let core = Core::start_with(&folder, env(&first)).await;
    // The disk of Windows tells no small letter from a capital.
    let typed = first.to_string_lossy().into_owned();
    let typed = if cfg!(windows) { typed.to_lowercase() } else { typed };
    let added = core.ask::<projects::Add>(json!({ "path": typed, "name": "Mine" })).await;
    let drafts = core.call::<projects::Drafts>(Empty {}).await;
    assert_eq!((added.kind, drafts.id, drafts.kind), (Some(ProjectKind::Drafts), added.id, added.kind));
    core.stop().await;

    // A person has their documents elsewhere since: what was the folder of the drafts is one like the others.
    let core = Core::start_with(&folder, env(&second)).await;
    let drafts = core.call::<projects::Drafts>(Empty {}).await;
    assert_eq!((Path::new(&drafts.path), drafts.kind), (&*second, Some(ProjectKind::Drafts)));
    assert_eq!(listed(&core, added.id).await.kind, None);
    core.ask::<projects::Rename>(json!({ "projectId": added.id, "name": "Old drafts" })).await;
    core.stop().await;
}

#[tokio::test]
async fn a_person_looks_through_folders_to_add_one() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let root = folder.path().join("projects");
    for name in ["beta", "Alpha", ".hidden", ".boite"] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    write(&root, "notes.txt", "none");
    let look = |path: &Path| json!({ "path": path });
    let shown = core.ask::<projects::Browse>(look(&root)).await;
    assert_eq!((Path::new(&shown.path), shown.parent.as_deref()), (&*root, root.parent().and_then(Path::to_str)));
    let names: Vec<_> = shown.directories.iter().map(|folder| &*folder.name).collect();
    assert_eq!(names, ["Alpha", "beta", ".boite", ".hidden"], "those a program hides come last, and files never");

    for (path, reason) in
        [(root.join("gone"), "missing"), (root.join("notes.txt"), "not-a-folder"), ("projects".into(), "relative")]
    {
        let browsed = core.refused::<projects::Browse>(look(&path)).await;
        let added = core.refused::<projects::Add>(look(&path)).await;
        assert_eq!((why(&browsed), why(&added)), (("path", reason), ("path", reason)), "{browsed} and {added}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let closed = root.join("beta");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        // Whoever is root reads it all the same.
        if fs::read_dir(&closed).is_err() {
            assert_eq!(why(&core.refused::<projects::Browse>(look(&closed)).await), ("path", "unreadable"));
        }
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
    }
    core.stop().await;
}

/// The disk of a Mac opens `photos` when `Photos` is there. A link keeps its name, and not that of what it leads to.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_folder_is_one_project_however_it_is_spelled() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (real, link) = (folder.path().join("Photos/Été"), folder.path().join("Lien"));
    fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(folder.path().join("Photos"), &link).unwrap();
    let first = add(&core, &real).await;
    for spelled in ["photos/été", "PHOTOS/E\u{301}te\u{301}"] {
        let again = add(&core, &folder.path().join(spelled)).await;
        assert_eq!((again.id, &again.path), (first.id, &first.path), "{spelled}");
    }
    assert!(add(&core, &link).await.path.ends_with("/Lien"));
    let renamed = folder.path().join("PHOTOS");
    fs::rename(folder.path().join("Photos"), &renamed).unwrap();
    assert_eq!(add(&core, &renamed.join("Été")).await.id, first.id, "one that was written before");
}

#[tokio::test]
async fn a_project_follows_its_folder() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let (id, path) = (thread.project_id.unwrap(), folder.path().join("project"));
    let look = json!({ "projectId": id });
    assert!(!core.ask::<projects::Look>(look.clone()).await.repository);
    let switch = |on: bool| json!({ "projectId": id, "enabled": on });
    let problem = core.refused::<projects::SetWorktreeDefault>(switch(true)).await;
    assert_eq!(problem.message, "projects.setWorktreeDefault.projectId must name a Git repository");

    git(&path, &["init", "-q"]);
    assert!(listed(&core, id).await.repository, "the first list after it says so");
    heard(&mut core);
    for on in [true, true, false, false] {
        assert_eq!(core.ask::<projects::SetWorktreeDefault>(switch(on)).await.worktree_default, on.then_some(true));
    }
    assert_eq!(heard(&mut core).len(), 2);

    let away = folder.path().join("away");
    fs::rename(&path, &away).unwrap();
    let gone = listed(&core, id).await;
    assert_eq!((gone.missing, gone.repository), (Some(true), false));
    let prompt = json!({ "threadId": thread.id, "prompt": "hello" });
    let problem = core.refused::<api::turns::Start>(prompt).await;
    let is_gone = format!("the folder {} this thread works in does not exist any more", path.display());
    assert!(problem.message.starts_with(&is_gone), "{problem}");
    assert_eq!(problem.data.unwrap()["reason"], "cwd-gone");
    let problem = converse(&core, &gone, json!({})).await.unwrap_err();
    let is_gone = format!("the folder {} does not exist any more: it was deleted, moved or renamed", path.display());
    assert_eq!(problem.message, is_gone);
    let data = problem.data.unwrap();
    assert_eq!((&data["field"], &data["expected"]), (&json!("projectId"), &json!("an existing folder")));
    fs::rename(&away, &path).unwrap();
    let back = listed(&core, id).await;
    assert_eq!((back.missing, back.repository), (None, true));
    core.turn(thread.id, "hello").await;

    // However a folder is written, it is one project.
    let again = add(&core, &path.join("../project/")).await;
    assert_eq!((again.id, core.call::<projects::List>(Empty {}).await.len()), (id, 1));
    core.stop().await;
}

#[tokio::test]
async fn categories_are_named_ordered_and_kept() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let project = core.thread(&folder).await.project_id.unwrap();
    let make = async |core: &Core, name: &str| core.ask::<projects::AddCategory>(json!({ "name": name })).await;
    let (games, tools) = (make(&core, "Games").await, make(&core, "Tools").await);
    assert_eq!(make(&core, " gAMES ").await, games, "the same name is the same category");
    let told = core.hear::<CategoriesChanged>(|told| told.categories.len() == 2).await;
    assert_eq!(told.categories, [games.clone(), tools.clone()]);

    let order = |ids: &[&str]| json!({ "categoryIds": ids });
    let ordered = core.ask::<projects::OrderCategories>(order(&[&tools.id, &games.id])).await;
    assert_eq!(ordered, [tools.clone(), games.clone()]);
    for ids in [&[&*tools.id][..], &[&*tools.id, &*tools.id]] {
        assert_eq!(why(&core.refused::<projects::OrderCategories>(order(ids)).await).0, "categoryIds");
    }
    let rename = |name: &str| json!({ "categoryId": tools.id, "name": name });
    let taken = core.refused::<projects::RenameCategory>(rename("GAMES")).await;
    assert_eq!(taken.message, "projects.renameCategory.name is already the category \"Games\"");
    assert_eq!(core.ask::<projects::RenameCategory>(rename("Hammers")).await.name, "Hammers");
    let place = |id: &str| json!({ "projectId": project, "categoryId": id });
    assert_eq!(why(&core.refused::<projects::SetCategory>(place("cat_none")).await).0, "categoryId");
    core.ask::<projects::SetCategory>(place(&games.id)).await;
    core.stop().await;

    let mut core = Core::start(&folder).await;
    let names = core.call::<projects::Categories>(Empty {}).await.into_iter().map(|category| category.name);
    assert_eq!(names.collect::<Vec<_>>(), ["Hammers", "Games"]);
    assert_eq!(listed(&core, project).await.category, Some(games.id.clone()));
    core.ask::<projects::RemoveCategory>(json!({ "categoryId": games.id })).await;
    core.hear::<Updated>(|told| told.0.id == project && told.0.category.is_none()).await;
    core.stop().await;
}
