//! A conversation whose folder is there before its first message is sent, and is gone when it never is.

use crate::core::{Core, Folder, end, git, repository, soon};
#[cfg(target_os = "linux")]
use crate::mcp::{Agent, notes};
use api::{
    Empty,
    composer::{Prepare, Release},
    projects::{Add, Drafts},
    threads::{Create, List, Remove, Thread},
};
use client::Client;
use serde_json::{Value, json};
use std::{fs, path::Path};

/// What a client chose for a conversation of a project.
async fn chosen(core: &Core, project: impl serde::Serialize, name: &str) -> Value {
    let account = core.account("echo").await.unwrap().id;
    json!({ "projectId": project, "providerId": "echo", "accountId": account, "preparationId": name })
}

fn with(choice: &Value, name: &str, value: impl Into<Value>) -> Value {
    let mut choice = choice.clone();
    choice[name] = value.into();
    choice
}

async fn create(core: &Core, choice: Value) -> Thread {
    core.ask::<Create>(choice).await.read().unwrap()
}

/// The folders in one, by name.
fn inside(folder: &Path) -> Vec<String> {
    let Ok(all) = fs::read_dir(folder) else { return vec![] };
    let mut all: Vec<_> = all.map(|one| one.unwrap().file_name().to_string_lossy().into_owned()).collect();
    all.sort();
    all
}

fn reason(problem: &api::Problem) -> &str {
    problem.data.as_ref().and_then(|data| data["reason"].as_str()).unwrap_or_default()
}

#[tokio::test]
async fn what_is_prepared_is_seen_once_it_is_sent() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let drafts = core.call::<Drafts>(Empty {}).await;
    let place = Path::new(&drafts.path);
    let choice = chosen(&core, drafts.id, "first-draft").await;
    let ready = core.ask::<Prepare>(choice.clone()).await;
    assert_eq!(ready.preparation_id, "first-draft");
    assert_eq!(inside(place).len(), 1, "its folder is there");
    assert!(core.ask::<List>(json!({})).await.read().unwrap().is_empty(), "and nobody sees it");
    // The same twice is the same, and a name stands for one choice.
    assert_eq!(core.ask::<Prepare>(choice.clone()).await.thread_id, ready.thread_id);
    let refused = core.refused::<Prepare>(with(&choice, "permissionMode", "plan")).await.message;
    assert_eq!(refused, "preparationId was already used for another selection");
    let refused = core.refused::<Create>(with(&choice, "permissionMode", "plan")).await;
    assert_eq!(reason(&refused), "draft-preparation-mismatch", "{refused:?}");

    // Two of the same at the same time are one.
    let sent = with(&with(&choice, "title", "Hello there"), "permissionMode", "default");
    let (first, second) = tokio::join!(create(&core, sent.clone()), create(&core, sent.clone()));
    assert_eq!((first.id, second.id), (ready.thread_id, ready.thread_id));
    assert_eq!((&*first.title, Path::new(&first.cwd).parent()), ("Hello there", Some(place)));
    // It is a conversation like any other from now on.
    core.ask::<Release>(json!({ "preparationId": "first-draft" })).await;
    assert!(Path::new(&first.cwd).is_dir());
    assert_eq!((inside(place).len(), core.ask::<List>(json!({})).await.read().unwrap().len()), (1, 1));
    let refused = core.misread::<Prepare>(with(&choice, "preparationId", "short")).await.message;
    assert_eq!(refused, "preparationId: expected 8 to 128 URL-safe characters");
    core.stop().await;
}

/// The processes a conversation has now, for who asks.
async fn running(core: &Core, thread: api::ThreadId) -> Vec<u32> {
    let known = core.ask::<api::trace::Get>(json!({ "threadId": thread })).await;
    known.iter().filter(|process| process.exited_at.is_none()).map(|process| process.pid).collect()
}

