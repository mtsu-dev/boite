//! A command that an agent wants run as root, which BoiteOS holds until its person answers.

use crate::{
    commands::boite,
    core::{Core, Folder, PATIENCE},
    devices::paired_as,
    plugins::{answerer, as_plugin, bun},
};
use api::{
    ThreadId,
    messages::{Decision, Role},
    permissions::{Answer, AnswerParams, List, Permission, Requested, Resolved},
    threads::{AboutParams, Archive},
};
use client::Client;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    time::timeout,
};

/// The part of the system that holds them.
struct System(BufReader<UnixStream>);

impl System {
    async fn meets(listener: &UnixListener) -> Self {
        loop {
            let mut system = Self(BufReader::new(listener.accept().await.unwrap().0));
            let asked = system.hears().await;
            // The core asks for the screens as well, on a line of their own.
            if asked["op"] == "screen" {
                system.says(json!({ "error": "unknown op" })).await;
                continue;
            }
            assert_eq!(asked, json!({ "op": "root", "root": { "do": "watch" } }));
            system.says(json!({ "watching": { "held": 0 } })).await;
            return system;
        }
    }

    async fn hears(&mut self) -> Value {
        let mut line = String::new();
        timeout(PATIENCE, self.0.read_line(&mut line)).await.expect("the core says something").unwrap();
        serde_json::from_str(&line).unwrap()
    }

    async fn says(&mut self, line: Value) {
        self.0.get_mut().write_all(format!("{line}\n").as_bytes()).await.unwrap();
    }

    async fn asks(&mut self, id: &str, thread: ThreadId, cwd: &str) {
        let argv = ["systemctl", "restart", "my unit"];
        let ask = json!({ "id": id, "boite_thread": thread, "thread": "boite-7", "argv": argv, "cwd": cwd,
            "cwd_shared": cwd != "/etc", "timeout_secs": 120, "at": 1 });
        self.says(json!({ "ask": ask })).await;
    }

    /// The same, and the card it makes.
    async fn asks_in(&mut self, core: &mut Core, id: &str, thread: ThreadId, cwd: &str) -> Permission {
        self.asks(id, thread, cwd).await;
        core.hear::<Requested>(|_| true).await.0
    }
}

fn once(asked: &Permission, decision: Decision) -> AnswerParams {
    AnswerParams { request_id: asked.id, decision, always: false, scope: None }
}

async fn waiting(core: &mut Core, thread: ThreadId) -> Vec<api::RequestId> {
    core.call::<List>(AboutParams { thread_id: Some(thread) }).await.iter().map(|asked| asked.id).collect()
}

