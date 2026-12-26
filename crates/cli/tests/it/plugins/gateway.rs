//! The gateway of a plugin, on this machine: whom it serves, when it starts, and how a version takes the place of
//! another. The one here is this very program, which speaks as much of Douane as the core asks of it.

use super::{
    installs::{online, settled, shipped},
    *,
};
use crate::{
    core::{program, soon},
    internet::Internet,
};
use api::accounts::Add;
use api::gateway::{Move, MovePlan};
use api::plugins::{Gateway, Install, SetEnabled, Uninstall};
use std::{
    env,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::LazyLock,
};

/// Its program is a line that starts these tests again, for this one alone.
fn gateway(version: &str) -> Vec<u8> {
    let own = env::current_exe().unwrap();
    let (own, name) = (own.to_str().unwrap(), "plugins::gateway::the_gateway_of_these_tests");
    program(&format!("FAKE_GATEWAY=$2 FAKE_VERSION={version} exec '{own}' --exact {name} --nocapture"))
}

#[test]
fn the_gateway_of_these_tests() {
    let Ok(config) = env::var("FAKE_GATEWAY") else { return };
    let (config, version) = (fs::read_to_string(config).unwrap(), env::var("FAKE_VERSION").unwrap());
    if version.ends_with("-bad") {
        eprintln!("\u{1b}[31mERROR\u{1b}[0m the database is newer");
        std::process::exit(3);
    }
    let listen = config.lines().find_map(|line| line.strip_prefix("listen = \"")).unwrap().trim_end_matches('"');
    let mut runs = fs::OpenOptions::new().create(true).append(true).open("runs").unwrap();
    writeln!(runs, "{version} {}", env::var("BOITE_TOKEN").is_ok()).unwrap();
    for stream in TcpListener::bind(listen).unwrap().incoming() {
        let version = version.clone();
        std::thread::spawn(move || answer(stream.unwrap(), &version));
    }
}

fn answer(stream: TcpStream, version: &str) {
    let mut asked = BufReader::new(stream);
    loop {
        let (mut head, mut length) = (String::new(), 0);
        while !head.ends_with("\r\n\r\n") {
            let start = head.len();
            if asked.read_line(&mut head).unwrap_or(0) == 0 {
                return;
            }
            let line = head[start..].to_ascii_lowercase();
            length = line.strip_prefix("content-length:").map_or(length, |count| count.trim().parse().unwrap());
        }
        let mut body = vec![0; length];
        asked.read_exact(&mut body).unwrap();
        let clients = fs::read_to_string("clients").unwrap_or_default();
        let is_known = clients.lines().any(|key| head.contains(&format!("Bearer {key}\r\n")));
        let (status, said) = match head.split(' ').nth(1).unwrap() {
            "/health" if fs::exists("unnamed").unwrap() => (200, json!({ "status": "ok" })),
            "/health" => (200, json!({ "status": "ok", "version": version })),
            "/admin/api/summary" => {
                let count = fs::read_to_string("in-flight").unwrap_or_default();
                if count == "busy" {
                    // It has no time to answer, once.
                    return fs::write("in-flight", "locked").unwrap();
                }
                if count == "locked" {
                    // Its management wants a token, once.
                    fs::write("in-flight", "1").unwrap();
                    (401, json!({ "error": "who is it?" }))
                } else {
                    fs::write("in-flight-said", &count).unwrap();
                    (200, json!({ "in_flight": count.trim().parse().unwrap_or(0) }))
                }
            }
            "/admin/api/clients" => {
                let key = format!("key-{}", clients.lines().count() + 1);
                fs::write("clients", format!("{clients}{key}\n")).unwrap();
                (200, json!({ "key": key }))
            }
            "/quit" => std::process::exit(0),
            page if page.starts_with("/admin/api/accounts") => accounts(&head, &body),
            _ if !is_known => (401, json!({ "error": "unknown client" })),
            _ => (404, json!({})),
        };
        let said = said.to_string();
        let head =
            format!("HTTP/1.1 {status} Said\r\ncontent-type: application/json\r\ncontent-length: {}", said.len());
        asked.get_mut().write_all(format!("{head}\r\n\r\n{said}").as_bytes()).unwrap();
    }
}