/// The agents that work in a folder, where Git comes and goes too.
#[cfg(target_os = "linux")]
fn at_work(folder: &Path) -> Vec<String> {
    let all = fs::read_dir("/proc").unwrap().flatten();
    let there = all.filter(|one| {
        let link = |name: &str| fs::read_link(one.path().join(name)).unwrap_or_default();
        link("cwd") == folder && link("exe").ends_with("boite")
    });
    there.map(|one| one.file_name().to_string_lossy().into_owned()).collect()
}

/// Its agent is there before the message is, reads that one, and is gone when no message comes.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_agent_starts_while_its_first_message_is_written() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let drafts = core.call::<Drafts>(Empty {}).await;
    let place = host::real(&drafts.path).unwrap();
    let choice = with(&chosen(&core, drafts.id, "with-an-agent").await, "subscribe", true);
    core.ask::<Prepare>(choice.clone()).await;
    let there = place.join(&inside(&place)[0]);
    soon("its agent runs", async || at_work(&there).len() == 1).await;
    let agent = at_work(&there);
    // Who asks what runs is told, though no list has the conversation.
    let hidden = core.ask::<Prepare>(choice.clone()).await.thread_id;
    soon("its process is known", async || running(&core, hidden).await.len() == 1).await;
    let sent = create(&core, choice.clone()).await;
    let said = core.answer(sent.id, "/shell echo $PPID").await;
    assert!(said.contains(&agent[0]), "{said} is not {agent:?}");
    // A program of the core has its name until it is started. Another agent would stay.
    soon("no other agent is there", async || at_work(&there) == agent).await;
    assert_eq!(running(&core, sent.id).await.len(), 1, "it is told once");
    // Its turn was over before any screen showed the conversation, and it stayed for the one that will.
    let said = core.answer(sent.id, "/shell echo $PPID").await;
    assert!(said.contains(&agent[0]), "{said} is no longer {agent:?}");

    // Another choice in the message than in what was prepared has an agent of its own.
    core.keep_agents().await;
    core.ask::<Prepare>(with(&choice, "preparationId", "with-another")).await;
    let other = inside(&place).into_iter().map(|name| place.join(name)).find(|one| *one != there).unwrap();
    soon("the second runs", async || at_work(&other).len() == 1).await;
    let sent = create(&core, with(&choice, "preparationId", "with-another")).await;
    core.change(sent.id, json!({ "permissionMode": "plan" })).await;
    let said = core.answer(sent.id, "Good evening").await;
    assert!(said.contains("Good evening"), "{said}");
    soon("one agent is left", async || at_work(&other).len() == 1).await;

    let third = with(&choice, "preparationId", "with-a-third");
    let hidden = core.ask::<Prepare>(third).await.thread_id;
    let third = inside(&place).into_iter().map(|name| place.join(name)).find(|one| *one != there && *one != other);
    let third = third.unwrap();
    soon("the third runs", async || at_work(&third).len() == 1).await;
    soon("its process is known", async || running(&core, hidden).await.len() == 1).await;
    core.ask::<Release>(json!({ "preparationId": "with-a-third" })).await;
    assert!(at_work(&third).is_empty() && !third.exists(), "gone by the time it is said");
    assert!(running(&core, hidden).await.is_empty());
    let doors = folder.journal().query_row("SELECT count(*) FROM doors", [], |row| row.get(0));
    assert_eq!(doors, Ok(2), "nobody speaks for a conversation that never came to be");
    core.stop().await;
}

