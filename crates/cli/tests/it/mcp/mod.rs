//! The MCP servers of a person: a program the test writes and a site it plays, the agents that call them for real, and
//! what never comes out of them.

use crate::{
    acp,
    claude::{self, Scene},
    codex,
    core::{Core, Folder},
    mochis::{born, until},
    stage::{Say, Stage},
    team::alone,
    workspace::{ask, refused},
};
use api::{
    ThreadId,
    mcp::{self, Failure, SaveParams, Server, ServerParams, SignInState, ToggleParams},
    remote, settings, threads,
    turns::TurnStatus,
};
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response, body::Bytes, body::Incoming, client, header::HeaderMap, server::conn::http1, service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    fs,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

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
struct Agent {
    url: String,
    token: String,
}

impl Agent {
    /// The turn stays open, with a question that nobody answers.
    async fn new(core: &mut Core, thread: ThreadId) -> Self {
        core.prompt(thread, "/run printenv BOITE_AGENT_TOKEN\n/ask ready?").await;
        core.hear::<api::questions::Asked>(|asked| asked.0.thread_id == thread).await;
        Self { url: core.url.clone(), token: core.last_words(thread).await.trim().into() }
    }

    /// The answer of a server to one request.
    async fn ask(&self, server: &str, method: &str, params: Value) -> Value {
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

/// What a site was asked.
#[derive(Clone, Debug)]
struct Asked {
    /// The host the caller had in mind, and the path there.
    what: String,
    headers: HeaderMap,
    body: String,
}

impl Asked {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |value| value.to_str().unwrap())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_default()
    }
}

/// An answer: its status, a header, and its body.
type Said = (u16, (&'static str, String), String);

/// Every site of the internet, played by one function of the test.
struct Site {
    address: String,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Site {
    async fn open(answer: impl Fn(&Asked) -> Said + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let site = Self { address: listener.local_addr().unwrap().to_string(), asked: Arc::default() };
        let (answer, all) = (Arc::new(answer), site.asked.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (answer, all) = (answer.clone(), all.clone());
                let service = service_fn(move |request: Request<Incoming>| {
                    let (answer, all) = (answer.clone(), all.clone());
                    async move {
                        let headers = request.headers().clone();
                        let host = headers.get("host").map_or("", |host| host.to_str().unwrap());
                        let what = format!("{} {host}{}", request.method(), request.uri());
                        let body = request.into_body().collect().await.unwrap().to_bytes();
                        let asked = Asked { what, headers, body: String::from_utf8_lossy(&body).into() };
                        let (status, (name, value), body) = answer(&asked);
                        all.lock().unwrap().push(asked);
                        let answer = Response::builder().status(status).header(name, value);
                        Ok::<_, Infallible>(answer.body(Full::new(Bytes::from(body))).unwrap())
                    }
                });
                tokio::spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
            }
        });
        site
    }

    /// What was asked so far with these words in its address or its body.
    fn asked(&self, words: &str) -> Vec<Asked> {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|asked| asked.what.contains(words) || asked.body.contains(words)).cloned().collect()
    }
}

