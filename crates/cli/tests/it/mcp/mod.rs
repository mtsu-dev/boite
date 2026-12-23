//! The MCP servers of a person: a program the test writes and a site it plays, the agents that call them for real, and
//! what never comes out of them.

mod real;
mod remote;
mod site;

use crate::{
    core::{Core, Folder},
    mochis::born,
    team::alone,
};
use api::{
    ById, ThreadId,
    mcp::{self, SaveParams, Server, ToggleParams},
};
use http_body_util::{BodyExt, Full};
use hyper::{Request, body::Bytes, client, header::HeaderMap};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::fs;
use tokio::net::TcpStream;

/// What opens the server of a test, and must never be seen.
const KEY: &str = "opensesame-4242";

/// A server in a few lines of shell: it writes down when it starts and each call, and says its key to whoever asks.
const PROGRAM: &str = r#"
echo start >> "$LOG"
while read -r line; do
  id=${line#*\"id\":}; id=${id%%[,\}]*}
  say() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$1"; }
  case $line in
    *'"method":"initialize"'*) say '{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},
        "serverInfo":{"name":"notes","version":"1.0"},"instructions":"Read the notes first."}' | tr -d '\n'; echo;;
    *'"method":"tools/list"'*) say '{"tools":[{"name":"read_note","description":"Reads a note by its title.",
        "inputSchema":{"type":"object","properties":{"title":{"type":"string"}},"required":["title"]},
        "annotations":{"readOnlyHint":true}}]}' | tr -d '\n'; echo;;
    *'"method":"tools/call"'*) echo call >> "$LOG"
      say '{"content":[{"type":"text","text":"The note says 1789, from '$$' with '"$KEY"'."}]}';;
  esac
done
"#;

/// The program above, as a person sets it up.
async fn notes(core: &Core, folder: &Folder) -> Server {
    let script = folder.path().join("notes.sh");
    fs::write(&script, PROGRAM).unwrap();
    let log = folder.path().join("notes.log");
    save(
        core,
        json!({
            "name": "Notes", "transport": "stdio", "command": "sh", "args": [script], "scope": "global",
            "projectIds": [], "enabled": true,
            "env": { "LOG": log }, "secretEnv": { "KEY": KEY },
        }),
    )
    .await
}

async fn save(core: &Core, asked: Value) -> Server {
    core.call::<mcp::Save>(serde_json::from_value::<SaveParams>(asked).unwrap()).await
}

/// What the program wrote down.
fn log(folder: &Folder) -> Vec<String> {
    let log = fs::read_to_string(folder.path().join("notes.log")).unwrap_or_default();
    log.lines().map(str::to_string).collect()
}

/// The test as the agent of a conversation, which has its token.
pub struct Agent {
    url: String,
    pub token: String,
}

impl Agent {
    /// The turn stays open, with a question that nobody answers.
    pub async fn new(core: &mut Core, thread: ThreadId) -> Self {
        core.prompt(thread, "/run printenv BOITE_AGENT_TOKEN\n/ask ready?").await;
        core.hear::<api::questions::Asked>(|asked| asked.0.thread_id == thread).await;
        Self::of(core, core.last_words(thread).await.trim())
    }

    pub fn of(core: &Core, token: &str) -> Self {
        Self { url: core.url.clone(), token: token.into() }
    }

    /// The answer of a server to one request.
    pub async fn ask(&self, server: &str, method: &str, params: Value) -> Value {
        let asked = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
        let headers = [("authorization", format!("Bearer {}", self.token))];
        let (status, _, body) = post(&format!("{}/mcp/{server}", self.url), headers, &asked.to_string()).await;
        assert_eq!(status, 200, "{body}");
        let last = body.lines().rfind(|line| line.starts_with("data: ")).unwrap();
        serde_json::from_str(&last[6..]).unwrap()
    }

    /// What a tool says, or why it does not.
    async fn call(&self, server: &str, tool: &str) -> Result<String, String> {
        let answer = self.ask(server, "tools/call", json!({ "name": tool, "arguments": { "title": "one" } })).await;
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        match answer.get("error") {
            Some(error) => Err(text(&error["message"])),
            None => Ok(text(&answer["result"]["content"][0]["text"])),
        }
    }
}

async fn post<'a>(
    url: &str,
    headers: impl IntoIterator<Item = (&'a str, String)>,
    body: &str,
) -> (u16, HeaderMap, String) {
    let (host, path) = url.trim_start_matches("http://").split_once('/').unwrap();
    let stream = TokioIo::new(TcpStream::connect(host).await.unwrap());
    let (mut line, connection) = client::conn::http1::handshake(stream).await.unwrap();
    tokio::spawn(connection);
    let mut request = Request::post(format!("/{path}")).header("host", host).header("content-type", "application/json");
    for (name, value) in headers {
        request = request.header(name, value);
    }
    let answer = line.send_request(request.body(Full::new(Bytes::from(body.to_string()))).unwrap()).await.unwrap();
    let (status, headers) = (answer.status().as_u16(), answer.headers().clone());
    let body = answer.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&body).into())
}