#[tokio::test]
async fn a_command_waits_for_its_person_whatever_the_mode() {
    let folder = Folder::new();
    let socket = folder.path().join("agents.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    // A core that is in a box itself puts its agents in none.
    let env =
        [("BOITEOS_AGENTS_SOCKET", &*socket.to_string_lossy()), ("BOITE_ROOT_REQUESTS", "1"), ("BOITEOS_THREAD", "x")];
    let env = env.map(|(name, value)| (name, value.to_string())).into_iter().chain([bun(&folder)]);
    let mut core = Core::start_with(&folder, env).await;
    let mut system = System::meets(&listener).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "Hello.").await;

    let first = system.asks_in(&mut core, "r1", thread, "/etc").await;
    assert_eq!((&*first.tool_name, &first.input["command"]), ("RootCommand", &json!("systemctl restart 'my unit'")));
    let always = json!({ "requestId": first.id, "decision": "allow", "always": true });
    let told = core.refused::<Answer>(always).await.message;
    assert_eq!(told, "a root command is allowed once: always is refused for it");
    core.change(thread, json!({ "permissionMode": "bypassPermissions" })).await;
    // It is said again, and another is for a conversation of another core: neither has a card.
    system.asks("r1", thread, "/etc").await;
    system.asks("r2", ThreadId::new(), "/etc").await;
    let second = system.asks_in(&mut core, "r3", thread, "/home/x\u{202e}").await;
    let about = second.description.clone().unwrap();
    assert!(about.starts_with("Another account than root can change that folder"), "{about}");
    assert!(about.contains(r"from $'/home/x\u202e',"), "{about}");
    assert_eq!(waiting(&mut core, thread).await, [first.id, second.id]);
    // A script reads no card: it may only say no.
    let script = |word: &str, asked: &Permission| boite(&folder, &[word, &thread.to_string(), &asked.id.to_string()]);
    let told = script("allow", &first).unwrap_err();
    assert!(told.contains("a script does not allow a root command"), "{told}");
    assert_eq!(waiting(&mut core, thread).await, [first.id, second.id]);
    let third = system.asks_in(&mut core, "r8", thread, "/etc").await;
    script("deny", &third).unwrap();
    assert_eq!(system.hears().await, json!({ "answer": { "id": "r8", "allow": false } }));
    // Nor does a plugin, though it answers in place of its person. One of the first schema has their token, and one
    // can be given that of a device.
    let (plugin, _events) = answerer(&folder, &core).await;
    let (older, _heard) = as_plugin(&core, &core.token).await.unwrap();
    let (far, _told) = paired_as(&core, "plugin").await;
    for plugin in [&plugin, &older, &far] {
        let told = plugin.call::<Answer>(&once(&first, Decision::Allow)).await.unwrap_err().message;
        assert!(told.contains("a plugin does not allow a root command"), "{told}");
    }
    assert_eq!(waiting(&mut core, thread).await, [first.id, second.id]);
    let fourth = system.asks_in(&mut core, "r9", thread, "/etc").await;
    plugin.call::<Answer>(&once(&fourth, Decision::Deny)).await.unwrap();
    assert_eq!(system.hears().await, json!({ "answer": { "id": "r9", "allow": false } }));
    // Its person does, on a phone and in the app of this machine.
    let (phone, _seen) = paired_as(&core, "pwa").await;
    let (desktop, _, _shown) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
    let fifth = system.asks_in(&mut core, "r10", thread, "/etc").await;
    let answers = [
        (&phone, &first, "r1", Decision::Allow),
        (&desktop, &fifth, "r10", Decision::Allow),
        (&desktop, &second, "r3", Decision::Deny),
    ];
    for (person, asked, id, decision) in answers {
        person.call::<Answer>(&once(asked, decision)).await.unwrap();
        let allow = decision == Decision::Allow;
        assert_eq!(system.hears().await, json!({ "answer": { "id": id, "allow": allow } }));
    }

    // The system lets one go, then goes away itself. Nobody allowed either.
    let late = system.asks_in(&mut core, "r4", thread, "/etc").await;
    system.says(json!({ "settled": { "id": "r4", "outcome": "expired" } })).await;
    assert_eq!(core.hear::<Resolved>(|it| it.request_id == late.id).await.decision, Decision::Deny);
    let lost = system.asks_in(&mut core, "r5", thread, "/etc").await;
    drop(system);
    assert_eq!(core.hear::<Resolved>(|it| it.request_id == lost.id).await.decision, Decision::Deny);
    let mut system = System::meets(&listener).await;
    assert!(waiting(&mut core, thread).await.is_empty());

    // Its card goes with the answer that it is in.
    let cut = system.asks_in(&mut core, "r6", thread, "/etc").await;
    let prompt = core.said_by(Role::User, thread).await[0];
    core.rewind(thread, prompt).await;
    assert_eq!(system.hears().await, json!({ "answer": { "id": "r6", "allow": false } }));
    assert_eq!(core.hear::<Resolved>(|it| it.request_id == cut.id).await.unanswered, Some(true));
    assert!(waiting(&mut core, thread).await.is_empty());

    core.turn(thread, "Hello again.").await;
    core.ask::<Archive>(json!({ "threadId": thread, "archived": true })).await;
    system.asks("r7", thread, "/etc").await;
    assert_eq!(system.hears().await, json!({ "answer": { "id": "r7", "allow": false } }));
    core.stop().await;
}