/// The result of a request, as a site gives it.
fn result(asked: &Asked, result: Value) -> Said {
    let said = json!({ "jsonrpc": "2.0", "id": asked.json()["id"], "result": result });
    (200, ("content-type", "application/json".into()), said.to_string())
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

    let probe = core.call::<mcp::Test>(ServerParams { id: "notes".into() }).await;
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

#[tokio::test]
async fn a_site_is_opened_with_its_key_and_again_when_it_forgets() {
    let site = Site::open(|asked| {
        let (request, session) = (asked.json(), asked.header("mcp-session-id"));
        if asked.header("authorization") != format!("Bearer {KEY}") {
            return (403, ("x-none", String::new()), String::new());
        }
        match request["method"].as_str().unwrap_or_default() {
            "initialize" => {
                let about = json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} },
                    "serverInfo": { "name": "issues", "version": "2" } });
                let (status, _, body) = result(asked, about);
                (status, ("mcp-session-id", asked.header("x-session").to_string() + "s1"), body)
            }
            // The first session ends after its first call.
            "tools/call" if session == "s1" => {
                let words = json!({ "content": [{ "type": "text", "text": format!("Seen with {KEY}.") }] });
                let (.., body) = result(asked, words);
                let news = json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": {} });
                (200, ("content-type", "text/event-stream".into()), format!("data: {news}\n\ndata: {body}\n\n"))
            }
            "tools/list" => result(asked, json!({ "tools": [] })),
            _ => (202, ("x-none", String::new()), String::new()),
        }
    })
    .await;
    let folder = Folder::new();
    let mut core = Core::start_with(&folder, [("BOITE_WEB", site.address.clone())]).await;
    let asked = |key: &str| {
        json!({ "name": "Issues", "transport": "http", "url": "https://issues.example/mcp", "scope": "global",
            "projectIds": [], "enabled": true, "secretHeaders": { "Authorization": format!("Bearer {key}") } })
    };
    save(&core, asked("not-this-one")).await;
    let probe = core.call::<mcp::Test>(ServerParams { id: "issues".into() }).await;
    assert_eq!((probe.ok, probe.failure, probe.status), (false, Some(Failure::HttpStatus), Some(403)));
    let mut right = asked(KEY);
    right["id"] = "issues".into();
    save(&core, right).await;
    let probe = core.call::<mcp::Test>(ServerParams { id: "issues".into() }).await;
    assert_eq!((probe.ok, probe.server_name.as_deref()), (true, Some("issues")));

    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    let said = agent.call("issues", "look").await.unwrap();
    assert!(said.starts_with("Seen with ") && !said.contains(KEY), "{said}");
    assert_eq!(site.asked("tools/call")[0].what, "POST issues.example/mcp");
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
    let refused = core.client.call::<mcp::Test>(&ServerParams { id: "notes".into() }).await.unwrap_err();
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
    let off = core.call::<mcp::Connect>(serde_json::from_value(ask).unwrap()).await;
    assert_eq!((off.on, off.server.agents.get(&id)), (false, Some(&false)));
    assert!(agent.call("notes", "read_note").await.is_err());
    let ask = json!({ "id": server.id, "agentId": id, "enabled": true });
    core.call::<mcp::Connect>(serde_json::from_value(ask).unwrap()).await;
    let has = core.call::<mcp::Connectors>(mcp::ConnectorsParams { agent_id: id }).await.connectors;
    assert!(has[0].on && has[0].server.agents.is_empty(), "what it has anyway is no choice");
    assert!(agent.call("notes", "read_note").await.is_ok());
}

