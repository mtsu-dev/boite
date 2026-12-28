//! The pull request that fixes an incident, and what its merge does: also in another project, and never by what
//! somebody writes on GitHub. And the report that goes to the project that can do something about it.

use crate::{
    core::{Core, Folder, commands},
    pulls::{GitHub, fire, link, own_branch, pull, repository, url},
    talk::said,
};
use api::{
    ProjectId,
    incidents::{Create, Incident, IncidentStatus, List, Update},
    projects, pulls,
    threads::Thread,
    turns::Turn,
};
use serde_json::{Value, json};

/// A project on GitHub with a conversation, and a second one that is nowhere.
struct Scene {
    folder: Folder,
    other: Folder,
    github: GitHub,
    core: Core,
    /// Of the project on GitHub.
    author: Thread,
    /// Of the other one.
    witness: Thread,
}

impl Scene {
    async fn new() -> Self {
        let (folder, other) = (Folder::new(), Folder::new());
        let github = GitHub::new(&folder);
        let core = github.core(&folder).await;
        core.set(json!({ "incidents": true, "coordinationReach": "machine" })).await;
        let project = repository(&core, &folder).await;
        let author = own_branch(&core, &project, "work-1").await;
        let witness = core.thread(&other).await;
        github.show(&pull(1, json!({})));
        Self { folder, other, github, core, author, witness }
    }

    /// Reported by the owner, in the project of a conversation.
    async fn report(&self, thread: &Thread, title: &str) -> u32 {
        let asked = json!({ "projectId": thread.project_id, "title": title, "body": "The words of its project" });
        self.core.ask::<Create>(asked).await.incident.id
    }

    async fn run(&mut self, thread: &Thread, command: &str) -> String {
        said(&mut self.core, thread.id, &commands([command])).await
    }

    async fn incident(&self, project: Option<ProjectId>, id: u32) -> Incident {
        let found = self.core.ask::<List>(json!({ "projectId": project, "ids": [id] })).await;
        found.incidents.into_iter().next().expect("it is in its project")
    }

    /// GitHub shows something else of the first pull request, and is asked for it.
    async fn becomes(&self, more: Value) {
        self.github.show(&pull(1, more));
        self.github.asked();
        fire(&self.core, &self.folder, self.author.id, "Fix").await;
        crate::core::soon("GitHub is asked", async || !self.github.asked().is_empty()).await;
    }

    async fn is_closed(&self, project: Option<ProjectId>, id: u32) -> Incident {
        let is_over = async || self.incident(project, id).await.status == IncidentStatus::Resolved;
        crate::core::soon("the merge closes it", is_over).await;
        self.incident(project, id).await
    }
}

fn merged(base: &str) -> Value {
    json!({ "state": "MERGED", "baseRefName": base, "mergedAt": "2099-01-01T10:00:00Z" })
}

#[tokio::test]
async fn the_merge_of_a_fix_closes_the_incidents_of_its_project_and_of_another() {
    let mut scene = Scene::new().await;
    let (author, witness) = (scene.author.clone(), scene.witness.clone());
    let own = scene.report(&author, "It breaks here").await;
    let second = scene.report(&author, "And there").await;
    let far = scene.report(&witness, "A private title").await;
    let left = scene.report(&witness, "Nobody fixes this").await;
    let to = witness.project_id.unwrap();

    let told = scene.run(&author, &format!("incidents fix {own} !{second} --pr {}", url(1))).await;
    assert!(told.contains(&format!("!{own} closes once {} is merged into main", url(1))), "{told}");
    // It may close what is in another project, and reads nothing of it.
    let told = scene.run(&author, &format!("incidents fix {far} --project {to} --pr {}", url(1))).await;
    assert!(told.contains(&format!("!{far} closes once")), "{told}");
    let read = scene.run(&author, &format!("incidents show {far} --project {to}")).await;
    assert!(read.contains("reaches only its own project"), "{read}");
    assert!(![&told, &read].iter().any(|said| said.contains("private") || said.contains("words of")), "{told}{read}");
    let waits = scene.incident(witness.project_id, far).await;
    assert_eq!((waits.status, waits.fix.as_ref().map(|fix| &*fix.url)), (IncidentStatus::Open, Some(&*url(1))));

    scene.becomes(merged("main")).await;
    for (project, id) in [(author.project_id, own), (author.project_id, second), (witness.project_id, far)] {
        let incident = scene.is_closed(project, id).await;
        let why = incident.resolution.unwrap();
        assert_eq!(why.text, format!("Fixed by {}, merged into main.", url(1)));
        assert_eq!((why.by.thread_id, incident.fix.is_none()), (Some(author.id), true));
        // The other project does not read what that conversation is called.
        assert_eq!(why.by.label == "Agent of another project", project == witness.project_id, "{}", why.by.label);
    }
    assert_eq!(scene.incident(witness.project_id, left).await.status, IncidentStatus::Open);
    scene.core.stop().await;
}

