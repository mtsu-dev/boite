//! A folder of another machine that an agent makes a project there.

use super::{Far, far};
use crate::{
    core::{Core, Folder, words},
    team::alone,
};
use api::{
    agent::AddProject,
    projects::{self, Project},
    settings,
    talk::Configure,
};
use serde_json::{Value, json};
use std::fs;

async fn live(it: Far, there: &Folder) {
    let site = there.path().canonicalize().unwrap().join("site");
    fs::create_dir(&site).unwrap();
    let asked = |path: Value| json!({ "threadId": it.parent, "path": path, "name": "Website", "machine": it.machine });
    let why = it.near.refused::<AddProject>(asked(json!(site))).await.message;
    assert!(why.contains("does not let the other machines of its group add projects there"), "{why}");
    assert!(why.contains("boite settings request groupThreads true --machine "), "{why}");
    it.let_in().await;

    let first = it.near.ask::<AddProject>(asked(json!(site))).await;
    let name = first.machine.as_deref().expect("it says where");
    assert!(it.machine.starts_with(name), "two machines of one name go by what they are: {name}");
    assert_eq!((&*first.project.name, first.added, first.project.current), ("Website", true, false));
    let again = it.near.ask::<AddProject>(asked(json!(site))).await;
    assert_eq!((again.project.id, again.added), (first.project.id, false));
    let has_it = async |core: &Core| {
        let all: Vec<Project> = core.ask::<projects::List>(json!({})).await;
        all.iter().any(|project| project.id == first.project.id)
    };
    assert!(has_it(&it.far).await && !has_it(&it.near).await);
    let said: Vec<_> = it.near.first_messages(it.parent).await.iter().map(|message| words(&message.parts)).collect();
    let line = format!("The agent added the project Website ({}) on ", site.display());
    assert_eq!(said.iter().filter(|text| text.starts_with(&line)).count(), 1, "{said:?}");

    // That machine looks at the path, which is one of its own.
    let why = it.near.refused::<AddProject>(asked(json!("site"))).await.message;
    assert!(
        why.contains("project.add.path must be an absolute path to an existing directory on this machine"),
        "{why}"
    );
    it.near.refused::<AddProject>(asked(json!(site.join("nowhere")))).await;
}

#[tokio::test]
async fn a_folder_of_another_machine_becomes_a_project() {
    let folders = [Folder::new(), Folder::new()];
    live(far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await, &folders[1]).await;
}

#[tokio::test]
async fn a_folder_becomes_a_project_of_a_machine_that_did_not_change_yet() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[1]).await else { return };
    live(far(alone(&folders[0]).await, shipped, &folders).await, &folders[1]).await;
}

#[tokio::test]
async fn a_machine_that_did_not_change_yet_makes_a_folder_here_a_project() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[0]).await else { return };
    live(far(shipped, alone(&folders[1]).await, &folders).await, &folders[1]).await;
}

/// The command an agent types, and what its owner lets it reach.
#[tokio::test]
async fn an_agent_adds_a_project_elsewhere_within_what_it_may_reach() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let site = folders[1].path().canonicalize().unwrap();
    let (machine, site) = (it.machine[..8].to_string(), site.to_str().unwrap().to_string());
    let command = format!("/run boite projects add {site} --machine {machine} --name Website");
    let mut ran = async || {
        it.near.turn(it.parent, &command).await;
        let said = it.near.messages(it.parent).await;
        words(&said.last().unwrap().parts)
    };
    let said = ran().await;
    assert!(said.contains(&format!("machine: {machine}\nAdded on {machine}. boite thread new --machine")), "{said}");
    let said = ran().await;
    assert!(said.contains(&format!("Already a project on {machine}; nothing changed.")), "{said}");

    let config = |changes: Value| {
        let mut config = json!({ "mode": "brief", "resources": "", "remote": true, "paused": false });
        config.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        json!({ "threadId": it.parent, "config": config })
    };
    let asked = json!({ "threadId": it.parent, "path": site, "machine": it.machine });
    for (change, expected) in [
        (json!({ "remote": false }), "may only reach its own project"),
        (json!({ "mode": "off" }), "communication is off"),
        (json!({ "paused": true }), "communication is paused"),
    ] {
        it.near.ask::<Configure>(config(change)).await;
        let why = it.near.refused::<AddProject>(asked.clone()).await.message;
        assert!(why.contains(expected), "{why}");
    }
    it.near.ask::<Configure>(config(json!({}))).await;
    it.far.ask::<settings::Set>(json!({ "groupThreads": false })).await;
    let mut nowhere = asked.clone();
    nowhere["machine"] = json!("nowhere");
    let why = it.near.refused::<AddProject>(nowhere).await.message;
    assert!(why.contains("no machine nowhere in this group"), "{why}");
    let why = crate::commands::boite(&folders[0], &["projects", "add", &site, "--machine", &machine]).unwrap_err();
    assert!(why.contains("from a terminal, reach that machine with --core"), "{why}");
}