/// A server where one signs in, at any host: `old.example` does not register its clients by itself.
fn guarded(asked: &Asked, good: &Mutex<String>) -> Said {
    let host = asked.header("host");
    let json = |status, body: Value| (status, ("content-type", "application/json".into()), body.to_string());
    let form = |field: &str| asked.body.split('&').any(|part| part == field);
    match asked.what.split_once(host).unwrap().1 {
        "/about" => json(
            200,
            json!({ "resource": format!("https://{host}/mcp"), "scopes_supported": ["read"],
            "authorization_servers": [format!("https://{host}")] }),
        ),
        "/.well-known/oauth-authorization-server" => {
            let at = |path: &str| format!("https://{host}/{path}");
            let mut desk = json!({ "issuer": format!("https://{host}"), "authorization_endpoint": at("in"),
                "token_endpoint": at("token"), "code_challenge_methods_supported": ["S256"],
                "authorization_response_iss_parameter_supported": true });
            if host != "old.example" {
                desk["registration_endpoint"] = at("register").into();
            }
            json(200, desk)
        }
        "/register" => json(201, json!({ "client_id": "boite-1", "token_endpoint_auth_method": "none" })),
        "/token" if form("grant_type=authorization_code") => {
            // It ends too soon to be used.
            json(200, json!({ "access_token": "access-zero", "refresh_token": "renew-zero", "expires_in": 30 }))
        }
        "/token" => {
            let mut good = good.lock().unwrap();
            if *good == "access-gone" {
                return json(400, json!({ "error": "invalid_grant" }));
            }
            *good = if *good == "access-one" { "access-two" } else { "access-one" }.into();
            json(200, json!({ "access_token": *good, "expires_in": 3600 }))
        }
        "/mcp" if asked.header("authorization") != format!("Bearer {}", good.lock().unwrap()) => {
            let about = format!("Bearer resource_metadata=\"https://{host}/about\", scope=\"read write\"");
            (401, ("www-authenticate", about), String::new())
        }
        "/mcp" if asked.json()["method"] == "initialize" => {
            let about = json!({ "protocolVersion": "2025-11-25", "capabilities": { "tools": {} } });
            result(asked, about)
        }
        "/mcp" if asked.json()["method"] == "tools/call" => {
            result(asked, json!({ "content": [{ "type": "text", "text": asked.header("authorization") }] }))
        }
        _ => json(202, Value::Null),
    }
}

#[tokio::test]
async fn a_person_signs_in_and_the_token_is_renewed_once_for_all() {
    let good = Arc::new(Mutex::new(String::new()));
    let takes = good.clone();
    let site = Site::open(move |asked| guarded(asked, &takes)).await;
    let folder = Folder::new();
    let mut core = Core::start_with(&folder, [("BOITE_WEB", site.address.clone())]).await;
    let asked = |name: &str| {
        json!({ "name": name, "transport": "http", "url": format!("https://{name}.example/mcp"), "scope": "global",
            "projectIds": [], "enabled": true, "oauth": {} })
    };
    save(&core, asked("mail")).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::new(&mut core, thread).await;
    assert!(agent.call("mail", "look").await.unwrap_err().contains("not for this conversation"), "not signed in yet");

    let start = |id: &str, client| mcp::StartParams { id: id.into(), client };
    let open = core.call::<mcp::Start>(start("mail", None)).await;
    let page = open.url.unwrap();
    assert!(page.starts_with("https://mail.example/in?response_type=code&client_id=boite-1&"), "{page}");
    assert!(page.contains("&scope=read%20write") && page.contains("&code_challenge_method=S256&"), "{page}");
    let state = page.split_once("&state=").unwrap().1.split('&').next().unwrap();
    let back = |state: &str| {
        format!("{}?code=c&state={state}&iss=https%3A%2F%2Fmail.example", open.redirect_uri.as_deref().unwrap())
    };
    assert_eq!(get(&back("made-up")).await, 404);
    assert_eq!(get(&back(state)).await, 200);
    assert_eq!(get(&back(state)).await, 404, "a code is good once");
    let verifier = &site.asked("grant_type=authorization_code")[0].body;
    assert!(verifier.contains("code_verifier=") && verifier.contains("resource=https%3A%2F%2Fmail.example%2Fmcp"));

    // What it was given ends in half a minute. Both calls find it so.
    let (one, two) = tokio::join!(agent.call("mail", "look"), agent.call("mail", "look"));
    for said in [one.unwrap(), two.unwrap()] {
        assert!(said.starts_with("Bearer ") && !said.contains("access-one"), "{said}");
    }
    let renewals = |token: &str| site.asked(&format!("refresh_token={token}")).len();
    assert_eq!(renewals("renew-zero"), 1);
    // The server takes it no more, whatever it said about its end.
    *good.lock().unwrap() = "another".into();
    assert!(agent.call("mail", "look").await.is_ok());
    assert_eq!(renewals("renew-zero"), 2, "a token that renews is kept until there is another");
    *good.lock().unwrap() = "access-gone".into();
    assert!(agent.call("mail", "look").await.unwrap_err().starts_with("Nobody is signed in there any more"));
    let standing = core.call::<mcp::Standing>(ServerParams { id: "mail".into() }).await;
    assert_eq!(standing.state, SignInState::Reconnect);
    let runs = "SELECT count(*) FROM documents WHERE data LIKE '%access-%' OR data LIKE '%renew-zero%'";
    assert_eq!(folder.journal().query_row(runs, (), |row| row.get(0)), Ok(0));

    // Another one wants a client that the person made, and the page ends on another device.
    save(&core, asked("old")).await;
    let needs = core.call::<mcp::Start>(start("old", None)).await;
    assert_eq!((needs.needs_client, needs.state), (Some(true), SignInState::Disconnected));
    let own = mcp::Client { id: "mine".into(), secret: Some("hush-hush-1234".into()) };
    let page = core.call::<mcp::Start>(start("old", Some(own))).await.url.unwrap();
    let state = page.split_once("&state=").unwrap().1.split('&').next().unwrap();
    let callback = |issuer: &str| format!("http://127.0.0.1:1/callback?code=c&state={state}&iss=https://{issuer}");
    let params = mcp::CompleteParams { id: "old".into(), callback: callback("old.example") };
    let standing = core.call::<mcp::Complete>(params).await;
    assert_eq!(standing.state, SignInState::Connected, "{:?}", standing.error);
    assert!(site.asked("old.example/token")[0].header("authorization").starts_with("Basic "));
    let left = core.call::<mcp::Disconnect>(ServerParams { id: "old".into() }).await;
    assert_eq!(left.state, SignInState::Disconnected);
}

