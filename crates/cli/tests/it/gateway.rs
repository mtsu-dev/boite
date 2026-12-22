//! Agents behind the gateway: the real programs, with a gateway of ours that answers from what a test wrote and
//! remembers what it was asked. The model behind it is the [`Stage`].

use crate::{
    core::{Core, Folder},
    stage::{Call, Line, Say, Stage},
    titles,
};
use api::{
    AccountId, Empty,
    accounts::{self, AccountStatus},
    gateway, providers, settings,
    threads::{self, Thread},
    turns::{Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::Command,
};

/// Claude reads a list of connectors there and sends its telemetry, without any key, whoever its gateway is. A prompt
/// that went there would have no answer: nobody is behind the proxy of the test.
const CLAUDES: &str = "CONNECT api.anthropic.com:443 ";

/// The agents, in folders where nobody ever signed in, and a gateway.
struct Set {
    folder: Folder,
    gateway: Stage,
    /// The hosts that somebody tried to reach through the proxy of the test, which leads nowhere.
    strangers: Arc<Mutex<Vec<String>>>,
    env: Vec<(&'static str, String)>,
}

impl Set {
    /// `None` where the agent is not installed.
    async fn open(program: &str, script: impl IntoIterator<Item = Line>) -> Option<Self> {
        if host::locate(program).is_none() {
            eprintln!("skipped: {program} is not installed");
            return None;
        }
        let (folder, gateway) = (Folder::new(), Stage::open(script).await);
        let path = |name: &str| {
            fs::create_dir_all(folder.path().join(name)).unwrap();
            folder.path().join(name).to_string_lossy().into_owned()
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let strangers = Arc::<Mutex<Vec<String>>>::default();
        let seen = strangers.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let mut stream = BufReader::new(stream);
                let mut asked = String::new();
                // One that is closed before a word asked nobody anything.
                if stream.read_line(&mut asked).await.unwrap_or(0) == 0 {
                    continue;
                }
                seen.lock().unwrap().push(asked.trim().to_string());
                let _ = stream.write_all(b"HTTP/1.1 502 Nobody\r\ncontent-length: 0\r\n\r\n").await;
            }
        });
        let mut env = vec![
            ("HOME", path("home")),
            ("USERPROFILE", path("home")),
            ("CLAUDE_CONFIG_DIR", path("home/.claude")),
            ("CODEX_HOME", path("home/.codex")),
            ("TMPDIR", path("tmp")),
            ("BOITE_WEB", gateway.url.trim_start_matches("http://").into()),
            ("DISABLE_AUTOUPDATER", "1".into()),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
            ("CLAUDE_CODE_MAX_RETRIES", "0".into()),
            ("OPENCODE_DISABLE_MODELS_FETCH", "1".into()),
            ("npm_config_registry", "http://127.0.0.1:9".into()),
        ];
        env.extend(["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"].map(|name| (name, proxy.clone())));
        env.extend(["NO_PROXY", "no_proxy"].map(|name| (name, "127.0.0.1,localhost".into())));
        // Whoever runs the tests may have an account of their own in there.
        env.extend(["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY"].map(|name| (name, String::new())));
        Some(Self { folder, gateway, strangers, env })
    }

    async fn codex(script: impl IntoIterator<Item = Line>) -> Option<Self> {
        let set = Self::open("codex", script).await?;
        // It fetches its catalog of plugins from GitHub each time it starts, whoever its gateway is. It also asks for a
        // websocket five times before it does without, and this gateway has none.
        let config = "features.plugins = false\nmodel_providers.boite_subscription_proxy.stream_max_retries = 0\n";
        fs::write(set.folder.path().join("home/.codex/config.toml"), config).unwrap();
        Some(set)
    }

    async fn core(&self) -> Core {
        let core = Core::start_with(&self.folder, self.env.clone()).await;
        core.call::<settings::Set>(serde_json::from_value(json!({ "warmProcessMinutes": 5 })).unwrap()).await;
        core
    }

    async fn lead(&self, core: &Core, key: &str) -> settings::Settings {
        let params = json!({ "subscriptionProxy": self.at(&self.gateway.url), "key": key });
        core.call::<gateway::Configure>(serde_json::from_value(params).unwrap()).await
    }

    fn at(&self, url: &str) -> Value {
        json!({ "enabled": true, "kind": "douane", "baseUrl": format!("{url}/v1"), "dashboardUrl": url })
    }

    /// The requests of a turn, each with the right key, and nobody else was asked anything.
    fn asked(&self, path: &str, key: &str) -> Vec<Call> {
        let calls: Vec<_> = self.gateway.calls().into_iter().filter(|call| call.what.contains(path)).collect();
        assert!(!calls.is_empty(), "nothing asked {path}");
        for call in &calls {
            assert_eq!(call.header("authorization"), format!("Bearer {key}"), "{call:?}");
        }
        let strangers = self.strangers.lock().unwrap().clone();
        assert!(strangers.iter().all(|asked| asked.starts_with(CLAUDES)), "{strangers:?}");
        calls
    }
}