/// Its servers answer it before anybody sees its conversation, and go on once it is there.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_agent_with_servers_starts_as_early() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    core.keep_agents().await;
    notes(&core, &folder).await;
    let drafts = core.call::<Drafts>(Empty {}).await;
    let place = host::real(&drafts.path).unwrap();
    let choice = with(&chosen(&core, drafts.id, "with-servers").await, "subscribe", true);
    core.ask::<Prepare>(choice.clone()).await;
    let there = place.join(&inside(&place)[0]);
    let token = || {
        let variables = fs::read_to_string(format!("/proc/{}/environ", at_work(&there).first()?)).ok()?;
        variables.split('\0').find_map(|one| Some(one.strip_prefix("BOITE_AGENT_TOKEN=")?.to_string()))
    };
    soon("its agent runs", async || token().is_some()).await;
    let (own, agent) = (at_work(&there), Agent::of(&core, &token().unwrap()));
    let said = agent.call("notes", "read_note").await.unwrap();
    assert!(said.starts_with("The note says 1789"), "{said}");
    let sent = create(&core, choice).await;
    let answer = core.answer(sent.id, "/shell echo $PPID").await;
    assert!(answer.contains(&own[0]), "{answer} is not {own:?}");
    assert_eq!(agent.call("notes", "read_note").await.unwrap(), said, "from the same process");
    core.stop().await;
}

#[tokio::test]
async fn a_worktree_that_is_not_wanted_goes_with_its_branch() {
    let folder = Folder::new();
    let project = repository(&folder);
    let core = Core::start(&folder).await;
    let added = core.ask::<Add>(json!({ "path": project })).await;
    let both = || {
        let worktrees = git(&project, &["worktree", "list", "--porcelain"]).matches("worktree ").count();
        (worktrees, git(&project, &["branch", "--format=%(refname:short)"]).lines().count())
    };
    let choice = with(&chosen(&core, added.id, "a-worktree").await, "worktree", json!({}));
    core.ask::<Prepare>(choice.clone()).await;
    assert_eq!(both(), (2, 2));
    core.ask::<Release>(json!({ "preparationId": "a-worktree" })).await;
    assert_eq!(both(), (1, 1));
    // The answer to the one it took back may come late, and what it asked for is not made again.
    let refused = core.refused::<Prepare>(choice.clone()).await;
    assert_eq!(reason(&refused), "draft-preparation-expired");
    assert_eq!(both(), (1, 1));

    // Sent under that name, it is made as if nothing had been.
    let made = create(&core, choice.clone()).await;
    assert_eq!(both(), (2, 2));
    // And one that is sent has the worktree that was there.
    let other = with(&choice, "preparationId", "another-worktree");
    let ready = core.ask::<Prepare>(other.clone()).await;
    let sent = create(&core, other).await;
    assert_eq!((sent.id, both()), (ready.thread_id, (3, 3)));
    let head = git(Path::new(&sent.cwd), &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(sent.branch.as_deref(), Some(&*head));
    assert!(sent.branch_naming_pending && sent.worktree_start.is_some() && sent.cwd != made.cwd);
    core.stop().await;
}

#[tokio::test]
async fn a_connection_has_one_and_takes_it_along() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let drafts = core.call::<Drafts>(Empty {}).await;
    let (place, hidden) = (Path::new(&drafts.path), folder.data().join("incognito"));
    let (client, events) = core.another().await;
    let prepare = async |client: &Client, choice: &Value| {
        client.call::<Prepare>(&serde_json::from_value(choice.clone()).unwrap()).await.unwrap()
    };
    let plain = chosen(&core, drafts.id, "plain-draft").await;
    prepare(&client, &plain).await;
    assert_eq!(inside(place).len(), 1);
    // Another choice takes the place of the first.
    let secret = with(&with(&plain, "preparationId", "secret-draft"), "incognito", true);
    let ready = prepare(&client, &secret).await;
    assert_eq!(inside(&hidden), [ready.thread_id.to_string()]);
    soon("the first is gone", async || inside(place).is_empty()).await;
    // What one connection prepared is nothing to another.
    prepare(&core.client, &plain).await;
    let sent = create(&core, with(&secret, "title", "Mine")).await;
    assert_ne!(sent.id, ready.thread_id);
    drop((client, events));
    let left = [sent.id.to_string()];
    soon("the second is gone with who prepared it", async || inside(&hidden) == left).await;
    assert_eq!(inside(place).len(), 1);

    // An ending core leaves none.
    core.stop().await;
    assert!(inside(place).is_empty() && !hidden.exists());
}

