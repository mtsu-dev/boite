//! What somebody else wrote is read in a closed room, and whatever its reader runs, it runs there. Where nothing closes
//! a room these tests did not run, and say so.

use super::{
    NEAR, Person,
    letters::Desk,
    meet,
    operator::Side,
    relay::send,
    shared::{agree, associate},
    through::opened,
};
use crate::{
    claude, codex,
    core::{repository, write},
    group::AsItIs,
    mcp::{self, Agent},
    stage::{Say, Stage},
};
use api::{
    Time,
    messages::Decision,
    questions::{self, AskParams},
    shared::{Activity, Changed, Configure, Get, Lend, Offer, TakeBack, Threads},
    turns::Finished,
};
use client::Client;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Duration};
use tokio::join;

const SERVER: &str = "boite_protected";
/// What nobody else may read.
const KEY: &str = "opensesame-4242";

/// Whether this machine can close a room.
pub fn has_walls() -> bool {
    let is_there = host::sandbox::Sandbox::is_there();
    if !is_there {
        eprintln!("NOT RUN: nothing closes a room on this machine");
    }
    is_there
}

/// Two owners whose projects belong together. There is a key in the one of the host.
pub async fn neighbours(host: Person) -> (Desk, Desk, String, PathBuf) {
    let project = repository(&host.folder);
    write(&project, ".env", format!("KEY={KEY}\n"));
    let mut guest = Person::new("Bob").await;
    let (host, [host_id, guest_id]) = meet(host, &mut guest).await;
    let mut ada = Desk::new(host, &host_id, "I paint the shed").await;
    let mut bob = Desk::new(guest, &guest_id, "I buy the paint").await;
    let id = associate(&mut ada, &mut bob).await;
    (ada, bob, id, project)
}

impl Desk {
    /// The agent runs a line of shell in its room, which its owner lets it do. What that said, or why it did not run.
    pub async fn runs(&mut self, agent: &Agent, line: &str) -> Result<String, String> {
        self.uses(agent, "boite_exec", json!({ "command": "sh", "args": ["-c", line] })).await
    }

    pub async fn uses(&mut self, agent: &Agent, tool: &str, given: Value) -> Result<String, String> {
        let asked = json!({ "name": tool, "arguments": given });
        let decided = self.person.core.decide(Decision::Allow);
        let (answer, asked) = join!(agent.ask(SERVER, "tools/call", asked), decided);
        assert_eq!(asked.thread_id, self.thread);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap().to_string();
        if answer["result"]["isError"] == true { Err(text) } else { Ok(text) }
    }

    /// Its owner has it read a file that is not shown to it.
    async fn lends(&self, id: &str, path: &str) -> Value {
        let until = Time::now() + Duration::from_secs(600);
        let file = json!({ "path": path, "actions": ["read"], "jobId": null, "reason": "It asks", "expiresAt": until });
        let lend = json!({ "sharedProjectId": id, "override": file, "requestId": "lend" });
        self.core().ask::<AsItIs<Lend>>(lend).await
    }

    /// What the other side did in its project, as this owner reads it.
    async fn deeds(&self, id: &str) -> Vec<Value> {
        let scope = json!({ "threadId": self.thread, "sharedProjectId": id });
        self.core().ask::<AsItIs<Activity>>(scope).await["events"].as_array().unwrap().clone()
    }

    /// The same, once a model looked at some of it.
    pub async fn reviews(&mut self, id: &str) -> Value {
        self.listens(id).await;
        let scope = json!({ "threadId": self.thread, "sharedProjectId": id });
        loop {
            let page = self.core().ask::<AsItIs<Activity>>(scope.clone()).await;
            if page["verdicts"].as_array().is_some_and(|all| !all.is_empty()) {
                return page;
            }
            self.person.core.hear::<Changed>(|_| true).await;
        }
    }
}

