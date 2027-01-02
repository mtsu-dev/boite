//! What went wrong in a project: who reports it, who hears of it, and what it takes to close it.

use crate::core::{Core, Folder, record};
use api::{
    incidents::{
        Action, ActorKind, Changed, Counts, Create, CreateParams, Incident, IncidentStatus, List, ListParams, Priority,
        Scope, Update,
    },
    settings,
    threads::Thread,
    turns::Finished,
};
#[cfg(unix)]
use client::Client;
use serde_json::{Value, json};

fn scope(thread: &Thread) -> Scope {
    Scope { thread_id: Some(thread.id), project_id: None }
}

async fn allow(core: &Core) {
    core.call::<settings::Set>(json!({ "incidents": true }).as_object().unwrap().clone()).await;
}

/// What the agent of a conversation reads after a command, and what everybody hears of it.
async fn run(core: &mut Core, thread: &Thread, command: &str) -> (String, Vec<Changed>) {
    let turn = core.prompt(thread.id, &format!("/run boite {command}")).await;
    let mut changes = vec![];
    // The end of the turn comes after all that the command did.
    loop {
        let told = core.events.next().await.expect("the core still runs");
        record("event", &told.name, told.text());
        changes.extend(told.is::<Changed>().then(|| told.read::<Changed>().unwrap()));
        if told.is::<Finished>() && told.read::<Finished>().unwrap().0.id == turn.id {
            return (core.last_words(thread.id).await, changes);
        }
    }
}

#[tokio::test]
async fn an_agent_reports_takes_and_resolves_what_went_wrong() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let (said, changes) = run(&mut core, &thread, "report It broke").await;
    assert!(changes.is_empty());
    assert!(said.contains("incidents are off: the owner turns them on"), "{said}");
    allow(&core).await;
    for command in ["report It broke --project Tides", "incidents list --project Tides"] {
        let (said, _) = run(&mut core, &thread, command).await;
        assert!(said.contains("no project Tides; boite projects lists them"), "{command}: {said}");
    }

    let secret = "token=hunter2hunter2";
    let (said, changes) =
        run(&mut core, &thread, &format!("report The build broke --priority p1 --tag Build,ci --body {secret}")).await;
    assert!(said.contains("reported: !1 P1 open The build broke [build, ci]"), "{said}");
    let [told] = &changes[..] else { panic!("one change: {changes:?}") };
    let Incident { id, reporter, body, thread_id, .. } = &told.incident;
    assert_eq!((told.change, told.critical, *id, *thread_id), (Action::Created, true, 1, Some(thread.id)));
    assert_eq!((reporter.kind, reporter.thread_id), (ActorKind::Agent, Some(thread.id)));
    assert!(
        reporter.model.as_ref().is_some_and(|model| model.starts_with("echo")) && !body.contains("hunter2"),
        "{told:?}"
    );

    let again = CreateParams {
        scope: scope(&thread),
        title: "the  BUILD broke".into(),
        priority: Some(Priority::P0),
        ..CreateParams::default()
    };
    let again = core.call::<Create>(again).await;
    assert_eq!((again.duplicate, again.incident.reports, again.incident.priority), (true, 2, Priority::P0));
    let (said, _) = run(&mut core, &thread, "incidents take 1").await;
    assert!(said.contains(&format!("!1 P0 in_progress @{}", again.incident.reporter.label)), "{said}");

    let on = |change: Value| {
        let mut asked = json!({ "threadId": thread.id, "incidentId": 1 });
        asked.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        asked
    };
    assert!(core.refused::<Update>(on(json!({ "status": "resolved" }))).await.message.contains("needs resolution"));
    assert!(
        core.refused::<Update>(on(json!({ "status": "resolved", "resolution": "done" })))
            .await
            .message
            .contains("this one is 4")
    );
    let (said, changes) = run(&mut core, &thread, "incidents resolve 1 --why=The_cache_was_stale").await;
    assert!(said.contains("!1 P0 resolved"), "{said}");
    let [told] = &changes[..] else { panic!("one change: {changes:?}") };
    assert_eq!((told.change, told.critical), (Action::Resolved, false));
    assert_eq!(told.incident.resolver_thread_ids, [thread.id]);
    assert!(core.refused::<Update>(on(json!({ "status": "open" }))).await.message.contains("needs note"));
    let open = serde_json::from_value(on(json!({ "status": "open", "note": "It broke again", "assign": null })));
    let open = core.call::<Update>(open.unwrap()).await;
    assert!(open.assignee.is_none() && open.resolution.is_none() && open.status == IncidentStatus::Open, "{open:?}");
    assert!(core.hear::<Changed>(|told| told.change == Action::Reopened).await.critical);
    let (said, _) = run(&mut core, &thread, "incidents show 1").await;
    assert!(said.contains("Owner reopened open: It broke again"), "{said}");
    core.stop().await;
}

