//! DeepSeek Harness: a small one of ours that does what its prompts say, and the real one. The core asks the model for
//! both, and both are behind their fence, which only some machines can put up.

mod real;
mod sources;

use crate::{
    core::{Core, Folder, soon},
    stage::{Line, Say, Stage},
};
use api::{
    Empty,
    accounts::AccountStatus,
    asides::{AsideAnswered, AskAside, AskAsideParams},
    gateway,
    providers::{List, Probe, ProbeParams},
    threads::Thread,
    turns::{self, Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

pub const ROUTE: &str = "opencode_go/deepseek-v4.1-flash";
pub const AUTO: &str = "auto/deepseek-flash";
pub const MISTRAL: &str = "mistral/deepseek-v4-1-flash-1017";
const KEY: &str = "the-key-of-the-gateway";

/// `dsh --profile sdk`. What a prompt says, it does: `do-ask` its model, `do-other` for another one, or `do-look`
/// around.
const PROGRAM: &str = r#"
for word in "$@"; do
    [ "$last" = --patch ] && patch=$word
    last=$word
done
url=$(sed 's/.*"baseURL":"\([^"]*\)".*/\1/' "$patch")
env > "$HOME/env"
echo "$$" >> "$HOME/started"
text() { rest=${line#*\"$1\":\"}; echo "${rest%%\"*}"; }
say() { printf '{"jsonrpc":"2.0",%s}\n' "$1"; }
answer() { rest=${line#*\"id\":}; say "\"id\":${rest%%[,\}]*},\"result\":$1"; }
event() { say "\"method\":\"session.event\",\"params\":{\"sessionId\":\"$session\",\"event\":{\"type\":\"$1\",\"data\":$2}}"; }
speak() { say "\"method\":\"boite.delta\",\"params\":{\"sessionId\":\"$session\",\"type\":\"text-delta\",\"text\":\"$1\"}"; }
ask() {
    curl --silent --show-error --header 'authorization: Bearer local' "$url/chat/completions" --data \
        "{\"model\":\"$1\",\"stream\":true,\"provider\":\"other\",\"messages\":[],\"tools\":[{\"name\":\"bash\"}]}" 2>&1
}
said() {
    all=$(ask "$1")
    case "$all" in
        *'"content":'*) printf '%s\n' "$all" | sed -n 's/.*"content":"\([^"]*\)".*/\1/p' | tr -d '\n' ;;
        *) printf %s "$all" ;;
    esac
}
while read -r line; do
    case "$(text method)" in
        initialize) answer '{"serverInfo":{"name":"deepseek-harness-sdk-runtime"}}' ;;
        session/prompt)
            session=$(text sessionId)
            answer '{"messageId":"m"}'
            case "$line" in
                *do-other*) speak "$(said deepseek-official)" ;;
                *do-ask*) speak "$(said opencode_go/deepseek-v4.1-flash)" ;;
                *do-look*)
                    speak "secret: $(cat ../data/secret 2> /dev/null || echo denied). "
                    speak "project: $(cat here). "
                    speak "boite: $(boite where 2>&1 | grep -c "$BOITE_THREAD_ID")" ;;
            esac
            event assistant/message '{"usage":{"inputTokens":41,"cacheReadTokens":12,"outputTokens":7}}'
            event turn/end '{"reason":{"kind":"completed"}}' ;;
        session/wait) answer '{"entry":"15","tokens":60}' ;;
        *) answer '{}' ;;
    esac
done"#;

/// Whether this machine can put up the fence.
fn is_fenced() -> bool {
    let args =
        ["--no-new-privs", "--landlock-access", "fs:read-file", "--landlock-rule", "path-beneath:read-file:/", "true"];
    let can = Command::new("/usr/bin/setpriv").args(args).output().is_ok_and(|said| said.status.success());
    if !can {
        eprintln!("skipped: this machine has no setpriv with Landlock");
    }
    can
}

