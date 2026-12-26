//! What goes the other way: a server asks its agent, tells it something, and hears that nobody waits any more.

use super::{Agent, save};
use crate::core::{Core, Folder, soon};
use api::mcp;
use http_body_util::{BodyExt, Full};
use hyper::{
    Request,
    body::{Bytes, Incoming},
    client,
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::fs;
use tokio::net::TcpStream;

/// A server that asks before it answers, and one of its tools never does. It writes down all it hears.
const PROGRAM: &str = r#"
while read -r line; do
  echo "$line" >> "$LOG"
  id=${line#*\"id\":}; id=${id%%[,\}]*}
  say() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$1"; }
  case $line in
    *'"method":"initialize"'*) say '{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}';;
    *'"method":"tools/list"'*) say '{"tools":[]}';;
    *'"name":"hang"'*) echo '{"jsonrpc":"2.0","method":"notifications/message","params":{"data":"begun"}}';;
    *'"method":"tools/call"'*)
      call=$id
      echo '{"jsonrpc":"2.0","id":"q1","method":"sampling/createMessage","params":{"maxTokens":9}}'
      while read -r answer; do
        echo "$answer" >> "$LOG"
        id=${answer#*\"id\":}; id=${id%%[,\}]*}
        # Its tools are asked for as well, in any order.
        case $answer in *'"method":"tools/list"'*) say '{"tools":[]}';; *) break;; esac
      done
      id=$call
      case $answer in
        *'"id":"q1"'*blue*) say '{"content":[{"type":"text","text":"It said blue."}]}';;
        *) say '{"content":[{"type":"text","text":"It said nothing."}]}';;
      esac;;
  esac
done
"#;

/// A server that is ready once a file is there.
const SLOW: &str = r#"
echo "${CORE_KEY-none} ${BOITE_AGENT_TOKEN-none} ${NO_PROXY-none}" >> "$LOG"
while read -r line; do
  echo "$line" >> "$LOG"
  while [ ! -e "$GO" ]; do sleep 0.02; done
  id=${line#*\"id\":}; id=${id%%[,\}]*}
  say() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$1"; }
  case $line in
    *'"method":"initialize"'*) say '{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}';;
    *'"method":"tools/list"'*) say '{"tools":[]}';;
    *'"method":"tools/call"'*) say '{"content":[{"type":"text","text":"Done."}]}';;
  esac
done
"#;

/// A server that has prompts for as long as a file is there.
const LESS: &str = r#"
[ -e "$PROMPTS" ] && more=',"prompts":{}' || more=
while read -r line; do
  id=${line#*\"id\":}; id=${id%%[,\}]*}
  say() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$1"; }
  case $line in
    *'"method":"initialize"'*) say '{"protocolVersion":"2025-06-18","capabilities":{"tools":{}'"$more"'}}';;
    *'"method":"tools/list"'*) say '{"tools":[]}';;
    *'"method":"prompts/list"'*) say '{"prompts":[{"name":"report"}]}';;
    *'"method":"tools/call"'*) say '{"content":[]}';;
  esac
done
"#;

/// The stream of an answer, message by message.
struct Stream {
    body: Incoming,
    read: String,
}

impl Stream {
    async fn open(agent: &Agent, server: &str, method: &str, said: &Value) -> Self {
        let host = agent.url.trim_start_matches("http://");
        let stream = TokioIo::new(TcpStream::connect(host).await.unwrap());
        let (mut line, connection) = client::conn::http1::handshake(stream).await.unwrap();
        host::task::spawn(connection);
        let mut request = Request::builder().method(method).uri(format!("/mcp/{server}")).header("host", host);
        for (name, value) in agent.headers(server) {
            request = request.header(name, value);
        }
        let body = if said.is_null() { String::new() } else { said.to_string() };
        let answer = line.send_request(request.body(Full::new(Bytes::from(body))).unwrap()).await.unwrap();
        assert!(answer.status().is_success(), "{}", answer.status());
        Self { body: answer.into_body(), read: String::new() }
    }