#[tokio::test]
async fn what_somebody_uses_or_takes_away_is_theirs() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let drafts = core.call::<Drafts>(Empty {}).await;
    let place = Path::new(&drafts.path);
    let choice = chosen(&core, drafts.id, "taken-away").await;
    let hidden = core.ask::<Prepare>(choice.clone()).await.thread_id;
    // Its agent works there, and Windows takes no folder away from under somebody.
    soon("its agent runs", async || running(&core, hidden).await.len() == 1).await;
    end(running(&core, hidden).await[0]);
    let there = place.join(&inside(place)[0]);
    soon("its folder goes", async || fs::remove_dir(&there).is_ok()).await;
    let refused = core.refused::<Create>(choice.clone()).await;
    assert_eq!(reason(&refused), "draft-preparation-expired", "{refused:?}");
    // What was written is sent all the same, the second time.
    let sent = create(&core, choice.clone()).await;
    assert!(Path::new(&sent.cwd).is_dir());

    let other = with(&choice, "preparationId", "found-by-somebody");
    core.ask::<Prepare>(other).await;
    let found = inside(place).into_iter().map(|name| place.join(name)).find(|found| found != Path::new(&sent.cwd));
    let found = found.unwrap();
    core.ask::<Add>(json!({ "path": found })).await;
    core.ask::<Release>(json!({ "preparationId": "found-by-somebody" })).await;
    assert!(found.is_dir(), "it is a project now");

    // An incognito conversation is not erased from under another one either.
    let secret = core.incognito("echo").await;
    let project = core.ask::<Add>(json!({ "path": secret.cwd })).await;
    let there = create(&core, with(&choice, "projectId", json!(project.id))).await;
    let refused = core.refused::<Remove>(json!({ "threadId": secret.id })).await.message;
    assert!(refused.contains("works there: archive it first"), "{refused}");
    assert!(Path::new(&secret.cwd).is_dir());
    core.ask::<Remove>(json!({ "threadId": there.id })).await;
    core.ask::<Remove>(json!({ "threadId": secret.id })).await;
    assert!(!Path::new(&secret.cwd).exists(), "gone by the time it is said");
    core.stop().await;
}

#[tokio::test]
async fn what_a_core_that_was_cut_prepared_goes_at_the_next_start() {
    let folder = Folder::new();
    let project = repository(&folder);
    let core = Core::start(&folder).await;
    let drafts = core.call::<Drafts>(Empty {}).await;
    let place = Path::new(&drafts.path);
    let added = core.ask::<Add>(json!({ "path": project })).await;
    let sent = chosen(&core, drafts.id, "this-is-sent").await;
    core.ask::<Prepare>(sent.clone()).await;
    let sent = create(&core, sent).await;
    core.ask::<Prepare>(chosen(&core, drafts.id, "this-is-not").await).await;
    let (other, _events) = core.another().await;
    let worktree = with(&chosen(&core, added.id, "nor-is-this").await, "worktree", json!({}));
    other.call::<Prepare>(&serde_json::from_value(worktree).unwrap()).await.unwrap();
    assert_eq!((inside(place).len(), git(&project, &["branch"]).lines().count()), (2, 2));
    core.crash().await;
    assert_eq!(inside(place).len(), 2);

    let core = Core::start(&folder).await;
    let left = [Path::new(&sent.cwd).file_name().unwrap().to_string_lossy().into_owned()];
    soon("the draft is gone", async || inside(place) == left).await;
    soon("the branch is gone", async || git(&project, &["branch"]).lines().count() == 1).await;
    assert_eq!(core.row(sent.id).await.cwd, sent.cwd);
    core.stop().await;
}