/// The agent of another project hears nothing of it, and what comes after shows that it would have.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_hears_of_its_own_project_only() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (thread, other) = (core.thread(&folder).await, Folder::new());
    let elsewhere = core.thread(&other).await;
    allow(&core).await;
    core.prompt(elsewhere.id, "/run printenv BOITE_AGENT_TOKEN\n/ask ready?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    let token = core.last_words(elsewhere.id).await.trim().to_string();
    let (_agent, _, mut events) = Client::connect(&core.url, &token, "test").await.unwrap();
    for (of, title) in [(&thread, "Not for you"), (&elsewhere, "Yours")] {
        core.call::<Create>(CreateParams { scope: scope(of), title: title.into(), ..CreateParams::default() }).await;
    }
    let told = loop {
        let told = events.next().await.expect("the core still runs");
        if told.is::<Changed>() {
            break told.read::<Changed>().unwrap();
        }
    };
    assert_eq!((&*told.incident.title, told.project_id), ("Yours", elsewhere.project_id.unwrap()));
    core.stop().await;
}

#[tokio::test]
async fn a_project_numbers_its_own_incidents_and_finds_them_again() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (thread, other) = (core.thread(&folder).await, Folder::new());
    let elsewhere = core.thread(&other).await;
    allow(&core).await;
    for (title, priority, tag) in
        [("One", Priority::P3, "ui"), ("Two", Priority::P0, "ui"), ("Three", Priority::P2, "db")]
    {
        let (title, priority, tags) = (title.into(), Some(priority), Some(vec![tag.into()]));
        core.call::<Create>(CreateParams { scope: scope(&thread), title, priority, tags, ..CreateParams::default() })
            .await;
    }
    let project = Scope { project_id: elsewhere.project_id, thread_id: None };
    let first =
        core.call::<Create>(CreateParams { scope: project, title: "One".into(), ..CreateParams::default() }).await;
    assert_eq!((first.incident.id, first.incident.thread_id, first.duplicate), (1, None, false));
    let done = json!({ "threadId": thread.id, "incidentId": 2, "status": "resolved", "resolution": "Nothing to do" });
    core.ask::<Update>(done).await;

    let found = async |asked: ListParams| {
        let listed = core.call::<List>(ListParams { scope: scope(&thread), ..asked }).await;
        assert_eq!(listed.counts, Counts { open: 2, in_progress: 0, resolved: 1 });
        (listed.incidents.iter().map(|it| it.id).collect::<Vec<_>>(), listed.next_before_id)
    };
    assert_eq!(found(ListParams::default()).await, (vec![3, 1, 2], None), "what is open first, by its urgency");
    let ui = ListParams { tags: Some(vec!["UI".into()]), before_id: Some(2), ..ListParams::default() };
    assert_eq!(found(ui).await.0, [1]);
    let open =
        ListParams { status: Some(vec![IncidentStatus::Open]), query: Some("t !3".into()), ..ListParams::default() };
    assert_eq!(found(open).await.0, [3]);
    assert!(found(ListParams { participated: Some(true), ..ListParams::default() }).await.0.is_empty());
    let both = Scope { thread_id: Some(thread.id), project_id: elsewhere.project_id };
    let error = core.client.call::<List>(&ListParams { scope: both, ..ListParams::default() }).await.unwrap_err();
    assert!(error.message.contains("reaches only its own project"), "{}", error.message);
    core.stop().await;
}

/// Every phone reads what was reported, and none knows of an incognito conversation.
#[tokio::test]
async fn what_an_incognito_conversation_reports_does_not_say_whose_it_is() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    allow(&core).await;
    let thread = core.incognito("echo").await;
    core.change(thread.id, json!({ "title": "A surprise" })).await;
    let (said, changes) = run(&mut core, &thread, "report It broke").await;
    let [told] = &changes[..] else { panic!("one change: {changes:?}, {said}") };
    let told = json!(told.incident).to_string();
    assert!(!told.contains(&thread.id.to_string()) && !told.contains("A surprise"), "{told}");
    core.stop().await;
}