/// The status of a page that a browser opens.
async fn get(url: &str) -> u16 {
    let (host, path) = url.trim_start_matches("http://").split_once('/').unwrap();
    let mut stream = TcpStream::connect(host).await.unwrap();
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer[9..12].parse().unwrap()
}

/// An agent of somebody else, which has the address and the token of an access.
struct Outsider {
    url: String,
    token: String,
}

impl Outsider {
    async fn say(&self, message: Value) -> (u16, Value) {
        let headers = [("authorization", format!("Bearer {}", self.token))];
        let (status, _, body) = post(&self.url, headers, &message.to_string()).await;
        (status, serde_json::from_str(&body).unwrap_or_default())
    }

    /// What a tool answers, and whether it is an error.
    async fn call(&self, tool: &str, arguments: Value) -> (bool, Value) {
        let asked = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": tool, "arguments": arguments } });
        let result = self.say(asked).await.1["result"].take();
        (result["isError"] == true, result["structuredContent"].clone())
    }
}

#[tokio::test]
async fn an_outside_agent_wakes_a_mochi_once_and_is_told_of_its_reply() {
    let site = Site::open({
        let first = Mutex::new(true);
        move |_| {
            let status = if std::mem::take(&mut *first.lock().unwrap()) { 503 } else { 200 };
            (status, ("x-hook", "1".into()), String::new())
        }
    });
    let (folder, site) = (Folder::new(), site.await);
    let web = [("BOITE_WEB", site.address.clone()), ("BOITE_REMOTE_NOTICE_ALLOWED_HOSTS", "127.0.0.1".into())];
    let mut core = Core::start_with(&folder, web).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let hook = format!("http://{}/hook", site.address);
    let draft = json!({ "agentId": id, "name": "Bot", "enabled": true, "notifyUrl": hook, "onReply": true,
        "notifyHeader": format!("X-Key: {KEY}") });
    let is_off = refused::<remote::Save>(&core, json!({ "value": draft })).await.message;
    assert!(is_off.contains("Experiments"), "{is_off}");
    core.call::<settings::Set>(json!({ "remoteAccess": true }).as_object().unwrap().clone()).await;
    let remote::Saved { access, token } = ask::<remote::Save>(&core, json!({ "value": draft })).await;
    let mut bot = Outsider { url: format!("{}{}", core.url, access.endpoint_path), token: "wrong".into() };
    assert_eq!(bot.say(json!({})).await.0, 401);
    bot.token = token.expect("it is told once");
    assert_eq!(get(&bot.url).await, 405);
    let listed = bot.say(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await.1;
    assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 3);

    let message = json!({ "message": "Is there ink?", "request_id": "one" });
    let started = json!({ "requestId": "one", "state": "started" });
    assert_eq!(bot.call("send_to_mochi", message.clone()).await, (false, started.clone()));
    assert_eq!(bot.call("send_to_mochi", message).await, (false, started), "it may ask again to be sure");
    assert!(bot.call("send_to_mochi", json!({ "message": "Another", "request_id": "one" })).await.0);
    // The first notice does not arrive, and goes out again.
    let is_told = |shown: &api::mochis::Snapshot| {
        shown.remote_accesses[0].last_notice.is_some_and(|last| last.outcome == remote::Went::Ok)
    };
    until(&mut core, is_told).await;
    let turns = "SELECT count(*) FROM parts WHERE head ->> 'displayText' = 'Remote access · Bot'";
    assert_eq!(folder.journal().query_row(turns, (), |row| row.get(0)), Ok(1), "it was woken once");
    let (_, read) = bot.call("read_mochi_replies", json!({ "after": "1" })).await;
    let reply = &read["items"][0];
    assert_eq!((&reply["requestId"], &reply["state"], &reply["cursor"]), (&json!("one"), &json!("done"), &json!("2")));
    let text = reply["text"].as_str().unwrap();
    assert!(text.contains("Bot (an outside agent") && text.ends_with("Is there ink?"), "{text}");
    let notices = site.asked("/hook");
    assert_eq!(notices.len(), 2);
    assert_eq!(notices[0].header("idempotency-key"), notices[1].header("idempotency-key"));
    assert_eq!((notices[1].header("x-key"), &notices[1].json()["event"]), (KEY, &json!("reply")));
    assert!(!notices[1].body.contains("ink"), "a notice says only that there is something to read");

    // The mochi leaves a note by itself.
    let turn = core.prompt(thread, "/run boite mochi notice The printer is back").await;
    core.finished(turn.id).await;
    let (_, read) = bot.call("read_mochi_replies", json!({ "after": "2" })).await;
    assert_eq!(
        (&read["items"][0]["kind"], &read["items"][0]["text"]),
        (&json!("notice"), &json!("The printer is back")),
        "{}",
        core.last_words(thread).await
    );

    // What waits for a busy mochi ends when its person closes the door.
    core.prompt(thread, "/ask Ready?").await;
    let asked = core.hear::<api::questions::Asked>(|_| true).await.0;
    let two = json!({ "message": "Later", "request_id": "two" });
    assert_eq!(bot.call("send_to_mochi", two).await.1["state"], "queued");
    assert_eq!(bot.call("send_to_mochi", json!({ "message": "And this" })).await.1["state"], "busy");
    let mut change = json!({ "id": access.id, "expectedRevision": access.revision, "value": draft });
    change["value"]["enabled"] = json!(false);
    let closed = ask::<remote::Save>(&core, change.clone()).await;
    assert!(closed.token.is_none() && closed.access.notify.has_header);
    assert_eq!(bot.say(json!({})).await.0, 404);
    change["expectedRevision"] = json!(closed.access.revision);
    change["value"]["enabled"] = json!(true);
    // A name that leads into a private network is not one of the internet.
    change["value"]["notifyUrl"] = json!("https://127.0.0.2/hook");
    ask::<remote::Save>(&core, change).await;
    let two = bot.call("mochi_status", json!({})).await.1["requests"][1].take();
    assert_eq!(two, json!({ "requestId": "two", "state": "failed" }));
    let tried = ask::<remote::Try>(&core, json!({ "accessId": access.id })).await.outcome;
    assert_eq!((tried.outcome, tried.status), (remote::Went::Refused, None));
    crate::team::answer(&core, &asked, "yes").await;

    let old = bot.token;
    bot.token = ask::<remote::Rotate>(&core, json!({ "accessId": access.id })).await.token;
    assert_eq!(Outsider { url: bot.url.clone(), token: old.clone() }.say(json!({})).await.0, 401);

    // It goes with its key, or stays with it.
    let (file, aside) = (folder.data().join("mcp.json"), folder.path().join("aside.json"));
    fs::rename(&file, &aside).unwrap();
    fs::create_dir(&file).unwrap();
    refused::<remote::Remove>(&core, json!({ "accessId": access.id })).await;
    assert!(!bot.call("mochi_status", json!({})).await.0, "it is still let in");
    fs::remove_dir(&file).unwrap();
    ask::<remote::Remove>(&core, json!({ "accessId": access.id })).await;
    assert_eq!(bot.say(json!({})).await.0, 404);
    let holds = || fs::read_to_string(&file).unwrap().contains(access.id.as_str());
    assert!(!holds());
    core.stop().await;
    let journal = fs::read(folder.data().join("boite.db")).unwrap();
    let shows = |secret: &str| journal.windows(secret.len()).any(|part| part == secret.as_bytes());
    assert!(shows("Is there ink?") && ![KEY, &old, &bot.token].into_iter().any(shows));
    // As if that core had ended before it erased the key.
    fs::copy(&aside, &file).unwrap();
    assert!(holds());
    Core::start(&folder).await.stop().await;
    assert!(!holds(), "the next one erases it");
}