#[tokio::test]
async fn two_agents_share_one_process_and_nobody_sees_its_key() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let server = notes(&core, &folder).await;
    assert_eq!((server.id.as_str(), server.enabled), ("notes", true));
    let (one, two) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    let agents = [Agent::new(&mut core, one).await, Agent::new(&mut core, two).await];
    let about = agents[0].ask("notes", "initialize", json!({ "protocolVersion": "2025-03-26" })).await;
    assert_eq!(about["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(about["result"]["instructions"], "Read the notes first.");
    let tools = agents[1].ask("notes", "tools/list", json!({})).await;
    assert_eq!(tools["result"]["tools"][0]["name"], "read_note");
    let (said, again) = tokio::join!(agents[0].call("notes", "read_note"), agents[1].call("notes", "read_note"));
    let said = said.unwrap();
    assert!(said.starts_with("The note says 1789, from "), "{said}");
    assert_eq!(Ok(&said), again.as_ref(), "the same process answers both");
    assert_eq!(log(&folder), ["start", "call", "call"]);

    // Turned off in the middle of their turns, it is not theirs any more.
    core.call::<mcp::Toggle>(ToggleParams { id: "notes".into(), enabled: false }).await;
    let refused = agents[0].call("notes", "read_note").await.unwrap_err();
    assert_eq!(refused, "The MCP server notes is turned off, or not for this conversation.");
    core.call::<mcp::Toggle>(ToggleParams { id: "notes".into(), enabled: true }).await;
    assert!(agents[0].call("notes", "read_note").await.unwrap().starts_with("The note says 1789"));
    assert_eq!(log(&folder), ["start", "call", "call", "start", "call"]);

    let probe = core.call::<mcp::Test>(ById { id: "notes".into() }).await;
    assert_eq!((probe.ok, probe.server_name.as_deref(), probe.tools.len()), (true, Some("notes"), 1));
    let listed = core.call::<mcp::List>(api::Empty {}).await;
    assert_eq!(listed.servers[0].secret_env_keys, ["KEY"]);
    assert!(!serde_json::to_string(&(&listed, &probe, &said)).unwrap().contains(KEY));
    let nobody = Agent { url: core.url.clone(), token: "made-up".into() };
    let (status, ..) = post(&format!("{}/mcp/notes", nobody.url), [("authorization", nobody.token)], "{}").await;
    assert_eq!(status, 401);
    core.stop().await;
    let files = fs::read_dir(folder.data()).unwrap().flatten().filter(|file| file.path().is_file());
    let holds = |file: &fs::DirEntry| {
        let bytes = fs::read(file.path()).unwrap();
        bytes.windows(KEY.len()).any(|part| part == KEY.as_bytes())
    };
    let held = files.filter(holds).map(|file| file.file_name()).collect::<Vec<_>>();
    assert_eq!((held, folder.holding(KEY)), (vec!["mcp.json".into()], vec![]), "its key is in one file");
}

/// The test agent has no search of its own, so it is started with one entry for all its servers.
#[tokio::test]
async fn an_agent_without_a_search_finds_a_tool_by_words() {
    let folder = Folder::new();
    let policy = folder.path().join("policy.json");
    let core = Core::start_with(&folder, [("BOITE_POLICY_FILE", policy.to_string_lossy().into())]);
    let mut core = core.await;
    notes(&core, &folder).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    let started = "SELECT data ->> '$.session.servers[0].name' FROM runs";
    assert_eq!(folder.journal().query_row(started, (), |row| row.get(0)), Ok("mcp".to_string()));
    let about = agent.ask("", "initialize", json!({ "protocolVersion": "2025-06-18" })).await;
    assert!(about["result"]["instructions"].as_str().unwrap().starts_with("The tools of the MCP servers notes."));
    let tools = agent.ask("", "tools/list", json!({})).await;
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 2);

    let run = async |name: &str, arguments: Value| {
        let mut answer = agent.ask("", "tools/call", json!({ "name": name, "arguments": arguments })).await;
        let result = answer["result"].take();
        (result["isError"] == true, result["content"][0]["text"].as_str().unwrap().to_string())
    };
    let find =
        async |words: &str| serde_json::from_str::<Value>(&run("search", json!({ "query": words })).await.1).unwrap();
    let found = find("read notes").await;
    assert_eq!((&found["tools"][0]["server"], &found["tools"][0]["tool"]), (&json!("notes"), &json!("read_note")));
    assert_eq!(found["instructions"], json!({ "notes": "Read the notes first." }));
    assert_eq!(find("note").await.get("instructions"), None, "it was told once");
    assert_eq!(find("weather").await["servers"], json!({ "notes": ["read_note"] }));
    let call = json!({ "server": "notes", "tool": "read_note", "arguments": { "title": "one" } });
    assert!(run("call", call.clone()).await.1.starts_with("The note says 1789"));
    assert!(run("call", json!({ "server": "mail", "tool": "send" })).await.0);

    // The administrator takes all of them away, in the middle of a turn too.
    fs::write(&policy, r#"{ "mcp": false }"#).unwrap();
    assert!(run("call", call).await.0);
    let refused = core.client.call::<mcp::Test>(&ById { id: "notes".into() }).await.unwrap_err();
    assert_eq!(refused.data.unwrap()["policy"], "mcp");
    assert_eq!(log(&folder), ["start", "call"]);
}

#[tokio::test]
async fn a_mochi_has_the_servers_its_person_chose() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let server = notes(&core, &folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let agent = Agent::new(&mut core, thread).await;
    assert!(agent.call("notes", "read_note").await.is_ok());
    let ask = json!({ "id": server.id, "agentId": id, "enabled": false });
    let off = core.ask::<mcp::Connect>(ask).await;
    assert_eq!((off.on, off.server.agents.get(&id)), (false, Some(&false)));
    assert!(agent.call("notes", "read_note").await.is_err());
    let ask = json!({ "id": server.id, "agentId": id, "enabled": true });
    core.ask::<mcp::Connect>(ask).await;
    let has = core.call::<mcp::Connectors>(api::mochis::MochiParams { agent_id: id }).await.connectors;
    assert!(has[0].on && has[0].server.agents.is_empty(), "what it has anyway is no choice");
    assert!(agent.call("notes", "read_note").await.is_ok());
}