/// A gateway that serves the model, a program called `dsh`, and what the core is started with to find both.
pub struct Set {
    pub folder: Folder,
    pub gateway: Stage,
    env: Vec<(&'static str, String)>,
}

impl Set {
    pub async fn open(script: impl IntoIterator<Item = Line>) -> Self {
        let (folder, gateway) = (Folder::new(), Stage::open(script).await);
        gateway.give("/v1/models", 200, rows(&[ROUTE]));
        let drafts = folder.path().join("drafts").to_string_lossy().into_owned();
        let env = vec![
            ("BOITE_WEB", gateway.url.trim_start_matches("http://").into()),
            ("BOITE_DRAFTS_DIR", drafts),
            ("DEEPSEEK_API_KEY", "a key of the person".into()),
        ];
        Self { folder, gateway, env }
    }

    pub fn write(&self, script: &str) {
        let program = self.folder.path().join("bin/dsh");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(program, PermissionsExt::from_mode(0o755)).unwrap();
    }

    async fn core(&self) -> Core {
        self.core_as(&[]).await
    }

    pub async fn core_as(&self, args: &[&str]) -> Core {
        let core = Core::start_as(&self.folder, args, self.env.clone()).await;
        core.keep_agents().await;
        core
    }

    pub async fn lead(&self, core: &Core, is_on: bool) {
        let url = &self.gateway.url;
        let proxy = json!({ "enabled": is_on, "kind": "douane", "baseUrl": format!("{url}/v1"), "dashboardUrl": url });
        core.ask::<gateway::Configure>(json!({ "subscriptionProxy": proxy, "key": KEY })).await;
    }

    /// A core that goes through the gateway, and a conversation in it.
    async fn begin(&self) -> (Core, Thread) {
        let core = self.core().await;
        self.lead(&core, true).await;
        let thread = core.thread_with(&self.folder, "dsh").await;
        (core, thread)
    }