    /// `None` once it ends.
    async fn next(&mut self) -> Option<Value> {
        loop {
            if let Some((event, rest)) = self.read.split_once("\n\n") {
                let data = event.lines().find_map(|line| line.strip_prefix("data: ")).map(str::to_string);
                self.read = rest.into();
                match data {
                    Some(data) => return Some(serde_json::from_str(&data).unwrap()),
                    None => continue,
                }
            }
            let frame = self.body.frame().await?.unwrap();
            self.read += &String::from_utf8_lossy(frame.data_ref().unwrap());
        }
    }
}

async fn asker(core: &Core, folder: &Folder) {
    let (script, log) = (folder.path().join("asker.sh"), folder.path().join("asker.log"));
    fs::write(&script, PROGRAM).unwrap();
    let asked = json!({ "name": "Asker", "transport": "stdio", "command": "sh", "args": [script], "scope": "global",
        "projectIds": [], "enabled": true, "env": { "LOG": log } });
    save(core, asked).await;
}

fn call(id: u32, tool: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": {} } })
}

#[tokio::test]
async fn what_a_server_asks_reaches_its_agent() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    asker(&core, &folder).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": { "sampling": {} } });
    agent.ask("asker", "initialize", hello).await;
    let heard = || fs::read_to_string(folder.path().join("asker.log")).unwrap();
    assert!(heard().contains(r#""capabilities":{"sampling":{}}"#), "it knows what this agent is able to: {}", heard());

    // While the agent waits for the answer to its call, it is asked there.
    let mut answer = Stream::open(&agent, "asker", "POST", &call(1, "ask")).await;
    let asked = answer.next().await.unwrap();
    assert_eq!((&asked["method"], &asked["params"]["maxTokens"]), (&json!("sampling/createMessage"), &json!(9)));
    let blue = |id: &Value| json!({ "jsonrpc": "2.0", "id": id, "result": { "content": { "text": "blue" } } });
    Stream::open(&agent, "asker", "POST", &blue(&asked["id"])).await;
    let said = answer.next().await.unwrap();
    assert_eq!((&said["id"], &said["result"]["content"][0]["text"]), (&json!(1), &json!("It said blue.")));
    assert_eq!(answer.next().await, None);

    // It asks for the tools again, and gives nothing with that: a server may drop a request with a null there.
    let again = json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" });
    let said = Stream::open(&agent, "asker", "POST", &again).await.next().await.unwrap();
    assert_eq!(said["result"]["tools"], json!([]));
    assert!(heard().contains(r#""method":"tools/list"}"#), "{}", heard());

    // One that listens is asked where it does.
    let mut listens = Stream::open(&agent, "asker", "GET", &Value::Null).await;
    let mut answer = Stream::open(&agent, "asker", "POST", &call(2, "ask")).await;
    let asked = listens.next().await.unwrap();
    Stream::open(&agent, "asker", "POST", &blue(&asked["id"])).await;
    assert_eq!(answer.next().await.unwrap()["result"]["content"][0]["text"], "It said blue.");

    // It gives up a call: the server hears of it, and there is no answer.
    let mut answer = Stream::open(&agent, "asker", "POST", &call(3, "hang")).await;
    assert_eq!(listens.next().await.unwrap()["params"]["data"], "begun");
    let gives_up = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 3 } });
    Stream::open(&agent, "asker", "POST", &gives_up).await;
    assert_eq!(answer.next().await, None);
    soon("the server hears that nobody waits", async || heard().contains("notifications/cancelled")).await;

    // The server is changed: its sessions end, and the agent begins another one.
    core.call::<mcp::Toggle>(mcp::ToggleParams { id: "asker".into(), enabled: false }).await;
    assert_eq!(listens.next().await, None);
    core.call::<mcp::Toggle>(mcp::ToggleParams { id: "asker".into(), enabled: true }).await;
    assert_eq!(agent.ask("asker", "ping", json!({})).await["error"]["message"], "unknown or ended MCP session");
}