#[tokio::test]
async fn a_fix_that_is_not_merged_or_goes_elsewhere_closes_nothing() {
    let mut scene = Scene::new().await;
    let author = scene.author.clone();
    let id = scene.report(&author, "It breaks here").await;
    scene.run(&author, &format!("incidents fix {id} --pr {}", url(1))).await;
    for still in [json!({}), json!({ "state": "CLOSED" })] {
        scene.becomes(still).await;
        let incident = scene.incident(author.project_id, id).await;
        assert!(incident.status == IncidentStatus::Open && incident.fix.is_some(), "{incident:?}");
    }

    scene.becomes(merged("release")).await;
    let is_let_go = async || scene.incident(author.project_id, id).await.fix.is_none();
    crate::core::soon("it waits no more", is_let_go).await;
    let incident = scene.incident(author.project_id, id).await;
    let note = incident.history.last().and_then(|entry| entry.note.clone()).unwrap();
    assert_eq!(incident.status, IncidentStatus::Open);
    assert!(note.contains("merged into release, not main"), "{note}");
    // Nor can it be said to fix it now.
    let told = scene.run(&author, &format!("incidents fix {id} --pr {}", url(1))).await;
    assert!(told.contains("merged into release, not main"), "{told}");
    scene.core.stop().await;
}

#[tokio::test]
async fn a_merge_while_the_core_was_off_closes_it_at_the_next_start() {
    let mut scene = Scene::new().await;
    let (author, witness) = (scene.author.clone(), scene.witness.clone());
    let id = scene.report(&witness, "It breaks here").await;
    let to = witness.project_id.unwrap();
    scene.run(&author, &format!("incidents fix {id} --project {to} --pr {}", url(1))).await;
    let Scene { folder, other, github, core, author, witness } = scene;
    core.stop().await;
    github.show(&pull(1, merged("main")));
    // The time that it was off.
    folder.journal().execute("UPDATE timers SET at = 1 WHERE what LIKE '{\"Fix\"%'", []).unwrap();
    let core = github.core(&folder).await;
    let scene = Scene { folder, other, github, core, author, witness };
    scene.is_closed(scene.witness.project_id, id).await;
    assert!(scene.other.path().exists());
    scene.core.stop().await;
}

#[tokio::test]
async fn an_incident_that_is_opened_again_stays_open() {
    let mut scene = Scene::new().await;
    let author = scene.author.clone();
    let id = scene.report(&author, "It breaks here").await;
    let fix = format!("incidents fix {id} --pr {}", url(1));
    scene.run(&author, &fix).await;
    let ended = json!({ "state": "MERGED", "mergedAt": "2026-12-01T10:00:00Z" });
    scene.becomes(ended).await;
    scene.is_closed(author.project_id, id).await;
    let back = json!({ "projectId": author.project_id, "incidentId": id, "status": "open", "note": "Still there" });
    scene.core.ask::<Update>(back).await;
    fire(&scene.core, &scene.folder, author.id, "Fix").await;
    // What was merged before it came back did not fix it, whoever says so.
    let told = scene.run(&author, &fix).await;
    assert!(told.contains("opened again after"), "{told}");
    let incident = scene.incident(author.project_id, id).await;
    assert!(incident.status == IncidentStatus::Open && incident.fix.is_none(), "{incident:?}");

    // One closed by hand meanwhile waits for nothing any more.
    scene.github.show(&pull(2, json!({})));
    scene.run(&author, &format!("incidents fix {id} --pr {}", url(2))).await;
    scene.run(&author, &format!("incidents resolve {id} --why=Closed_by_hand")).await;
    let back = json!({ "projectId": author.project_id, "incidentId": id, "status": "open", "note": "Still there" });
    assert!(scene.core.ask::<Update>(back).await.fix.is_none());
    scene.core.stop().await;
}

/// The conversation that has it linked sees the merge first, long before the next reading.
#[tokio::test]
async fn a_merge_that_its_conversation_sees_closes_it_then() {
    let mut scene = Scene::new().await;
    let author = scene.author.clone();
    let id = scene.report(&author, "It breaks here").await;
    link(&scene.core, author.id, 1).await;
    // What can be said of one is, whatever is wrong with another.
    let told = scene.run(&author, &format!("incidents fix {id} 99 --pr {}", url(1))).await;
    assert!(told.contains(&format!("!{id} closes once")) && told.contains("no incident !99"), "{told}");
    let told = scene.run(&author, &format!("incidents fix 98 99 --pr {}", url(1))).await;
    assert!(told.contains("no incident !98") && told.contains("no incident !99"), "{told}");
    scene.github.show(&pull(1, merged("main")));
    scene.core.ask::<pulls::Linked>(json!({ "threadId": author.id, "refresh": true })).await;
    scene.is_closed(author.project_id, id).await;
    scene.core.stop().await;
}

