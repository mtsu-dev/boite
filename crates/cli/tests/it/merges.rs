//! Several mochis that become one, what that one keeps of each, and how they come back.

use crate::{
    core::{Core, Folder, soon, write},
    mochis::{born, count, routine, snapshot, until},
    mochis_triggers::{made, send},
    team::alone,
};
use api::{
    MochiId, ThreadId, code,
    domains::{self, Domain, Problem},
    merges::{Block, Merge, MergeParams, Merged, Plan, Preview, PreviewParams, Previewed, Undo, UndoBlock},
    mochis::{Changed, Configure, Entrust, GetBrain, GetConfig, Profile, PutOnDesk, Save, Snapshot, Standing},
    moves,
    notebooks::{ListItems, Recall, Write},
    panel_apps::Create,
    questions::Ask,
    settings::Set,
    triggers::Outcome,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

async fn brain(core: &Core, id: MochiId) -> PathBuf {
    core.ask::<GetBrain>(json!({ "agentId": id })).await.path.into()
}

async fn preview(core: &Core, ids: &[MochiId]) -> Previewed {
    core.call::<Preview>(PreviewParams { agent_ids: ids.into(), into: None }).await
}

async fn planned(core: &Core, ids: &[MochiId]) -> Plan {
    preview(core, ids).await.plan.expect("they can be merged")
}

pub async fn merge(core: &Core, ids: &[MochiId], name: &str) -> Merged {
    let request_id = Some(format!("merge-{name}"));
    core.call::<Merge>(MergeParams { agent_ids: ids.into(), into: ids[0], name: name.into(), request_id }).await
}

/// What its person changes of who it is, and of what it may spend.
async fn change(core: &Core, id: MochiId, value: Value) {
    let revision = own(&snapshot(core).await, id).revision;
    core.ask::<Save>(json!({ "id": id, "expectedRevision": revision, "value": value })).await;
}

async fn allow(core: &Core, id: MochiId, budget: u32) {
    let mut config = json!(core.ask::<GetConfig>(json!({ "agentId": id })).await);
    config["dailyBudgetUsd"] = json!(budget);
    let revision = own(&snapshot(core).await, id).revision;
    core.ask::<Configure>(json!({ "agentId": id, "expectedRevision": revision, "config": config })).await;
}

/// One that has introduced itself, and nothing of it runs any more.
pub async fn at_rest(core: &mut Core, folder: &Folder, name: &str) -> (MochiId, ThreadId) {
    let (id, thread) = born(core, folder, name).await;
    rested(core, id).await;
    (id, thread)
}

/// One that nothing keeps from being merged any more.
pub async fn rested(core: &mut Core, id: MochiId) {
    while preview(core, &[]).await.candidates.iter().any(|one| one.agent_id == id && one.blocked.is_some()) {
        core.hear::<Changed>(|_| true).await;
    }
}

fn own(shown: &Snapshot, id: MochiId) -> Profile {
    shown.profiles.iter().find(|profile| profile.id == id).unwrap().clone()
}

/// What one is and does, without what each write counts up.
fn life(shown: &Snapshot, id: MochiId) -> Value {
    let theirs = |list: Value| -> Vec<Value> {
        list.as_array().unwrap().iter().filter(|one| one["agentId"] == json!(id)).cloned().collect()
    };
    json!([
        own(shown, id).own,
        theirs(json!(shown.routines)),
        theirs(json!(shown.entrusted)),
        shown
            .triggers
            .iter()
            .filter(|one| one.own.agent_id == id)
            .map(|one| json!([one.id, one.own]))
            .collect::<Vec<_>>(),
        theirs(json!(shown.watches)).iter().map(|watch| watch["threadId"].clone()).collect::<Vec<_>>(),
        shown
            .account_grants
            .iter()
            .map(|grant| grant.agent_ids.as_ref().is_some_and(|ids| ids.contains(&id)))
            .collect::<Vec<_>>(),
    ])
}

#[tokio::test]
async fn mochis_become_one_that_does_what_they_did_and_come_back_as_they_were() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (ops, was) = at_rest(&mut core, &folder, "Ops").await;
    let (docs, _) = at_rest(&mut core, &folder, "Docs").await;
    let rights = |alone: &[&str], ask: &[&str]| json!({ "alone": alone, "ask": ask, "never": [] });
    change(&core, ops, json!({ "rights": rights(&["read", "commit"], &["push"]) })).await;
    change(&core, docs, json!({ "rights": rights(&["read", "push"], &["merge"]) })).await;
    allow(&core, ops, 2).await;
    allow(&core, docs, 3).await;
    let (ops_brain, docs_brain) = (brain(&core, ops).await, brain(&core, docs).await);
    write(&ops_brain, "MEMORY.md", "The deploy runs on Fridays.\n");
    write(&ops_brain, "OPEN.md", "- [ship] doing: Ship it\n- [same] waits user: Approve it\n");
    fs::create_dir_all(ops_brain.join("notebooks")).unwrap();
    fs::create_dir_all(docs_brain.join("notebooks")).unwrap();
    fs::create_dir_all(docs_brain.join("drafts")).unwrap();
    write(&ops_brain, "notebooks/deploy.md", "# deploy\n\nThe blue button.\n");
    write(&docs_brain, "notebooks/deploy.md", "# deploy\n\nOn merge.\n");
    write(&docs_brain, "OPEN.md", "- [same] waits user: Name the page\n");
    write(&docs_brain, "drafts/plan.txt", "A plan\n");
    let look = routine(&core, docs, json!({ "kind": "interval", "everyMinutes": 60 }), "Look at the pages.").await;
    let (seen, given) = (core.thread(&folder).await, core.thread(&folder).await);
    core.ask::<PutOnDesk>(json!({ "agentId": ops, "watchThreadId": seen.id, "watched": true })).await;
    core.ask::<Entrust>(json!({ "agentId": docs, "threadId": given.id, "objective": "Keep it tidy" })).await;
    let hook = made(&core, docs, json!({ "kind": "webhook" }), json!({})).await;
    let secret = format!("X-Boite-Secret: {}", hook.secret.unwrap());
    core.ask::<Set>(json!({ "panelApps": true })).await;
    core.ask::<Create>(json!({ "threadId": was, "name": "Ink", "mission": "Count it", "html": "3" })).await;
    let before = snapshot(&core).await;

    let plan = planned(&core, &[ops, docs]).await;
    let names: Vec<_> = plan.notebooks.iter().map(|notebook| notebook.name.as_str()).collect();
    assert_eq!(names, ["ops", "docs", "ops-deploy", "docs-deploy"]);
    assert_eq!((plan.routines, plan.triggers, plan.threads), (3, 1, 2), "{plan:?}");
    assert_eq!((plan.budget_usd, plan.problems.len()), (Some(5.0), 0), "{plan:?}");

    let merged = merge(&core, &[ops, docs], "Atelier").await;
    assert_eq!(merge(&core, &[ops, docs], "Atelier").await, merged, "a request makes one");
    assert_eq!(merged.from, ["Ops", "Docs"]);
    let id = merged.agent_id;
    let shown = snapshot(&core).await;
    let one = own(&shown, id).own;
    assert_eq!((one.domain.as_str(), one.status), ("Ops, Docs", Standing::Active));
    let strict = json!({ "alone": ["read"], "ask": ["push", "merge", "commit"], "never": [] });
    assert_eq!(json!(one.rights), strict, "it does alone what each of them did alone");
    assert!(before.profiles.iter().all(|old| own(&shown, old.id).own.status == Standing::Archived));
    let gone = core.ask::<moves::PreviewMochi>(json!({ "agentId": ops })).await;
    let problem = "agents.move: Ops is archived; restore it before moving it";
    assert_eq!((gone.brain.files, gone.plain, gone.problem.as_deref()), (0, true, Some(problem)));
    let both = json!({ "threadId": was, "agentId": id });
    assert_eq!(core.refused::<GetBrain>(both).await.data.unwrap()["field"], "agentId", "each speaks for itself");
    let copies: Vec<_> = shown.routines.iter().filter(|routine| routine.agent_id == id).collect();
    assert!(copies.iter().any(|copy| copy.name == "Docs: Look" && copy.prompt == look.prompt && copy.enabled));
    let briefs = copies.iter().filter(|copy| copy.builtin.is_some() && copy.enabled);
    assert_eq!((copies.len(), briefs.count()), (3, 1), "one morning brief is enough");
    assert!(shown.watches.iter().any(|watch| watch.agent_id == id && watch.thread_id == seen.id));
    let kept = shown.entrusted.iter().find(|entrusted| entrusted.thread_id == given.id).unwrap();
    assert_eq!((kept.agent_id, kept.objective.as_str()), (id, "Keep it tidy"));

    let told = async || {
        json!(core.messages(merged.thread_id).await)
            .to_string()
            .contains("make again here (`boite app help`): Ink (Ops).")
    };
    soon("it is told which pages stay behind", told).await;

    let path = brain(&core, id).await;
    let read = |name: &str| fs::read_to_string(path.join(name)).unwrap();
    assert!(
        read("notebooks/ops.md").contains("## Memory\n\nThe deploy runs on Fridays."),
        "{}",
        read("notebooks/ops.md")
    );
    assert_eq!(
        (&*read("notebooks/docs-deploy.md"), &*read("drafts/plan.txt")),
        ("# deploy\n\nOn merge.\n", "A plan\n")
    );
    let items = core.ask::<ListItems>(json!({ "agentId": id })).await;
    let texts: Vec<_> = items.items.iter().map(|item| item.text.as_str()).collect();
    assert_eq!(
        texts,
        ["Ops: Approve it", "Docs: Name the page", "Ops: Ship it"],
        "what waits for its person comes first"
    );
    let found = core.ask::<Recall>(json!({ "agentId": id, "query": "Watch the printer" })).await;
    assert!(found.hits.iter().any(|hit| hit.r#where == was.to_string()), "it recalls their conversations: {found:?}");

    assert_eq!(
        send(&core, &hook.trigger, &[&secret], "{}").0,
        202,
        "what woke one of them wakes it, by the same address"
    );
    let status = |shown: &Snapshot| shown.status.iter().find(|status| status.agent_id == id).unwrap().clone();
    let is_free = |shown: &Snapshot| {
        let trigger = shown.triggers.iter().find(|one| one.id == hook.trigger.id).unwrap();
        assert_eq!(trigger.own.agent_id, id);
        trigger.last_outcome == Some(Outcome::Fired) && status(shown).merged.unwrap().undo.is_none()
    };
    let origins = status(&until(&mut core, is_free).await).merged.unwrap();
    assert_eq!(origins.from.iter().map(|old| old.agent_id).collect::<Vec<_>>(), [ops, docs]);

    core.ask::<Undo>(json!({ "agentId": id, "requestId": "undo-atelier" })).await;
    core.ask::<Undo>(json!({ "agentId": id, "requestId": "undo-atelier" })).await;
    let after = snapshot(&core).await;
    for old in [ops, docs] {
        assert_eq!(life(&after, old), life(&before, old), "it is what it was");
    }
    assert_eq!(own(&after, id).own.status, Standing::Archived);
    assert_eq!(fs::read_to_string(ops_brain.join("MEMORY.md")).unwrap(), "The deploy runs on Fridays.\n");
    let told = core.refused::<Undo>(json!({ "agentId": id })).await.message;
    assert!(told.contains("was undone already"), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn one_that_works_or_waits_for_its_person_is_not_merged() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (ada, thread) = at_rest(&mut core, &folder, "Ada").await;
    let (bob, _) = at_rest(&mut core, &folder, "Bob").await;
    let both = json!({ "agentIds": [ada, bob], "into": bob, "name": "Both" });
    let blocked = async |core: &Core| {
        let shown = preview(core, &[ada, bob]).await;
        assert_eq!(shown.plan.is_none(), shown.candidates.iter().any(|one| one.blocked.is_some()));
        shown.candidates.into_iter().find(|one| one.agent_id == ada).unwrap().blocked
    };
    assert_eq!(blocked(&core).await, None);

    let turn = core.prompt(thread, "/slow 60000\nOne.").await;
    assert_eq!(blocked(&core).await, Some(Block::Busy));
    let refused = core.refused::<Merge>(both.clone()).await;
    assert!(refused.message.contains("Ada cannot be merged now: it is at work"), "{}", refused.message);
    core.stop_turn(&turn).await;

    let question = core.ask::<Ask>(json!({ "threadId": thread, "text": "Which one?" })).await;
    assert_eq!(blocked(&core).await, Some(Block::Waiting), "{question:?}");
    assert!(core.refused::<Merge>(both).await.message.contains("Ada cannot be merged now: a question"));

    for (ids, into, why) in [
        (vec![bob], bob, "expected two or more mochis"),
        (vec![bob, bob], bob, "expected two or more mochis"),
        (vec![ada, bob, ada], bob, "each once"),
        (vec![bob, MochiId::new()], bob, "on this machine"),
        (vec![ada, bob], MochiId::new(), "into: expected one of agentIds"),
    ] {
        let told = core.refused::<Merge>(json!({ "agentIds": ids, "into": into, "name": "Both" })).await.message;
        assert!(told.contains(why), "{told}");
    }
    let nobody = json!({ "agentIds": [bob, "agt_profile_elsewhere"], "into": bob, "name": "Both" });
    let told = core.misread::<Merge>(nobody).await;
    assert_eq!(told.code, code::REFUSED, "{}", told.message);
    assert!(told.message.contains("no mochi agt_profile_elsewhere on this machine"), "{}", told.message);
    assert_eq!(snapshot(&core).await.profiles.len(), 2);
    core.stop().await;
}

#[tokio::test]
async fn a_merge_is_whole_or_never_was_and_one_brought_back_keeps_it() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (ada, _) = at_rest(&mut core, &folder, "Ada").await;
    let (bob, _) = at_rest(&mut core, &folder, "Bob").await;
    let half = MochiId::new();
    let begun = folder.path().join("half");
    fs::create_dir_all(&begun).unwrap();
    write(&begun, "MEMORY.md", "half a map");
    // The core stops in the middle of one.
    let mut core = {
        core.crash().await;
        let row = rusqlite::params![format!("merging/{half}"), json!(begun).to_string()];
        folder.journal().execute("INSERT INTO documents (id, data) VALUES (?1, ?2)", row).unwrap();
        Core::start(&folder).await
    };
    assert!(!begun.exists(), "what it wrote is gone");
    assert_eq!(count(&folder, "SELECT count(*) FROM documents WHERE id LIKE 'merging/%'"), 0);

    // Not under the name of another one. Both it is made of leave theirs, which one that comes since may take.
    let (cy, _) = at_rest(&mut core, &folder, "Cy").await;
    let taken = json!({ "agentIds": [ada, bob], "into": ada, "name": "cy" });
    assert_eq!(core.refused::<Merge>(taken).await.data.unwrap()["says"], "mochi-name");
    let merged = merge(&core, &[ada, bob], "Duo").await;
    change(&core, cy, json!({ "name": "Bob" })).await;
    rested(&mut core, merged.agent_id).await;
    let back = core.refused::<Undo>(json!({ "agentId": merged.agent_id })).await;
    assert_eq!(back.data.unwrap()["says"], "mochi-name");
    change(&core, cy, json!({ "name": "Cy" })).await;
    core.crash().await;
    let core = Core::start(&folder).await;
    let undo = async |core: &Core| {
        let shown = snapshot(core).await.status;
        shown.into_iter().find(|status| status.agent_id == merged.agent_id).unwrap().merged.unwrap().undo
    };
    assert_ne!(undo(&core).await, Some(UndoBlock::Restored));
    change(&core, bob, json!({ "status": "active" })).await;
    assert_eq!(undo(&core).await, Some(UndoBlock::Restored));
    assert!(
        core.refused::<Undo>(json!({ "agentId": merged.agent_id })).await.message.contains("was restored meanwhile")
    );
    core.stop().await;
}

async fn cards(core: &Core, id: MochiId) -> Vec<Domain> {
    core.ask::<domains::List>(json!({ "agentId": id })).await.domains
}

/// A card as it is read, with what its person changed.
fn card(id: MochiId, domain: &Domain, change: Value) -> Value {
    let mut card = json!({ "agentId": id, "notebook": domain.entry.notebook, "expectedRevision": domain.revision,
        "name": domain.entry.name, "role": domain.role, "instructions": domain.instructions });
    if let Some(rules) = &domain.rules {
        card["rules"] = json!(rules);
    }
    card.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    card
}

#[tokio::test]
async fn each_domain_has_a_card_that_rewrites_only_what_it_shows() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (ops, _) = at_rest(&mut core, &folder, "Ops").await;
    let (docs, _) = at_rest(&mut core, &folder, "Docs").await;
    let look = routine(&core, ops, json!({ "kind": "interval", "everyMinutes": 60 }), "Look.").await;
    // Together their rules are longer than a session reads: each keeps its own in its notebook, over two of them.
    let house = "## House\n\nAsk before you delete.";
    let rules =
        |name: &str| (0..400).map(|line| format!("- {name} rule {line}: {}\n", "r".repeat(40))).collect::<String>();
    for (id, name) in [(ops, "Ops"), (docs, "Docs")] {
        write(&brain(&core, id).await, "AGENTS.md", format!("{house}\n\n## {name}\n\n{}", rules(name)));
    }
    let facts: String = (0..300).map(|line| format!("- fact {line}: {}\n", "m".repeat(40))).collect();
    write(&brain(&core, ops).await, "MEMORY.md", &facts);
    let plan = planned(&core, &[ops, docs]).await;
    assert!(plan.rules.split && plan.rules.shared == 1, "{:?}", plan.rules);
    assert!(cards(&core, ops).await.is_empty(), "one that was never merged has none");

    let id = merge(&core, &[ops, docs], "Duo").await.agent_id;
    let path = brain(&core, id).await;
    let book = |name: &str| fs::read_to_string(path.join(format!("notebooks/{name}.md"))).unwrap();
    assert!(fs::read_to_string(path.join("AGENTS.md")).unwrap().contains("Ask before you delete."));
    let listed = cards(&core, id).await;
    let (first, second) = (&listed[0], &listed[1]);
    assert_eq!((first.entry.name.as_str(), &first.entry.parts[..]), ("Ops", &["ops-2".to_string()][..]));
    assert_eq!(first.instructions, "/slow 0\nWatch the printer.");
    assert!(first.rules.as_ref().unwrap().ends_with(rules("Ops").trim_end()), "whole, over two notebooks");
    assert_eq!((first.entry.routine_ids.len(), second.entry.routine_ids.len()), (2, 1));
    assert!(!first.entry.routine_ids.contains(&look.id.to_string()), "they are copies");

    let whole = [book("ops"), book("ops-2")];
    core.ask::<domains::Save>(card(id, first, json!({}))).await;
    assert_eq!([book("ops"), book("ops-2")], whole, "nothing changed, nothing is written");
    let change = json!({ "name": "Infra", "role": "Servers", "rules": "Run the tests first." });
    let saved = core.ask::<domains::Save>(card(id, first, change)).await;
    assert_eq!((saved.role.as_str(), saved.rules.as_deref()), ("Servers", Some("Run the tests first.")));
    let now = [book("ops"), book("ops-2")].concat();
    assert!(now.starts_with("# ops: domain of Ops\n") && now.contains("- fact 0:") && now.contains("- fact 299:"));

    let reason = async |params: Value| core.refused::<domains::Save>(params).await.data.unwrap()["reason"].clone();
    assert_eq!(reason(card(id, first, json!({}))).await, "changed");
    let long = card(id, &saved, json!({ "rules": "x".repeat(70_000) }));
    let full = core.refused::<domains::Save>(long).await.data.unwrap();
    assert!(full["reason"] == "full" && full["characters"].as_u64() > full["max"].as_u64(), "{full}");
    core.ask::<Write>(json!({ "agentId": id, "name": "ops", "text": "The code changed" })).await;
    assert_eq!(reason(card(id, &saved, json!({}))).await, "changed", "it noted something there itself");
    write(&path, "notebooks/docs.md", "# docs\n\nAll of it again.\n");
    let docs = cards(&core, id).await.remove(1);
    assert_eq!(docs.problem, Some(Problem::Shape));
    assert_eq!(reason(card(id, &docs, json!({}))).await, "shape");
    fs::remove_file(path.join("notebooks/docs.md")).unwrap();
    let docs = cards(&core, id).await.remove(1);
    assert_eq!(docs.problem, Some(Problem::Missing));
    assert_eq!(reason(card(id, &docs, json!({}))).await, "missing");

    // One merged before the list was kept: the same cards, from its instructions.
    let kept = cards(&core, id).await;
    fs::remove_file(path.join("domains.json")).unwrap();
    let read = cards(&core, id).await;
    assert_eq!(read[0].entry.name, "Ops", "a name was only on its card");
    assert_eq!(read[0].entry.routine_ids, kept[0].entry.routine_ids);
    assert_eq!(read[0].revision, kept[0].revision);
    core.stop().await;
}