/// The logins it holds, as its management shows them. It takes any that says whose it is, and asks for a token once it
/// has one.
fn accounts(head: &str, body: &[u8]) -> (u16, Value) {
    let token = fs::read_to_string("token").unwrap_or_default();
    if !token.is_empty() && !head.contains(&format!("x-management-key: {token}\r\n")) {
        return (401, json!({ "error": "who is it?" }));
    }
    let mut all: Vec<Value> = serde_json::from_slice(&fs::read("accounts").unwrap_or_default()).unwrap_or_default();
    if head.starts_with("GET") {
        return (200, json!({ "accounts": all }));
    }
    let content = &serde_json::from_slice::<Value>(body).unwrap()["files"][0]["content"];
    if content.to_string().contains("sk-wrong") {
        return (200, json!({ "accounts": [], "errors": [{ "error": format!("{content} is no key") }] }));
    }
    let named = |field: &str| content[field].as_str().unwrap_or_default();
    let provider = match named("type") {
        "" if content["github-copilot"].is_object() => "copilot",
        "" => "claude",
        kind => kind,
    };
    let id = format!("{provider} {}", named("route"));
    let one = json!({ "id": id, "provider": provider, "route": content["route"], "base_url": content["base_url"] });
    all.push(one.clone());
    fs::write("accounts", json!(all).to_string()).unwrap();
    (200, json!({ "accounts": [one] }))
}

/// How it does, once it does so.
async fn becomes(core: &Core, status: &str) -> Value {
    let state = async || row(core, "douane").await.unwrap()["gateway"].clone();
    soon(&format!("the gateway is {status}"), async || state().await["status"] == status).await;
    state().await
}