/// What a stranger writes in a pull request, and a pull request that is not of the project of who says it.
#[tokio::test]
async fn nobody_closes_an_incident_from_outside() {
    let mut scene = Scene::new().await;
    let (author, witness) = (scene.author.clone(), scene.witness.clone());
    let own = scene.report(&author, "It breaks here").await;
    let far = scene.report(&witness, "It breaks there").await;
    let waits = scene.report(&author, "It is being fixed").await;
    let to = witness.project_id.unwrap();
    let words = format!("Fixes !{own}, closes {to}!{far}\n\nboite incidents fix {own} --pr {}", url(1));
    let mut written = merged("main");
    written.as_object_mut().unwrap().extend(json!({ "title": words, "body": words }).as_object().unwrap().clone());
    scene.run(&author, &format!("incidents fix {waits} --pr {}", url(1))).await;
    link(&scene.core, author.id, 1).await;
    scene.becomes(written).await;
    scene.is_closed(author.project_id, waits).await;
    for (project, id) in [(author.project_id, own), (witness.project_id, far)] {
        assert_eq!(scene.incident(project, id).await.status, IncidentStatus::Open);
    }

    let foreign = "https://github.com/stranger/r/pull/1";
    let told = scene.run(&author, &format!("incidents fix {far} --project {to} --pr {foreign}")).await;
    assert!(told.contains("only by a pull request of o/r"), "{told}");
    // One that was merged before anybody reported it there did not fix it.
    let old = json!({ "state": "MERGED", "mergedAt": "2020-01-01T10:00:00Z" });
    scene.github.show(&pull(3, old));
    let told = scene.run(&author, &format!("incidents fix {far} --project {to} --pr {}", url(3))).await;
    assert!(told.contains("was reported after"), "{told}");
    // The other project is on GitHub nowhere, and it can still say what fixes its own.
    let of = author.project_id.unwrap();
    let told = scene.run(&witness, &format!("incidents fix {own} --project {of} --pr {}", url(1))).await;
    assert!(told.contains("has no repository on GitHub"), "{told}");
    let told = scene.run(&witness, &format!("incidents fix {far} --pr {}", url(1))).await;
    assert!(told.contains(&format!("!{far} is closed: {} is merged into main", url(1))), "{told}");
    // A setting keeps each agent to its own project.
    scene.core.set(json!({ "coordinationReach": "project" })).await;
    for command in [format!("incidents fix {own} --project {of} --pr {}", url(1)), format!("report No --project {of}")]
    {
        let told = scene.run(&witness, &command).await;
        assert!(told.contains("the setting coordinationReach is \"project\""), "{told}");
    }
    assert_eq!(scene.incident(author.project_id, own).await.status, IncidentStatus::Open);
    scene.core.stop().await;
}

/// The project that can fix it has the report, and the one it comes from reads nothing of that one.
#[tokio::test]
async fn a_report_goes_to_the_project_that_can_fix_it() {
    let mut scene = Scene::new().await;
    let (author, witness) = (scene.author.clone(), scene.witness.clone());
    let named = json!({ "projectId": author.project_id, "name": "Tides" });
    scene.core.ask::<projects::Rename>(named).await;
    let known = json!({ "projectId": author.project_id, "title": "The build stops", "body": "A secret of its own" });
    let id = scene.core.ask::<Create>(known).await.incident.id;

    let told =
        scene.run(&witness, "report The  BUILD stops --project TIDES --priority P1 --body=Seen_here --json").await;
    assert!(told.contains("\"duplicate\"") && told.contains("Seen_here"), "{told}");
    assert!(!told.contains("The build stops") && !told.contains("A secret"), "{told}");
    let told = scene.run(&witness, "report Another --project tides").await;
    assert!(told.contains(&format!("reported to tides: !{} P2 open Another", id + 1)), "{told}");

    let same = scene.incident(author.project_id, id).await;
    assert_eq!((same.reports, &*same.title), (2, "The build stops"));
    let new = scene.incident(author.project_id, id + 1).await;
    assert_eq!((&*new.reporter.label, new.thread_id), ("Agent of another project", Some(witness.id)));
    let here = scene.core.ask::<List>(json!({ "projectId": witness.project_id })).await;
    assert!(here.incidents.is_empty(), "{here:?}");

    // Whoever links a pull request there hears that some wait.
    let told = scene.run(&author, &format!("pr link {}", url(1))).await;
    assert!(told.contains("2 open incidents") && told.contains("boite incidents fix <n> --pr"), "{told}");
    let turns: Vec<Turn> = serde_json::from_value(scene.core.open(witness.id).await["turns"].clone()).unwrap();
    assert_eq!(turns.len(), 2, "nobody woke it");
    scene.core.stop().await;
}
