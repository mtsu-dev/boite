//! What an agent does to the list of projects, and its owner from a terminal.

mod icons;
mod list;

use crate::{
    commands::boite,
    core::{Core, Folder},
    team::spawn,
};
use api::{
    Empty,
    projects::{self, Added, List},
    talk,
    turns::Finished,
};
use serde_json::json;
use std::fs;

#[tokio::test]
async fn an_agent_adds_a_project_and_groups_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    fs::create_dir_all(folder.path().join("project/lib")).unwrap();
    let lines = [
        "add lib --name Library",
        "category add My games",
        "category add Tools",
        "category set library my GAMES",
        "category order tools",
        "add lib --name Other",
        "category set Library Nowhere",
        "",
    ];
    let turn = core.prompt(thread.id, &lines.map(|line| format!("/run boite projects {line}")).join("\n")).await;
    let project = core.hear::<Added>(|added| added.0.name == "Library").await.0;
    core.finished(turn.id).await;
    let said = core.last_words(thread.id).await;
    let path = folder.path().join("project").join("lib");
    for expected in [
        &format!("project: {}\nname: Library\npath: {}\ngit: no\nAdded. ", project.id, path.display()),
        " \"My games\": \"Library\"\n",
        "Already a project; nothing changed.",
        "no category is named \"Nowhere\"; boite projects categories lists them",
        &format!("{} \"Library\" {} no-git category \"My games\"", project.id, path.display()),
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    let names =
        |told: String| -> Vec<String> { told.lines().map(|line| line[line.find(' ').unwrap()..].into()).collect() };
    let categories = || boite(&folder, &["projects", "categories"]).map(names);
    assert_eq!(categories().unwrap(), [" \"Tools\": no project", " \"My games\": \"Library\""]);
    let shown = json!(core.messages(thread.id).await);
    let told = format!("The agent added the project Library ({}).", path.display());
    assert!(shown.to_string().contains(&json!(told).to_string()), "its user reads it in the conversation: {shown}");

    // The same from a terminal.
    boite(&folder, &["projects", "category", "clear", "Library"]).unwrap();
    boite(&folder, &["projects", "category", "rename", "tools", "Hammers"]).unwrap();
    boite(&folder, &["projects", "category", "remove", "my games"]).unwrap();
    assert_eq!(categories().unwrap(), [" \"Hammers\": no project"]);
    let refusal = boite(&folder, &["projects", "category", "set", "Library", "Nowhere"]).unwrap_err();
    assert!(refusal.contains("no category is named \"Nowhere\""), "{refusal}");

    // One that comes back to the list is the same, under the name it is given.
    boite(&folder, &["projects", "remove", "Library"]).unwrap();
    let said = boite(&folder, &["projects", "add", "project/lib", "--name", "Books"]).unwrap();
    assert!(said.starts_with(&format!("project: {}\nname: Books\n", project.id)), "{said}");
    let known = core.call::<List>(Empty {}).await;
    let library = known.iter().find(|known| known.id == project.id).unwrap();
    assert_eq!((library.name.as_str(), library.auto_remove_worktrees), ("Books", Some(true)));
    core.stop().await;
}

#[tokio::test]
async fn an_agent_adds_no_project_that_its_user_does_not_let_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    fs::create_dir_all(folder.path().join("project/lib")).unwrap();
    let add = "/run boite projects add lib";
    // Where it is, by a path that has a link in it.
    let linked = folder.path().join("linked");
    host::link_folder(&folder.path().join("project"), &linked).unwrap();

    // A subagent, whatever it is allowed.
    let child = spawn(&core, thread.id, &format!("{add}\n/run boite projects category add Mine")).await;
    core.hear::<Finished>(|ended| ended.0.thread_id == child).await;
    let said = core.last_words(child).await;
    assert!(said.contains("cannot add projects; ask its parent"), "{said}");
    assert!(said.contains("cannot change project categories; ask its parent"), "{said}");

    for (config, why) in [
        (json!({ "mode": "off", "resources": "", "remote": true, "paused": false }), "communication is off"),
        (json!({ "mode": "brief", "resources": "", "remote": true, "paused": true }), "communication is paused"),
        (json!({ "mode": "brief", "resources": "", "remote": false, "paused": false }), "only reach its own project"),
    ] {
        core.ask::<talk::Configure>(json!({ "threadId": thread.id, "config": config })).await;
        core.rests(thread.id).await;
        core.turn(thread.id, &format!("{add}\n/run boite projects add {}", linked.display())).await;
        let said = core.last_words(thread.id).await;
        assert!(said.contains(why), "{why}: {said}");
        assert!(said.contains("Already a project"), "one that is there is told all the same: {said}");
    }
    assert_eq!(core.call::<List>(Empty {}).await.len(), 1);
    assert!(core.call::<projects::Categories>(Empty {}).await.is_empty());
    core.stop().await;
}