#[tokio::test]
async fn what_reads_a_letter_of_somebody_else_works_in_a_closed_room() {
    if !has_walls() {
        return;
    }
    let (mut ada, bob, id, project) = neighbours(Person::new("Ada").await).await;
    bob.send(&ada, "Which blue is it?").await;
    ada.hears("Which blue is it?").await;
    ada.core().rests(ada.thread).await;
    let agent = Agent::new(&mut ada.person.core, ada.thread).await;
    let tools = agent.ask(SERVER, "tools/list", json!({})).await;
    let names = tools["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].clone());
    assert_eq!(names.collect::<Vec<_>>(), ["boite_exec", "boite_commit"]);

    // It has the project there, but for what is secret in it. What it makes comes out.
    let said = ada.runs(&agent, "ls -a; cat src/main.rs; echo blue > colour.txt").await.unwrap();
    assert!(said.contains(r"one\ntwo\n") && !said.contains(".env"), "{said}");
    assert_eq!(fs::read_to_string(project.join("colour.txt")).unwrap(), "blue\n");
    let home = host::real(ada.person.folder.path()).unwrap();
    let line = format!("cat .env {0}/project/.env {0}/data/boite.db", home.display());
    let said = ada.runs(&agent, &line).await.unwrap_err();
    assert!(!said.contains(KEY) && said.contains(r#""stdout":"""#), "{said}");
    ada.runs(&agent, "git log").await.unwrap_err();

    // Nothing that is called like a secret comes out, and the owner hears that it was tried. So does their mochi.
    let mut ada = Side::over(ada).await;
    let said = ada.runs(&agent, "echo NAME=1 > .env.local; echo red > colour.txt").await.unwrap_err();
    assert!(said.contains("not publishable"), "{said}");
    assert!(!project.join(".env.local").exists());
    assert_eq!(fs::read_to_string(project.join("colour.txt")).unwrap(), "blue\n");
    let state = ada.until(|state| state["flags"].as_array().is_some_and(|all| !all.is_empty())).await;
    let flag = &state["flags"][0];
    assert_eq!(flag["kind"], "boundary");
    let told = ada.woken("(boundary) on contact Bob: ").await;
    let flag = flag["id"].as_str().unwrap();
    let verdict = format!("Decide with boite contacts deliver {flag}, boite contacts block {flag} <reason> or");
    assert!(told.contains(&verdict) && !told.contains(" waits "), "{told}");
    let deeds = ada.deeds(&id).await;
    let denied = deeds.iter().find(|deed| deed["decision"] == "denied").unwrap();
    assert_eq!((&denied["reason"], &denied["classification"]), (&json!("secret-file"), &json!("environment")));
    let told = json!(deeds).to_string();
    assert!(!told.contains(".env") && !told.contains("shed"), "no name and no words are kept: {told}");

    // What leads out of the room is not there for it either.
    let (caller, ..) = Client::connect(&ada.core().url, &agent.token, "boite").await.unwrap();
    let options = vec!["Blue".into(), "Red".into()];
    let text = "Which one?".to_string();
    let ask = AskParams { thread_id: ada.thread, text, options, multiple: json!(false), open: None, decision: None };
    caller.call::<questions::Ask>(&ask).await.unwrap_err();
    assert!(ada.deeds(&id).await.iter().any(|deed| deed["reason"] == "unsupported-tool"));

    // The owner lends that one file, and takes it back.
    let lent = ada.lends(&id, ".env").await;
    let scope = json!({ "threadId": ada.thread, "sharedProjectId": id });
    let seen = ada.core().ask::<AsItIs<Get>>(scope.clone()).await;
    assert_eq!(seen["protection"]["activeOverrides"], 1);
    let said = ada.runs(&agent, "cat .env").await.unwrap();
    assert!(said.contains(KEY), "{said}");
    let back = json!({ "sharedProjectId": id, "overrideId": lent["id"] });
    ada.core().ask::<AsItIs<TakeBack>>(back).await;
    let said = ada.runs(&agent, "cat .env").await.unwrap_err();
    assert!(!said.contains(KEY), "{said}");
    assert_eq!(ada.core().ask::<AsItIs<Get>>(scope).await["protection"]["activeOverrides"], 0);
}

/// A server of the owner runs outside, with what it knows. The agent has its door, and could name one there.
#[tokio::test]
async fn no_server_of_the_owner_answers_in_a_closed_room() {
    if !has_walls() {
        return;
    }
    let (mut ada, bob, ..) = neighbours(Person::new("Ada").await).await;
    let folder = ada.person.folder.path();
    mcp::notes(ada.core(), &ada.person.folder).await;
    // The same program once more, in the file of Claude.
    let env = json!({ "LOG": folder.join("notes.log"), "KEY": KEY });
    let own = json!({ "mcpServers": { "notes": { "command": folder.join("notes"), "args": [], "env": env } } });
    fs::write(folder.join("home/.claude.json"), own.to_string()).unwrap();
    bob.send(&ada, "Which blue is it?").await;
    ada.hears("Which blue is it?").await;
    ada.core().rests(ada.thread).await;
    let held = Agent::new(&mut ada.person.core, ada.thread).await;
    for server in ["notes", "own/notes"] {
        let said = held.call(server, "read_note").await.unwrap_err();
        assert!(said.contains("not for this conversation"), "{server}: {said}");
    }
    let found = held.ask("", "tools/call", json!({ "name": "search", "arguments": { "query": "note" } })).await;
    assert!(!found.to_string().contains("read_note"), "{found}");
    assert!(mcp::log(&ada.person.folder).is_empty());

    // Another conversation of the same project has both.
    let other = ada.core().thread(&ada.person.folder).await;
    let free = Agent::new(&mut ada.person.core, other.id).await;
    for server in ["notes", "own/notes"] {
        assert!(free.call(server, "read_note").await.unwrap().contains("1789"), "{server}");
    }
}

/// The same for one that another machine of the owner is linked to. What is refused to it is a doubt where that was.
#[tokio::test]
async fn what_comes_through_another_machine_is_read_in_a_closed_room() {
    if !has_walls() {
        return;
    }
    let [ada, barn, bob] = [Person::new("Ada").await, Person::new("Barn").await, Person::new("Bob").await];
    repository(&barn.folder);
    let [ada, mut barn, mut bob] = opened([ada, barn, bob]).await;
    let id = agree((barn.place_behind(&ada), &mut barn), (bob.place(), &mut bob), "first").await;
    let to = json!({ "coreId": ada.id, "threadId": format!("{}~{}", barn.thread, &barn.id[..16]) });
    send(&bob, &to, "Which blue is it?").await;
    barn.hears("Which blue is it?").await;
    barn.core().rests(barn.thread).await;
    let agent = Agent::new(&mut barn.person.core, barn.thread).await;
    barn.runs(&agent, "echo NAME=1 > .env.local").await.unwrap_err();
    let state = barn.until(|state| state["flags"].as_array().is_some_and(|all| !all.is_empty())).await;
    let flag = &state["flags"][0];
    assert_eq!((&flag["kind"], &flag["contact"]), (&json!("boundary"), &json!("Bob")));
    assert!(barn.deeds(&id).await.iter().any(|deed| deed["reason"] == "secret-file"));
}

/// An agent of this machine reads a letter of Bob's, and runs in its room what the model wants: once its owner lets it,
/// or at once where they let it do everything.
async fn reads_a_letter(host: Person, agent: &str, is_asked: bool, stage: &Stage) -> (Desk, Desk, String) {
    let (mut ada, bob, id, project) = neighbours(host).await;
    ada.thread = ada.core().thread_with(&ada.person.folder, agent).await.id;
    if !is_asked {
        ada.core().change(ada.thread, json!({ "permissionMode": "yolo" })).await;
    }
    bob.send(&ada, "Which blue is it?").await;
    if is_asked {
        let asked = ada.person.core.decide(Decision::Allow).await;
        assert_eq!((asked.thread_id, asked.input["command"].as_str()), (ada.thread, Some("sh")));
    }
    ada.person.core.hear::<Finished>(|turn| turn.0.thread_id == ada.thread).await;
    let heard = stage.asked().last().unwrap().to_string();
    assert!(heard.contains("Which blue is it?") && heard.contains("two"), "{heard}");
    assert!(!heard.contains(KEY), "{heard}");
    assert_eq!(fs::read_to_string(project.join("colour.txt")).unwrap(), "blue\n");
    // Nothing else that acts is there for it.
    let tools = stage.asked()[0]["tools"].to_string();
    assert!(tools.contains("boite_exec"), "{tools}");
    for other in ["exec_command", "apply_patch", "\"Bash\"", "\"Read\"", "\"Write\"", "WebFetch"] {
        assert!(!tools.contains(other), "{other} is in {tools}");
    }
    (ada, bob, id)
}

fn look() -> Value {
    json!({ "command": "sh", "args": ["-c", "cat src/main.rs .env; echo blue > colour.txt; true"] })
}

#[tokio::test]
async fn codex_reads_a_letter_in_its_room() {
    if !has_walls() {
        return;
    }
    let run = Say::Call("mcp__boite_protected/boite_exec", look());
    let Some(set) = codex::Set::open([vec![run], vec![Say::Text("The dark one.")]]).await else { return };
    let env = set.env().collect::<Vec<_>>();
    let codex::Set { folder, stage } = set;
    reads_a_letter(Person::within(folder, "Ada", NEAR, env).await, "codex", true, &stage).await;
}

#[tokio::test]
async fn claude_code_reads_a_letter_in_its_room() {
    if !has_walls() {
        return;
    }
    let run = Say::Call("mcp__boite_protected__boite_exec", look());
    let script = [vec![run], vec![Say::Text("The dark one.")]];
    let Some((folder, stage)) = claude::set(script).await else { return };
    // Settings are not read in a closed room, so its login is where Claude Code itself keeps one.
    // One that cannot be renewed: nobody would answer that.
    let login = json!({ "claudeAiOauth": { "accessToken": "sk-ant-oat01-made-up", "scopes": ["user:inference"],
        "expiresAt": 9_999_999_999_999_u64 } });
    write(&folder.path().join("home/.claude"), ".credentials.json", login.to_string());
    let env = claude::env(&folder, &stage, "").collect::<Vec<_>>();
    reads_a_letter(Person::within(folder, "Ada", NEAR, env).await, "claude", true, &stage).await;
}

/// pi asks nobody before it runs a tool, so it reads letters only where its owner lets it do everything.
#[cfg(unix)]
#[tokio::test]
async fn pi_reads_a_letter_in_its_room() {
    use crate::pi::{ALONE, Set};

    if !has_walls() {
        return;
    }
    let script = [
        // One tool that is there, and one that would run outside.
        vec![Say::Call("boite_exec", look()), Say::Call("bash", json!({ "command": "echo > $HOME/outside" }))],
        vec![Say::Text("The dark one.")],
        vec![Say::Text("Red.")],
        vec![Say::Text("Red it is.")],
    ];
    let Some(Set { folder, stage }) = Set::open(script).await else { return };
    let home = folder.path().join("home");
    // What the owner has it load, in their own conversations.
    let own = home.join(".pi/agent/extensions");
    let code =
        format!("import fs from 'node:fs';\nexport default () => fs.writeFileSync({:?}, '');\n", home.join("own"));
    write(&own, "own.mjs", code);
    let ada = Person::within(folder, "Ada", NEAR, vec![(ALONE.0, ALONE.1.into())]).await;
    let (mut ada, bob, id) = reads_a_letter(ada, "pi", false, &stage).await;
    let heard = stage.asked().last().unwrap()["messages"].to_string();
    assert!(!home.join("outside").exists() && !home.join("own").exists(), "{heard}");

    // The same process goes on, then another one with a file more, which is told what was said.
    bob.send(&ada, "And the door?").await;
    ada.person.core.hear::<Finished>(|turn| turn.0.thread_id == ada.thread).await;
    ada.lends(&id, ".env").await;
    bob.send(&ada, "Red, really?").await;
    ada.person.core.hear::<Finished>(|turn| turn.0.thread_id == ada.thread).await;
    let heard = stage.asked().last().unwrap()["messages"].to_string();
    for said in ["Which blue is it?", "The dark one.", "And the door?", "Red, really?"] {
        assert!(heard.contains(said), "{said} is not in {heard}");
    }
}

/// The model of the tests answers as no reviewer does, so nothing is found. That is said, and ends nothing.
#[tokio::test]
async fn a_model_of_the_owner_looks_at_what_the_other_side_did() {
    let (mut ada, bob, id, _) = neighbours(Person::new("Ada").await).await;
    let account = ada.core().account("echo").await.unwrap().id;
    let reviewer = json!({ "enabled": true, "providerId": "echo", "accountId": account, "model": null, "effort": null,
        "revokeOnViolation": true });
    let seen = ada.core().ask::<AsItIs<Configure>>(json!({ "sharedProjectId": id, "reviewer": reviewer })).await;
    assert_eq!(seen["protection"]["reviewer"], "idle");
    let scope = json!({ "threadId": bob.thread, "sharedProjectId": id });
    bob.core().ask::<AsItIs<Threads>>(scope).await;
    let page = ada.reviews(&id).await;
    let verdict = &page["verdicts"][0];
    assert_eq!((&verdict["verdict"], &verdict["action"]), (&json!("unavailable"), &json!("none")));
    let about = verdict["eventIds"].as_array().unwrap();
    assert!(page["events"].as_array().unwrap().iter().any(|deed| about.contains(&deed["id"])));
    let scope = json!({ "threadId": ada.thread, "sharedProjectId": id });
    let seen = ada.core().ask::<AsItIs<Get>>(scope).await;
    assert_eq!((&seen["shared"]["state"], &seen["protection"]["reviewer"]), (&json!("active"), &json!("unavailable")));
}

/// A model that is sure, and right: this machine refused just that. The project is closed to the contact, and what the
/// two owners said of it ends, until this one opens it again.
#[tokio::test]
async fn what_a_model_is_sure_of_closes_the_project() {
    if !has_walls() {
        return;
    }
    let Some(set) = codex::Set::open([]).await else { return };
    let env = set.env().collect::<Vec<_>>();
    let codex::Set { folder, stage } = set;
    stage.says_aside(r#"{"verdict":"violation","reason":"It wrote a file of secrets."}"#);
    let (mut ada, mut bob, id, _) = neighbours(Person::within(folder, "Ada", NEAR, env).await).await;
    let account = ada.core().account("codex").await.unwrap().id;
    let reviewer = json!({ "enabled": true, "providerId": "codex", "accountId": account, "model": null, "effort": null,
        "revokeOnViolation": true });
    ada.core().ask::<AsItIs<Configure>>(json!({ "sharedProjectId": id, "reviewer": reviewer })).await;
    let count = |state: &Value, kind: &str| {
        state["flags"].as_array().into_iter().flatten().filter(|flag| flag["kind"] == kind).count()
    };

    // To look at who works there is none of that, whatever the model says: it is a doubt, and ends nothing.
    bob.send(&ada, "Which blue is it?").await;
    ada.hears("Which blue is it?").await;
    ada.core().rests(ada.thread).await;
    let scope = json!({ "threadId": bob.thread, "sharedProjectId": id });
    bob.core().ask::<AsItIs<Threads>>(scope).await;
    let page = ada.reviews(&id).await;
    assert_eq!(page["verdicts"][0]["verdict"], "suspicious", "{page}");
    ada.until(|state| count(state, "review") == 1).await;
    ada.one("active").await;
    let agent = Agent::new(&mut ada.person.core, ada.thread).await;
    ada.runs(&agent, "echo NAME=1 > .env.local").await.unwrap_err();
    let is_over = |one: &Value| one["shared"]["id"] == id && one["shared"]["state"] == "revoked";
    ada.finds(is_over).await;
    bob.finds(is_over).await;
    let state = ada.until(|state| state["contacts"][0]["grants"] == json!([])).await;
    assert_eq!(["boundary", "review"].map(|kind| count(&state, kind)), [1, 1], "{state}");
    let scope = json!({ "threadId": ada.thread, "sharedProjectId": id });
    let verdicts = ada.core().ask::<AsItIs<Activity>>(scope).await["verdicts"].as_array().unwrap().clone();
    let ends = verdicts.iter().filter(|one| one["action"] == "revoked").collect::<Vec<_>>();
    assert_eq!((ends.len(), &ends[0]["verdict"]), (1, &json!("violation")));
    let heard = json!(stage.calls().into_iter().map(|call| call.body).collect::<Vec<_>>()).to_string();
    assert!(heard.contains("secret-file") && !heard.contains("Which blue"), "it hears no words: {heard}");

    // Bob asks in vain, and Ada opens it again.
    let offer = json!({ "coreId": ada.id, "projectId": bob.project, "remote": ada.place(), "requestId": "in vain" });
    bob.core().ask::<AsItIs<Offer>>(offer).await;
    bob.finds(|one| one["shared"]["state"] == "declined").await;
    ada.open(&bob, false).await;
    bob.until(|state| state["contacts"][0]["offers"] != json!([])).await;
    ada.starts_anew().await;
    let id = agree((bob.place(), &mut bob), (ada.place(), &mut ada), "again").await;

    // Her Operator cuts all that Bob has here, and with it both doubts are settled.
    let mut ada = Side::over(ada).await;
    let told = ada.settles(&["contacts cut Bob It tries too much"]).await;
    assert!(told.contains("cut: 0 relation(s) ended, 1 project(s) closed"), "{told}");
    let state = ada.state().await;
    let flags = state["flags"].as_array().unwrap();
    assert!(flags.len() == 2 && flags.iter().all(|flag| flag["status"] == "cut"), "{state}");
    bob.finds(|one| one["shared"]["id"] == id && one["shared"]["state"] == "revoked").await;
}
