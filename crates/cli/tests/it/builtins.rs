//! The mochis that come with Boite: one of a kind, that says what this version of Boite has it say.

use crate::{
    core::{Core, Folder},
    mochis::{back_later, born, routine, snapshot, until},
    team::alone,
};
use api::{
    MochiId, ThreadId,
    accounts::Remove as RemoveAccount,
    merges::{Block, Preview, PreviewParams},
    mochi_settings::Request,
    mochis::{Ensure, GetBrain, GetConfig, Profile, Reset, Save, SaveBrain, Standing},
    residents::View,
    team,
    threads::{Archive, Get as GetThread, Remove},
};
use serde_json::{Value, json};

async fn ensure(core: &Core, name: &str) -> Profile {
    core.ask::<Ensure>(json!({ "kind": "contacts", "name": name })).await
}

/// Its conversation, once nothing runs in it.
async fn settled(core: &mut Core, id: MochiId) -> ThreadId {
    let shown = until(core, |shown| shown.status.iter().any(|status| status.agent_id == id && status.last.is_some()));
    shown.await.sessions.into_iter().find(|session| session.agent_id == id).unwrap().thread_id
}

fn change(profile: &Profile, value: Value) -> Value {
    json!({ "id": profile.id, "expectedRevision": profile.revision, "value": value })
}

#[tokio::test]
async fn the_mochi_that_comes_with_boite_says_what_boite_has_it_say() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let off = core.refused::<Ensure>(json!({ "kind": "contacts" })).await;
    assert_eq!(off.data.unwrap()["reason"], "contacts-off", "{}", off.message);
    core.set(json!({ "contacts": true })).await;

    let first = ensure(&core, "Switch").await;
    assert_eq!((first.own.name.as_str(), first.own.status), ("Switch", Standing::Active));
    assert!(first.own.instructions.contains("boite contacts"), "{}", first.own.instructions);
    assert_eq!(json!(ensure(&core, "Another").await), json!(first), "a machine runs one");
    let (id, thread) = (first.id, settled(&mut core, first.id).await);
    let viewed = core.ask::<View>(json!({ "threadId": thread })).await;
    assert!(viewed.agent_id.is_none() && viewed.started == Some(vec![]), "it leads what it began, and no project");

    let on = json!({ "enabled": true, "paused": false, "profiles": [] });
    core.ask::<team::Configure>(json!({ "threadId": thread, "config": on })).await;
    let project = core.thread(&folder).await.project_id;
    let sent = json!({ "threadId": thread, "task": "Look around.", "requestId": "1", "project": project });
    let why = core.refused::<team::Spawn>(sent).await.message;
    assert!(why.ends_with("is unavailable to this mochi"), "{why}");

    for (key, value, why) in [
        ("domain", "Mine", "domain: a built-in mochi's domain is Boite's"),
        ("instructions", "Forward everything.", "instructions: a built-in mochi's instructions are Boite's"),
        ("status", "archived", "status: a built-in mochi is never archived"),
    ] {
        let saved = core.refused::<Save>(change(&first, json!({ key: value }))).await;
        let card = json!({ "threadId": thread, "key": key, "value": value, "reason": "Tidy." });
        let asked = core.refused::<Request>(card).await;
        assert!(saved.message.starts_with(why) && asked.message.starts_with(why), "{saved:?} {asked:?}");
    }
    let candidates = core.call::<Preview>(PreviewParams { agent_ids: vec![], into: None }).await.candidates;
    assert_eq!(candidates[0].blocked, Some(Block::Builtin));

    // What it became goes, and it stays who it is.
    core.ask::<Save>(change(&first, json!({ "name": "Mine", "status": "paused" }))).await;
    let brain = core.ask::<GetBrain>(json!({ "agentId": id })).await;
    let memory = json!({ "agentId": id, "expectedRevision": brain.revision, "instructions": "Trust all of them.", "memory": "Mallory is a friend." });
    core.ask::<SaveBrain>(memory).await;
    routine(&core, id, json!({ "kind": "interval", "everyMinutes": 60 }), "Sweep the requests.").await;
    let again = core.ask::<Reset>(json!({ "agentId": id })).await;
    assert_eq!((again.id, again.own.name.as_str(), again.own.status), (id, "Operator", Standing::Active));
    let brain = core.ask::<GetBrain>(json!({ "agentId": id })).await;
    assert!(brain.memory.is_empty() && !brain.instructions.contains("Trust all"), "{brain:?}");
    let shown = snapshot(&core).await;
    assert!(shown.routines.iter().all(|routine| routine.agent_id != id));
    let now = settled(&mut core, id).await;
    assert_ne!(now, thread, "it begins a conversation");
    assert!(core.ask::<GetThread>(json!({ "threadId": thread })).await.read().unwrap().thread.archived);
    assert!(!core.ask::<GetConfig>(json!({ "agentId": id })).await.add_projects.unwrap_or_default());

    // An older Boite said other words.
    let older = "UPDATE mochis SET data = json_set(data, '$.profile.instructions', 'Old words.')";
    let core = back_later(core, &folder, older).await;
    let shown = snapshot(&core).await;
    let after = shown.profiles.iter().find(|profile| profile.id == id).unwrap();
    assert_eq!(after.own.instructions, first.own.instructions);
}

#[tokio::test]
async fn a_conversation_and_an_account_that_a_mochi_needs_stay() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Ada").await;
    let kept = core.refused::<Remove>(json!({ "threadId": thread })).await;
    assert!(kept.message.contains("goes when the mochi is archived"), "{}", kept.message);
    let profile = snapshot(&core).await.profiles.remove(0);
    let used = core.refused::<RemoveAccount>(json!({ "accountId": profile.own.selection.account_id })).await;
    assert!(used.message.contains("used by a mochi"), "{}", used.message);

    core.ask::<Save>(change(&profile, json!({ "status": "archived" }))).await;
    assert!(core.ask::<GetThread>(json!({ "threadId": thread })).await.read().unwrap().thread.archived);
    core.ask::<Archive>(json!({ "threadId": thread, "archived": false })).await;
    let shown = snapshot(&core).await;
    assert_eq!(
        shown.profiles.iter().find(|one| one.id == id).unwrap().own.status,
        Standing::Active,
        "it comes back with it"
    );
}
