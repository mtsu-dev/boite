//! `boite mcp`: Boite itself as a server of an agent.

use super::Agent;
use crate::core::{Core, Folder, PATIENCE};
use api::agent::env as names;
use serde_json::{Value, json};
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

struct Served {
    child: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}

impl Served {
    fn start(core: &Core, thread: &str, token: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_boite"))
            .arg("mcp")
            .envs([(names::URL, core.url.as_str()), (names::THREAD, thread), (names::TOKEN, token)])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { input: child.stdin.take().unwrap(), output, child }
    }

    async fn say(&mut self, message: Value) {
        self.input.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }

    async fn hear(&mut self) -> Value {
        let line = timeout(PATIENCE, self.output.next_line()).await.expect("it answers").unwrap();
        serde_json::from_str(&line.expect("it still runs")).unwrap()
    }

    async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.say(json!({ "jsonrpc": "2.0", "id": method, "method": method, "params": params })).await;
        let mut answer = self.hear().await;
        assert_eq!(answer["id"], method, "{answer}");
        answer["result"].take()
    }

    /// What a tool gives, and whether that is an error.
    async fn run(&mut self, name: &str, given: Value) -> (Value, bool) {
        let mut result = self.ask("tools/call", json!({ "name": name, "arguments": given })).await;
        let text = serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text, result["structuredContent"]);
        (result["structuredContent"]["result"].take(), result["isError"] == true)
    }

    /// Its last words, once there is nothing more to hear.
    async fn end(mut self) -> (Option<i32>, String) {
        drop(self.input);
        let mut errors = String::new();
        self.child.stderr.take().unwrap().read_to_string(&mut errors).await.unwrap();
        (self.child.wait().await.unwrap().code(), errors)
    }
}

#[tokio::test]
async fn an_agent_has_boite_as_a_server() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    let mut boite = Served::start(&core, thread.as_str(), &agent.token);
    let about = boite.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {} })).await;
    assert_eq!((&about["protocolVersion"], &about["serverInfo"]["name"]), (&json!("2025-06-18"), &json!("boite")));
    boite.say(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await;
    assert_eq!(boite.ask("tools/list", json!({})).await["tools"].as_array().unwrap().len(), 25);

    assert_eq!(boite.run("boite_where", json!({})).await.0["threadId"], thread.as_str());
    let (projects, _) = boite.run("boite_projects", json!({ "limit": 1 })).await;
    assert_eq!(projects["items"].as_array().unwrap().len(), 1, "{projects}");
    assert_eq!(boite.run("boite_delegate_wait", json!({ "timeoutMs": 0 })).await.0["state"], "settled");
    let (refused, is_error) = boite.run("boite_where", json!({ "threadId": "other" })).await;
    let why = "Invalid arguments for tool boite_where: threadId is not one of its arguments";
    assert_eq!((refused, is_error), (json!({ "error": why }), true));
    let (_, is_error) = boite.run("boite_delegate_result", json!({ "agentId": "nobody", "turnId": "none" })).await;
    assert!(is_error);

    // It gives up a wait for a subagent that is not done. The subagent goes on.
    let task = json!({ "task": "/ask ready?", "requestId": "spawn-once-1" });
    let (child, is_error) = boite.run("boite_delegate_spawn", task).await;
    assert!(!is_error, "{child}");
    let wait = json!({ "name": "boite_delegate_wait", "arguments": {} });
    boite.say(json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": wait })).await;
    boite.say(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 5 } })).await;
    let (team, _) = boite.run("boite_delegation", json!({})).await;
    assert_ne!(team["agents"][0]["thread"]["status"], "idle", "{team}");
    assert_eq!(boite.end().await, (Some(0), String::new()));
}

#[tokio::test]
async fn only_an_agent_has_it() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let (code, errors) = Served::start(&core, thread.as_str(), &core.token).end().await;
    assert!(code == Some(1) && errors.contains("thread-bound") && !errors.contains(&core.token), "{code:?} {errors}");
}