/// It would do what nobody wants any more.
#[tokio::test]
async fn a_call_given_up_while_its_server_starts_never_reaches_it() {
    let folder = Folder::new();
    let env = [("CORE_KEY", "its-own".to_string()), ("NO_PROXY", "localhost".into())];
    let mut core = Core::start_with(&folder, env).await;
    let [script, log, go] = ["slow.sh", "slow.log", "go"].map(|name| folder.path().join(name));
    fs::write(&script, SLOW).unwrap();
    let asked = json!({ "name": "Slow", "transport": "stdio", "command": "sh", "args": [script], "scope": "global",
        "projectIds": [], "enabled": true, "env": { "LOG": log, "GO": go } });
    save(&core, asked).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    agent.ask("", "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {} })).await;
    let call = |id: u32| {
        let arguments = json!({ "server": "slow", "tool": "look", "arguments": { "call": id } });
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "call", "arguments": arguments } })
    };
    let heard = || fs::read_to_string(&log).unwrap_or_default();
    let mut answer = Stream::open(&agent, "", "POST", &call(1)).await;
    soon("it starts", async || heard().contains("initialize")).await;
    let gives_up = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 } });
    Stream::open(&agent, "", "POST", &gives_up).await;
    assert_eq!(answer.next().await, None);
    assert_eq!(heard().lines().next(), Some("none none localhost"), "what a program needs of the core, and no more");
    fs::write(&go, "").unwrap();
    let mut answer = Stream::open(&agent, "", "POST", &call(2)).await;
    assert_eq!(answer.next().await.unwrap()["result"]["content"][0]["text"], "Done.");
    assert!(heard().contains(r#""call":2"#) && !heard().contains(r#""call":1"#), "{}", heard());
}

/// The next version of a server may do less than the one before.
#[tokio::test]
async fn what_a_server_lists_no_more_is_forgotten() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let [script, prompts] = ["less.sh", "prompts"].map(|name| folder.path().join(name));
    fs::write(&script, LESS).unwrap();
    fs::write(&prompts, "").unwrap();
    let asked = json!({ "name": "Less", "transport": "stdio", "command": "sh", "args": [script], "scope": "global",
        "projectIds": [], "enabled": true, "env": { "PROMPTS": prompts } });
    save(&core, asked).await;
    let known = "SELECT group_concat(key) FROM (SELECT key FROM documents, json_each(data, '$.lists')
                 WHERE documents.id = 'mcp/less' ORDER BY key)";
    let known = || folder.journal().query_row(known, (), |row| row.get::<_, Option<String>>(0)).unwrap();
    for lists in ["prompts/list,tools/list", "tools/list"] {
        let thread = core.thread(&folder).await.id;
        Agent::new(&mut core, thread).await.call("less", "look").await.unwrap();
        soon(&format!("its lists are {lists}"), async || known().as_deref() == Some(lists)).await;
        let _ = fs::remove_file(&prompts);
    }
}

/// The agent goes on in its session with the next core, which never saw it.
#[tokio::test]
async fn a_session_outlives_its_core() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    asker(&core, &folder).await;
    let thread = core.thread(&folder).await.id;
    let mut agent = Agent::new(&mut core, thread).await;
    agent.ask("asker", "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {} })).await;
    let session = agent.headers("asker");
    core.crash().await;
    let core = Core::start(&folder).await;
    agent.url = core.url.clone();
    let answer = agent.ask("asker", "tools/list", json!({})).await;
    assert_eq!((&answer["result"]["tools"], agent.headers("asker")), (&json!([]), session), "{answer}");
    let mut answer = Stream::open(&agent, "asker", "POST", &call(2, "ask")).await;
    assert_eq!(answer.next().await.unwrap()["method"], "sampling/createMessage");
}