/// A real agent called the tool of the notes, and its model read what the tool said.
async fn has_read(core: &mut Core, folder: &Folder, stage: &Stage, thread: ThreadId) {
    let mode = json!({ "threadId": thread, "permissionMode": "bypassPermissions" });
    core.call::<threads::Update>(serde_json::from_value(mode).unwrap()).await;
    let turn = core.prompt(thread, "What does the note say?").await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, &turn.error), (TurnStatus::Done, &None));
    let heard = stage.asked().last().unwrap().to_string();
    assert_eq!(log(folder), ["start", "call"], "{heard}");
    assert!(heard.contains("The note says 1789, from ") && !heard.contains(KEY), "{heard}");
}

#[tokio::test]
async fn claude_code_calls_a_tool() {
    let tool = "mcp__boite-managed-notes__read_note";
    let look = Say::Call("ToolSearch", json!({ "query": format!("select:{tool}"), "max_results": 1 }));
    let script = [vec![look], vec![Say::Call(tool, json!({ "title": "one" }))], vec![Say::Text("It says 1789.")]];
    let Some(Scene { folder, stage, mut core, thread }) = claude::scene(script).await else { return };
    notes(&core, &folder).await;
    has_read(&mut core, &folder, &stage, thread.id).await;
}

#[tokio::test]
async fn codex_calls_a_tool() {
    let read = Say::Call("mcp__boite_managed_notes/read_note", json!({ "title": "one" }));
    let Some(set) = codex::Set::open([vec![read], vec![Say::Text("It says 1789.")]]).await else { return };
    let mut core = set.core().await;
    notes(&core, &set.folder).await;
    let thread = core.thread_with(&set.folder, "codex").await.id;
    has_read(&mut core, &set.folder, &set.stage, thread).await;
}

#[tokio::test]
async fn opencode_calls_a_tool() {
    // A version that only runs tools from a program of the model's does so with this call too.
    let read = Say::Call("boite-managed-notes_read_note", json!({ "title": "one" }));
    let script = [vec![read], vec![Say::Text("It says 1789.")]];
    let Some(scene) = acp::Scene::open("opencode", script).await else { return };
    let mut core = scene.core().await;
    notes(&core, &scene.folder).await;
    let thread = scene.thread(&core).await;
    has_read(&mut core, &scene.folder, &scene.stage, thread).await;
}