async fn said(core: &mut Core, thread: &Thread, prompt: &str) -> Turn {
    let turn = core.prompt(thread.id, prompt).await;
    let turn = core.finished(turn.id).await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Done, None));
    turn
}

async fn account(core: &Core, provider: &str) -> Option<accounts::Account> {
    let accounts = core.call::<accounts::List>(Empty {}).await;
    accounts.into_iter().find(|account| account.provider_id == provider)
}

async fn models(core: &Core, account_id: AccountId, provider: &str) -> Vec<providers::Model> {
    let params = json!({ "providerId": provider, "accountId": account_id });
    let catalog = core.call::<providers::Probe>(serde_json::from_value(params).unwrap()).await;
    catalog.models.read().unwrap()
}

/// What a gateway lists: one model for each agent, and one that nobody may have.
fn listed() -> Value {
    let row = |id: &str, name: &str, api: &str| {
        json!({ "id": id, "name": name, "supported_endpoint_types": [api],
            "thinking": { "levels": ["low", "high"] }, "context_length": 200_000, "max_output_tokens": 8000 })
    };
    json!({ "data": [
        row("claude-stage-5", "Stage 5", "anthropic"),
        row("gpt-stage", "GPT Stage", "openai-response"),
        row("opencode/kimi-stage", "Kimi Stage", "openai"),
        row("antigravity/gemini-stage", "Gemini Stage", "openai"),
    ] })
}