/// Has the list of a core offer it at this version. The port of Douane is taken, be it by the one of whoever runs this:
/// a gateway of one test would have it otherwise, and another as soon as that one ends.
pub fn listed(folder: &Folder, internet: &Internet, version: &str) -> (&'static str, String) {
    static TAKEN: LazyLock<Option<TcpListener>> = LazyLock::new(|| TcpListener::bind("127.0.0.1:8787").ok());
    LazyLock::force(&TAKEN);
    let (address, program) = (format!("dl.test/{version}"), gateway(version));
    internet.put(&address, &*program);
    let mut listed = shipped("douane", version, &address, &program);
    listed["provides"] = json!({ "gateway": {} });
    write(folder.path(), "list.json", json!([listed]).to_string());
    ("BOITE_RECOMMENDED", folder.path().join("list.json").to_str().unwrap().to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gateway_serves_the_agents_of_this_machine() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let list = |version: &str| listed(&folder, &internet, version);
    let own = list("1.0.0");
    let core = online(&folder, &internet, Some(own.clone())).await;
    let proxy = json!({ "enabled": true, "kind": "douane", "mode": "local", "baseUrl": "http://a.test", "dashboardUrl": "http://a.test/" });
    core.ask::<api::settings::Set>(json!({ "subscriptionProxy": proxy })).await;
    core.ask::<Install>(json!({ "id": "douane" })).await;
    assert_eq!(settled(&core, "douane").await["status"], "installed");
    let up = becomes(&core, "running").await;
    let (port, home) = (up["port"].as_u64().unwrap(), folder.data().join("douane"));
    assert_eq!((&up["version"], up["dataDir"].as_str()), (&json!("1.0.0"), home.to_str()), "{up}");
    assert_ne!(port, 8787);
    let settings = json!(core.call::<api::settings::Get>(Empty {}).await);
    assert_eq!(settings["subscriptionProxy"]["baseUrl"], format!("http://127.0.0.1:{port}/v1"));
    let read = |name: &str| fs::read_to_string(home.join(name)).unwrap_or_default();
    // It has nothing of ours, and made one key.
    assert_eq!((&*read("runs"), &*read("clients")), ("1.0.0 false\n", "key-1\n"));

    // It serves while the core is away, and the next one has it as it is.
    core.crash().await;
    let core = online(&folder, &internet, Some(own.clone())).await;
    let same = becomes(&core, "running").await;
    assert_eq!((&same["pid"], &same["port"]), (&up["pid"], &up["port"]));
    core.stop().await;

    // A version waits for what was asked of the one before it.
    list("1.1.0");
    let core = online(&folder, &internet, Some(own.clone())).await;
    // It has another port if a connection of some other test took its own meanwhile.
    let port = becomes(&core, "running").await["port"].as_u64().unwrap();
    write(&home, "in-flight", "busy");
    core.ask::<Install>(json!({ "id": "douane" })).await;
    let waiting = becomes(&core, "updating").await;
    assert_eq!(waiting["error"], "douane 1.1.0 starts once the requests in flight end");
    soon("it is asked again", async || read("in-flight-said") == "1").await;
    write(&home, "in-flight", "0");
    assert_eq!(settled(&core, "douane").await["version"], "1.1.0");
    let newer = becomes(&core, "running").await;
    assert_eq!((&newer["version"], &newer["port"], &*read("clients")), (&json!("1.1.0"), &json!(port), "key-1\n"));
    core.stop().await;

    // One that does not start leaves its place to the one before it.
    list("1.2.0-bad");
    let core = online(&folder, &internet, Some(own)).await;
    becomes(&core, "running").await;
    core.ask::<Install>(json!({ "id": "douane" })).await;
    let state = settled(&core, "douane").await;
    let why = "douane exited with code 3 (ERROR the database is newer). douane 1.1.0 runs again.";
    assert_eq!((&state["version"], &state["error"]), (&json!("1.1.0"), &json!(why)), "{state}");
    assert_eq!(becomes(&core, "running").await["version"], "1.1.0");

    // Its owner stops it, turns the plugin off and on, and takes it away. What it knows stays.
    core.ask::<Gateway>(json!({ "id": "douane", "action": "stop" })).await;
    becomes(&core, "stopped").await;
    TcpListener::bind(("127.0.0.1", port as u16)).unwrap();
    core.ask::<Gateway>(json!({ "id": "douane", "action": "start" })).await;
    becomes(&core, "running").await;
    // It ends by itself, and well: nobody starts it again.
    TcpStream::connect(("127.0.0.1", port as u16)).unwrap().write_all(b"GET /quit HTTP/1.1\r\n\r\n").unwrap();
    assert_eq!(becomes(&core, "stopped").await["exitCode"], 0);
    // It need not say its version.
    write(&home, "unnamed", "");
    core.ask::<Gateway>(json!({ "id": "douane", "action": "start" })).await;
    assert_eq!(becomes(&core, "running").await["version"], Value::Null);
    core.ask::<SetEnabled>(json!({ "id": "douane", "enabled": false })).await;
    TcpListener::bind(("127.0.0.1", port as u16)).unwrap();
    core.ask::<SetEnabled>(json!({ "id": "douane", "enabled": true })).await;
    becomes(&core, "running").await;
    core.ask::<Uninstall>(json!({ "id": "douane" })).await;
    TcpListener::bind(("127.0.0.1", port as u16)).unwrap();
    assert_eq!(read("clients"), "key-1\n");
    core.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_logins_of_this_machine_move_into_it() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let own = listed(&folder, &internet, "1.0.0");
    let place = |name: &str| folder.path().join(name).to_str().unwrap().to_string();
    write(folder.path(), "claude/.credentials.json", r#"{"claudeAiOauth":{"refreshToken":"rt-secret-1"}}"#);
    let keys = json!({
        "github-copilot": { "type": "oauth", "refresh": "gh-secret" }, "deepseek": { "type": "api", "key": "sk-deep-1" },
        "openai": { "type": "api", "key": "sk-wrong-2" }, "nowhere": { "type": "api", "key": "sk-3" },
        "anthropic": { "type": "oauth" },
    });
    write(folder.path(), "share/opencode/auth.json", keys.to_string());
    let catalog = json!({
        "deepseek": { "name": "DeepSeek", "api": "https://api.deepseek.com/", "npm": "@ai-sdk/openai-compatible" },
        "openai": { "name": "OpenAI", "api": "https://api.openai.com/v1", "npm": "@ai-sdk/openai" },
    });
    write(folder.path(), "cache/opencode/models.json", catalog.to_string());
    for agent in ["bin/claude", "bin/codex", "bin/opencode"] {
        script(&folder.path().join(agent), "");
    }
    let git = ("BOITE_GIT", place("git"));
    let web = ("BOITE_WEB", internet.address.clone());
    let homes = [
        ("CLAUDE_CONFIG_DIR", place("claude")),
        ("XDG_DATA_HOME", place("share")),
        ("XDG_CACHE_HOME", place("cache")),
        ("CODEX_HOME", place("codex")),
    ];
    let core = Core::start_with(&folder, homes.into_iter().chain([git, web, own])).await;
    // An account of its own that nobody signed in yet.
    core.ask::<Add>(json!({ "providerId": "codex", "label": "Second" })).await;
    core.ask::<Add>(json!({ "providerId": "opencode", "label": "Own", "useDefaultLocation": true })).await;
    let nowhere = core.ask::<MovePlan>(json!({ "target": "plugin" })).await;
    assert_eq!((nowhere.origin, nowhere.management_token), (None, false));
    let refused = core.refused::<Move>(json!({ "ids": ["x"], "target": "plugin" })).await;
    assert_eq!(refused.message, "start the Douane plugin first: moving logins needs it running");
    let expected = json!({ "says": "douane-stopped", "field": "target", "expected": "a running Douane plugin" });
    assert_eq!(refused.data, Some(expected));
    core.ask::<Install>(json!({ "id": "douane" })).await;
    let port = becomes(&core, "running").await["port"].clone();
    let home = folder.data().join("douane");

    let plan = core.ask::<MovePlan>(json!({ "target": "plugin" })).await;
    assert_eq!(plan.origin, Some(format!("http://127.0.0.1:{port}")));
    let said = json!(plan.items);
    assert!(!said.to_string().contains("secret") && !said.to_string().contains("sk-"), "{said}");
    let end = |id: &str| id.split_once(':').unwrap().1.to_string();
    let named = |provider: &str| plan.items.iter().filter(|item| item.provider_id == provider).collect::<Vec<_>>();
    let shown = |provider: &str| {
        named(provider).iter().map(|item| format!("{} {}", end(&item.id), json!(item.reason))).collect::<Vec<_>>()
    };
    assert_eq!(shown("claude"), ["login null"]);
    assert_eq!(shown("codex"), ["login \"signedOut\""]);
    let mut keys = shown("opencode");
    keys.sort();
    let expected = [
        "copilot null",
        "key:anthropic \"otherSignIn\"",
        "key:deepseek null",
        "key:nowhere \"noAddress\"",
        "key:openai null",
    ];
    assert_eq!(keys, expected);

    // Its management asks who it is.
    write(&home, "token", "let-me-in");
    let mut ids: Vec<_> = plan.items.iter().map(|item| item.id.clone()).collect();
    ids.push("gone".into());
    let asked = |more: Value| {
        let mut asked = json!({ "target": "plugin", "ids": ids });
        asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        asked
    };
    let refused = core.refused::<Move>(asked(json!({}))).await;
    assert!(refused.message.ends_with("(HTTP 401): enter its management token"), "{refused:?}");
    let expected = json!({ "says": "douane-refused", "origin": plan.origin, "code": 401, "field": "managementToken" });
    assert_eq!(refused.data, Some(expected));
    let moved = async |more: Value| {
        let outcomes = core.ask::<Move>(asked(more)).await.outcomes;
        let line = |one: &api::gateway::Outcome| {
            let id = one.id.split_once(':').map_or(&*one.id, |(_, end)| end);
            format!("{id} {} {}", json!(one.outcome), one.message.as_deref().unwrap_or_default())
        };
        let mut lines: Vec<_> = outcomes.iter().map(line).filter(|line| !line.contains("login \"refused\"")).collect();
        lines.sort();
        lines
    };
    let first = moved(json!({ "managementToken": "let-me-in" })).await;
    let wrong = first.iter().find(|line| line.starts_with("key:openai")).unwrap();
    assert!(wrong.contains("\"refused\"") && wrong.contains("[hidden]") && !wrong.contains("sk-wrong"), "{wrong}");
    for line in ["login \"moved\" ", "copilot \"moved\" ", "key:deepseek \"moved\" ", "gone \"missing\" "] {
        assert!(first.iter().any(|said| said == line), "{line:?} is not in {first:?}");
    }
    // The token is kept, and what is there is not given twice.
    let again = moved(json!({})).await;
    assert!(again.contains(&"key:deepseek \"present\" ".to_string()), "{again:?}");
    assert!(core.ask::<MovePlan>(json!({ "target": "plugin" })).await.management_token);
    core.stop().await;
}