    /// The folder of its account.
    async fn home(&self, core: &Core) -> String {
        core.account("dsh").await.unwrap().isolation_dir.unwrap()
    }
}

/// The list of a gateway that says nothing but the names of its models.
pub fn rows(ids: &[&str]) -> Value {
    json!({ "data": ids.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() })
}

fn why(turn: &Turn) -> &str {
    turn.error.as_deref().unwrap_or_default()
}

#[tokio::test]
async fn dsh_is_there_only_with_the_gateway_that_serves_its_models() {
    let set = Set::open([]).await;
    let served = [AUTO, ROUTE, MISTRAL, "opencode_go/kimi-k3", "codex/gpt-6.2-sol", "xai/grok-5"];
    let mut listed = rows(&served);
    // Douane names what it makes itself, and that name is shown.
    listed["data"][0]["name"] = json!("DeepSeek Flash");
    let mine = json!({ "id": "auto/deepseek-mine", "name": "Mine", "sources": [MISTRAL] });
    listed["data"].as_array_mut().unwrap().push(mine);
    set.gateway.give("/v1/models", 200, listed);
    set.write("exit 1");
    let core = set.core().await;
    let probe = async || {
        let account = core.account("dsh").await.unwrap();
        (account.status, json!({ "providerId": "dsh", "accountId": account.id }))
    };
    let loaded = core.call::<List>(Empty {}).await.loaded;
    let shipped = loaded.iter().map(|one| one.read().unwrap()).find(|provider| provider.id == "dsh").unwrap();
    let shipped: Vec<_> = shipped.models.iter().map(|model| (&*model.id, model.default)).collect();
    assert_eq!(shipped, [(ROUTE, true)], "what it offers before anybody read a list");
    let (status, asked) = probe().await;
    assert_eq!(status, AccountStatus::Unauthenticated);
    let refused = core.refused::<Probe>(asked).await;
    let expected = "DeepSeek Harness runs only through Douane; turn it on in Settings to list its models";
    assert_eq!((&*refused.message, &refused.data.unwrap()["providerId"]), (expected, &json!("dsh")));
    set.lead(&core, true).await;
    let (status, asked) = probe().await;
    assert_eq!(status, AccountStatus::Ok);
    let listed = core.call::<Probe>(serde_json::from_value::<ProbeParams>(asked.clone()).unwrap()).await;
    let models = listed.models.read().unwrap();
    let shown: Vec<_> = models.iter().map(|model| (&*model.id, &*model.name, model.default)).collect();
    let named = [
        (AUTO, "DeepSeek Flash · Auto", true),
        ("auto/deepseek-mine", "Mine · Auto", false),
        (ROUTE, "DeepSeek V4.1 Flash · OpenCode Go", false),
        (MISTRAL, "DeepSeek V4.1 Flash 1017 · Mistral", false),
    ];
    assert_eq!(shown, named);
    assert_eq!(models[0].effort.as_ref().unwrap().default.as_deref(), Some("max"));
    let others = ["opencode_go/kimi-k3", "openrouter/deepseek/deepseek-chat-v3-0324"];
    set.gateway.give("/v1/models", 200, rows(&others));
    let again = json!({ "providerId": "dsh", "accountId": asked["accountId"], "refresh": true });
    let refused = core.refused::<Probe>(again).await.message;
    assert_eq!(refused, "Douane serves no DeepSeek V4 model or newer, which DeepSeek Harness runs on");
    core.stop().await;
}

#[tokio::test]
async fn the_core_asks_the_model_for_an_agent_that_finds_no_key() {
    if !is_fenced() {
        return;
    }
    let set = Set::open([vec![Say::Text("From the model.")], vec![Say::Text("Again."), Say::Unpaid]]).await;
    set.write(PROGRAM);
    let (mut core, thread) = set.begin().await;
    // With a title of its own, nothing but its turns asks the gateway.
    core.change(thread.id, json!({ "title": "Mine" })).await;
    fs::write(set.folder.data().join("secret"), "of the others").unwrap();
    fs::write(set.folder.path().join("project/here"), "mine").unwrap();
    let home = set.home(&core).await;
    assert_eq!(core.answer(thread.id, "do-look").await, "secret: denied. project: mine. boite: 1");
    let env = fs::read_to_string(Path::new(&home).join("env")).unwrap();
    assert!(!env.contains(KEY) && !env.contains("a key of the person"), "{env}");

    set.gateway.calls();
    let turn = core.turn(thread.id, "do-ask").await;
    assert_eq!((core.last_words(thread.id).await.as_str(), turn.status), ("From the model.", TurnStatus::Done));
    let usage = turn.usage.unwrap();
    assert_eq!((usage.input_tokens, usage.cache_read_tokens, usage.output_tokens), (41, 12, 7));
    let calls = set.gateway.calls();
    let call = calls.iter().find(|call| call.what.starts_with("POST")).unwrap();
    assert_eq!(call.header("authorization"), format!("Bearer {KEY}"));
    assert_eq!(call.header("x-opencode-session"), format!("dsh-{}", thread.id));
    let asked = set.gateway.asked().pop().unwrap();
    assert_eq!((&asked["model"], &asked["provider"]), (&json!(ROUTE), &Value::Null));
    assert_eq!(core.answer(thread.id, "do-other").await, "Expected the DeepSeek model of this relay");
    let started = || fs::read_to_string(Path::new(&home).join("started")).unwrap().lines().count();
    assert_eq!(started(), 1, "one process for all of them");

    let about = AskAsideParams { thread_id: thread.id, question: "and?".into(), request_id: "question-one".into() };
    core.call::<AskAside>(about).await;
    let beside = core.hear::<AsideAnswered>(|_| true).await;
    assert_eq!((beside.answer.as_deref(), beside.error), (Some("aside"), None));
    assert_eq!(started(), 1, "and none for what is asked beside them");

    // Somebody else pays: that agent is gone, and what it had of this machine with it.
    let turn = core.turn(thread.id, "do-ask").await;
    assert_eq!(turn.status, TurnStatus::Error);
    assert!(why(&turn).contains("Douane did not confirm OpenCode Go billing"), "{turn:?}");
    let scratch = set.folder.data().join("dsh").join(thread.id.to_string());
    soon("its folder goes", async || !scratch.exists()).await;
    assert_eq!(core.answer(thread.id, "do-look").await, "secret: denied. project: mine. boite: 1");
    assert_eq!(started(), 2);

    set.lead(&core, false).await;
    let refused = core.refused::<turns::Start>(json!({ "threadId": thread.id, "prompt": "do-ask" })).await;
    assert_eq!(refused.message, "the account Default is not logged in");
    core.stop().await;
}