/// The person who set the gateway up signed in nowhere. Their next key is used by the next turn.
#[tokio::test]
async fn claude_works_through_the_gateway_with_no_sign_in() {
    let hello = |text| vec![Say::Text(text)];
    let Some(set) = Set::open("claude", [hello("One"), hello("Two"), hello("Three")]).await else { return };
    set.gateway.give("/v1/models", 200, listed());
    let mut core = set.core().await;
    assert!(account(&core, "claude").await.is_none(), "it waits for a sign-in");

    let settings = set.lead(&core, "key-one").await;
    assert!(!json!(settings).to_string().contains("key-one"));
    let own = account(&core, "claude").await.expect("the gateway signs in for it");
    assert_eq!(own.status, AccountStatus::Ok);
    let offered = models(&core, own.id, "claude").await;
    let stage = offered.iter().find(|model| model.id == "claude-stage-5").expect("the gateway has it");
    assert_eq!((&*stage.name, stage.effort.as_ref().unwrap().levels.len()), ("Stage 5", 2));
    assert!(offered.iter().all(|model| !model.id.contains("gpt") && !model.id.contains("gemini")), "{offered:?}");
    assert_eq!(set.asked("/v1/models", "key-one").len(), 1);

    let thread = core.thread_with(&set.folder, "claude").await;
    let choice = json!({ "threadId": thread.id, "model": "claude-stage-5" });
    core.call::<threads::Update>(serde_json::from_value(choice).unwrap()).await;
    said(&mut core, &thread, "Hello").await;
    // Its name is asked of the gateway as well, on a process apart.
    assert_eq!(titles::named(&mut core, 2).await.title, "aside");
    let calls = set.asked("POST /v1/messages", "key-one");
    assert!(calls.iter().all(|call| call.header("x-api-key").is_empty()));
    assert!(calls.iter().all(|call| call.header("x-douane-model-catalog") == "claude"));
    assert_eq!(set.gateway.asked()[0]["model"], "claude-stage-5");

    set.lead(&core, "key-two").await;
    said(&mut core, &thread, "Again").await;
    set.asked("POST /v1/messages", "key-two");
    // Nothing changed since: the same process has the next prompt.
    let process = || {
        let run = set.folder.journal().query_row("SELECT data FROM runs", (), |row| row.get::<_, String>(0)).unwrap();
        serde_json::from_str::<Value>(&run).unwrap()["child"].clone()
    };
    let before = process();
    said(&mut core, &thread, "Once more").await;
    set.asked("POST /v1/messages", "key-two");
    assert_eq!((core.last_words(thread.id).await, process()), ("Three".into(), before));
    let told = core.heard();
    assert!(told.iter().all(|told| !told.text().contains("key-")), "an event says the key");

    let off = core.call::<gateway::SetEnabled>(gateway::SetEnabledParams { enabled: false }).await;
    assert!(!off.subscription_proxy.unwrap().enabled);
    assert_eq!(account(&core, "claude").await.unwrap().status, AccountStatus::Unauthenticated);
}

#[tokio::test]
async fn codex_works_through_the_gateway_with_no_sign_in() {
    let hello = |text| vec![Say::Text(text)];
    let Some(set) = Set::codex([hello("One"), hello("Two")]).await else { return };
    set.gateway.give("/v1/models", 200, listed());
    let mut core = set.core().await;
    set.lead(&core, "key-one").await;
    let own = account(&core, "codex").await.expect("the gateway signs in for it");
    assert_eq!(own.status, AccountStatus::Ok);
    let offered = models(&core, own.id, "codex").await;
    assert!(offered.iter().any(|model| model.id == "gpt-stage"), "{offered:?}");
    assert!(offered.iter().all(|model| !model.id.contains("claude")), "{offered:?}");

    let thread = core.thread_with(&set.folder, "codex").await;
    let choice = json!({ "threadId": thread.id, "model": "gpt-stage", "effort": "low" });
    core.call::<threads::Update>(serde_json::from_value(choice).unwrap()).await;
    said(&mut core, &thread, "Hello").await;
    assert_eq!(titles::named(&mut core, 2).await.title, "aside");
    let calls = set.asked("POST /v1/responses", "key-one");
    assert!(calls.iter().all(|call| call.header("x-douane-model-catalog") == "codex"));
    assert_eq!(set.gateway.asked()[0]["model"], "gpt-stage");
    set.lead(&core, "key-two").await;
    said(&mut core, &thread, "Again").await;
    set.asked("POST /v1/responses", "key-two");
}

/// It has models of its own beside those of the gateway, which its configuration lists.
#[tokio::test]
async fn opencode_has_the_models_of_the_gateway() {
    let Some(set) = Set::open("opencode", [vec![Say::Text("One")]]).await else { return };
    let version = Command::new("opencode").arg("--version").env("HOME", set.folder.path()).output().await.unwrap();
    if !String::from_utf8_lossy(&version.stdout).trim_start_matches('v').starts_with("1.") {
        return eprintln!("skipped: this opencode is not of the first version");
    }
    set.gateway.give("/v1/models", 200, listed());
    let mut core = set.core().await;
    set.lead(&core, "key-one").await;
    // The core first asks the program which version it is.
    let is_there = |listing: &providers::Listing| {
        let mut all = listing.loaded.iter().map(|provider| provider.read().unwrap());
        all.any(|provider| provider.id == "opencode" && provider.available)
    };
    if !is_there(&core.call::<providers::List>(Empty {}).await) {
        core.hear::<providers::Updated>(|told| is_there(&told.0)).await;
    }
    // Its first version is there for the conversations that have it: nobody is offered an account of it.
    let thread = core.thread_with(&set.folder, "opencode").await;
    let own = account(&core, "opencode").await.unwrap();
    let offered = models(&core, own.id, "opencode").await;
    let kimi = offered.iter().find(|model| model.id == "douane/opencode/kimi-stage").expect("the gateway has it");
    assert_eq!(kimi.name, "Douane/Kimi Stage", "as OpenCode names it");
    assert!(offered.iter().all(|model| !model.id.contains("gemini")), "{offered:?}");

    let choice = json!({ "threadId": thread.id, "model": kimi.id, "effort": "high" });
    core.call::<threads::Update>(serde_json::from_value(choice).unwrap()).await;
    said(&mut core, &thread, "Hello").await;
    set.asked("POST /v1/chat/completions", "key-one");
    let asked = set.gateway.asked();
    assert_eq!((&asked[0]["model"], &asked[0]["reasoning_effort"]), (&json!("opencode/kimi-stage"), &json!("high")));
}

/// A key the gateway does not take is no fault of the account.
#[tokio::test]
async fn a_refused_key_says_where_to_change_it() {
    let refusal = "Invalid client API key";
    // Claude would try again for more than a minute before it says so.
    let Some(set) = Set::codex([vec![Say::Fail(401, refusal)]]).await else { return };
    set.gateway.give("/v1/models", 401, json!({ "error": "bad key-one" }));
    let mut core = set.core().await;
    set.lead(&core, "key-one").await;
    let own = account(&core, "codex").await.unwrap();
    let params = json!({ "providerId": "codex", "accountId": own.id });
    let problem = core.client.call::<providers::Probe>(&serde_json::from_value(params).unwrap()).await.unwrap_err();
    assert!(problem.message.contains("Settings > Providers") && !problem.message.contains("key-one"), "{problem:?}");

    let thread = core.thread_with(&set.folder, "codex").await;
    let choice = json!({ "threadId": thread.id, "model": "gpt-stage" });
    core.call::<threads::Update>(serde_json::from_value(choice).unwrap()).await;
    let turn = core.prompt(thread.id, "Hello").await;
    let error = core.finished(turn.id).await.error.unwrap();
    assert!(error.contains("Douane does not accept the key"), "{error}");
    assert_eq!(account(&core, "codex").await.unwrap().status, AccountStatus::Ok);
}

#[tokio::test]
async fn what_cannot_be_a_gateway_is_refused() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let enable = gateway::SetEnabledParams { enabled: true };
    assert!(core.client.call::<gateway::SetEnabled>(&enable).await.unwrap_err().message.contains("no gateway"));
    let proxy = |more: Value| {
        let mut proxy = json!({ "enabled": true, "kind": "douane", "baseUrl": "http://127.0.0.1:9/v1", "dashboardUrl": "http://127.0.0.1:9" });
        proxy.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        proxy
    };
    let cases = [
        (json!({ "subscriptionProxy": proxy(json!({})), "key": "two words" }), "without spaces"),
        (json!({ "subscriptionProxy": proxy(json!({ "mode": "local" })) }), "cannot run a gateway itself"),
    ];
    for (params, why) in cases {
        let params: gateway::ConfigureParams = serde_json::from_value(params).unwrap();
        let problem = core.client.call::<gateway::Configure>(&params).await.unwrap_err();
        assert!(problem.message.contains(why), "{problem:?}");
    }
    assert!(core.call::<settings::Get>(Empty {}).await.subscription_proxy.is_none());
}
