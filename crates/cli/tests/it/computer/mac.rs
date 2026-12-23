//! The `codex` of the ChatGPT app on a Mac.

use super::{Folder, PICTURE, acting, asks, begun, lines, ran, refused, status};
use crate::core::{holds, script, sh, soon};
use api::{
    code,
    desktop::{
        Backend, ComputerUse, Stop,
        computer::{Did, System},
    },
    messages::{Decision, Part},
    permissions::{Answer, Requested},
    threads::ThreadParams,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

/// It writes down all it is told. It is slow to begin while there is a file `slow`, and `fails` says how often it does
/// not end a turn. What it sees is one long line, which comes in pieces.
const CODEX: &str = r#"
printf '%s\n' "args $*" "home $CODEX_HOME" >> "$here/told"
cp "$CODEX_HOME/config.toml" "$here/settings"
while [ -e "$here/slow" ]; do sleep 0.1; done
say() { printf '%s\n' "$1"; }
text() { say "{\"id\":$id,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"$1\"}$2],\"isError\":${3:-false}}}"; }
turns=0
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$here/told"
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\)[,}].*/\1/p')
  case "$line" in
    *'"initialize"'*) say "{\"id\":$id,\"result\":{\"userAgent\":\"fake\"}}" ;;
    *'"thread/start"'*) say "{\"id\":$id,\"result\":{\"thread\":{\"id\":\"its-thread\"}}}" ;;
    *'"command/exec"'*)
      turns=$((turns + 1))
      case "$turns of $(cat "$here/fails" 2>/dev/null)" in
        '1 of '[12]) say "{\"id\":$id,\"result\":{\"exitCode\":1}}" ;;
        '2 of 2') say "{\"id\":$id,\"error\":{\"code\":1,\"message\":\"busy\"}}" ;;
        *) say "{\"id\":$id,\"result\":{\"exitCode\":0}}" ;;
      esac ;;
    *'"list_apps"'*) text 'TextEdit\nCalculator' ;;
    *'"get_app_state"'*) printf '%200000s' ''; text '3 button Seven' ",{\"type\":\"image\",\"data\":\"$picture\",\"mimeType\":\"image/png\"}" ;;
    *'"press_key"'*) say '{"method":"turn/started","params":{}}' ;;
    *'"click"'*)
      asked=$id
      say '{"id":"card","method":"mcpServer/elicitation/request","params":{"message":"Allow Codex to use TextEdit?","requestedSchema":{"properties":{"persist":{"enum":["always","session"]}}},"_meta":{"tool_title":"TextEdit","tool_params":{"app":"TextEdit"}}}}' ;;
    *'"action":"accept"'*) id=$asked; text clicked ;;
    *'"action":"decline"'*) id=$asked; text 'not approved' '' true ;;
  esac
done
echo over >> "$here/told""#;

/// The programs of OpenAI as they are on a Mac.
struct Mac(PathBuf);

impl Mac {
    fn new(folder: &Folder) -> Self {
        let here = folder.path().join("openai");
        script(&here.join("codex"), &format!("here='{}'; picture={PICTURE}{CODEX}", sh(&here)));
        Self(here)
    }

    /// What Boite is told to find, with `more` of it.
    fn env(&self, more: Value) -> [(&'static str, String); 1] {
        let codex = self.0.join("codex");
        let mut mac = json!({ "codex": codex, "app": self.0, "client": self.0.join("client"), "home": self.0 });
        mac.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
        [("BOITE_COMPUTER_USE", json!({ "version": "codex-cli 0.0.0", "parts": { "macos": mac } }).to_string())]
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn told(&self) -> Vec<String> {
        lines(&self.0.join("told"))
    }

    /// The methods and answers it was told, in their order.
    fn heard(&self) -> Vec<Value> {
        self.told().iter().filter_map(|line| serde_json::from_str(line).ok()).collect()
    }

    fn methods(&self) -> Vec<String> {
        let method = |told: &Value| told["method"].as_str().unwrap_or("an answer").to_string();
        self.heard().iter().map(method).collect()
    }

    /// The folder it was started for.
    fn place(&self) -> PathBuf {
        let home = self.told().iter().rev().find_map(|line| line.strip_prefix("home ").map(PathBuf::from));
        home.unwrap().parent().unwrap().into()
    }

    async fn is_over(&self) {
        soon("it ends", async || self.told().last().is_some_and(|line| line == "over")).await;
    }
}

#[tokio::test]
async fn each_command_is_a_tool_and_a_person_allows_each_program() {
    let folder = Folder::new();
    let mac = Mac::new(&folder);
    let (mut core, thread) = begun(&folder, mac.env(json!({}))).await;
    let said = ran(&mut core, thread, &["status", "help"]).await;
    holds(
        &said,
        &[
            "backend: Codex Computer Use (macOS, codex-cli 0.0.0)\nbroker: starts with the first command",
            "backend: Codex Computer Use (macOS)",
        ],
    );
    assert!(mac.told().is_empty(), "nothing starts before the first command");

    let did = core.ask::<ComputerUse>(asks(thread, "list_apps", json!({}))).await;
    assert_eq!((&*did.text, did.platform, did.is_error), ("TextEdit\nCalculator", System::Macos, false));
    assert_eq!(mac.methods(), ["initialize", "initialized", "thread/start", "mcpServer/tool/call"]);
    let heard = mac.heard();
    assert_eq!(
        (&heard[2]["params"]["ephemeral"], &heard[2]["params"]["approvalPolicy"]),
        (&json!(true), &json!("never"))
    );
    let call = &heard[3]["params"];
    assert_eq!([&call["server"], &call["tool"], &call["threadId"]], ["computer-use", "list_apps", "its-thread"]);
    let settings = fs::read_to_string(mac.0.join("settings")).unwrap();
    holds(&settings, &["features.shell_tool=false", "model=\"direct-disabled\"", "args = [\"mcp\"]"]);
    let place = mac.place();
    assert!(place.starts_with(folder.data()), "it has a folder of its own: {place:?}");

    // A picture is a file, and no text says what is in it.
    let Did { text, images, .. } = core.ask::<ComputerUse>(asks(thread, "get_app_state", json!({ "app": "A" }))).await;
    assert_eq!((&*text, images.len(), &*images[0].mime_type), ("3 button Seven", 1, "image/png"));
    assert!(images[0].path.starts_with(folder.data().join("computer-use").join(thread.to_string())));
    assert!(image::open(&images[0].path).is_ok());
    let said = ran(&mut core, thread, &["app-state --app Calculator", "app-state --app Calculator --json"]).await;
    holds(&said, &["3 button Seven\nimage: ", "\"mimeType\":\"image/png\""]);
    assert!(!said.contains(&PICTURE[..24]), "{said}");

    // Without a turn nobody would see the card.
    let click = json!({ "app": "TextEdit", "element_index": "3" });
    let why = refused(&core, thread, "click", click).await;
    assert!(why.contains("no turn of this conversation runs"), "{why}");
    let turn = core.prompt(thread, "/run boite desktop click --app TextEdit @3").await;
    let card = core.decide(Decision::Allow).await;
    assert_eq!(card.tool_name, "mcp:computer-use");
    let shown = json!({ "message": "Allow Codex to use TextEdit?", "tool_title": "TextEdit", "tool_params": { "app": "TextEdit" } });
    assert_eq!(json!(card.input), shown);
    core.finished(turn.id).await;
    holds(&core.last_words(thread).await, &["clicked\napprovals asked: 1"]);
    let yes = |told: &Value| told["result"] == json!({ "action": "accept", "content": { "persist": "session" } });
    assert!(mac.heard().iter().any(yes));
    let turn = core.prompt(thread, "/run boite desktop click --app TextEdit @3").await;
    core.decide(Decision::Deny).await;
    core.finished(turn.id).await;
    holds(&core.last_words(thread).await, &["Codex Computer Use click failed: the owner declined the approval card"]);

    let sideways = json!({ "app": "A", "element_index": "1", "direction": "sideways" });
    let why = core.refused::<ComputerUse>(asks(thread, "scroll", sideways)).await;
    assert_eq!(why.code, code::INVALID_PARAMS);
    assert!(why.message.contains("arguments.direction"), "{}", why.message);
    assert_eq!(acting(&core, thread).await.unwrap().calls, 7);
    assert!(core.call::<Stop>(ThreadParams { thread_id: thread }).await.stopped);
    mac.is_over().await;
    let over = mac.heard().into_iter().rfind(|told| told["method"] == "command/exec").unwrap();
    assert_eq!(over["params"]["command"][1], "turn-ended");
    assert_eq!(over["params"]["env"], json!({ "CODEX_HOME": mac.0 }));
    assert!(acting(&core, thread).await.is_none());
    assert!(!place.exists(), "its folder goes with it");
    core.stop().await;
}

#[tokio::test]
async fn the_mouse_is_given_back_before_anything_else_acts() {
    for (fails, expected) in
        [("1", "TextEdit"), ("2", "did not end its last turn: command/exec: the app-server refused: busy")]
    {
        let folder = Folder::new();
        let mac = Mac::new(&folder);
        mac.write("fails", fails);
        let (mut core, thread) = begun(&folder, mac.env(json!({}))).await;
        ran(&mut core, thread, &["list-apps"]).await;
        soon("the turn of the agent ends it", async || mac.methods().last().is_some_and(|last| last == "command/exec"))
            .await;
        let said = ran(&mut core, thread, &["list-apps"]).await;
        holds(&said, &[expected]);
        let heard = mac.heard();
        let acts: Vec<_> = heard.iter().skip(3).map(|told| (&told["method"], &told["params"])).collect();
        assert_eq!((acts[1].0, acts[1]), (&json!("command/exec"), acts[2]), "the same turn ends");
        assert_eq!(acts.get(3).is_some_and(|act| act.0 == "mcpServer/tool/call"), fails == "1");
        core.stop().await;
    }
}

#[tokio::test]
async fn what_a_person_always_allows_is_asked_once() {
    let folder = Folder::new();
    let mac = Mac::new(&folder);
    let (mut core, thread) = begun(&folder, mac.env(json!({}))).await;
    let click = "/run boite desktop click --app TextEdit @3";
    let turn = core.prompt(thread, click).await;
    let card = core.hear::<Requested>(|_| true).await.0;
    core.ask::<Answer>(json!({ "requestId": card.id, "decision": "allow", "always": true })).await;
    core.finished(turn.id).await;
    let before = core.last_words(thread).await;
    core.turn(thread, click).await;
    assert_eq!((core.last_words(thread).await, before.contains("clicked")), (before, true));
    let all = core.messages(thread).await.into_iter().flat_map(|message| message.parts);
    let cards = all.filter(|part| matches!(part.read(), Ok(Part::Permission { .. }))).count();
    assert_eq!(cards, 1, "the first click had one");

    // Another mode is another answer to what may run.
    core.change(thread, json!({ "permissionMode": "acceptEdits" })).await;
    let turn = core.prompt(thread, click).await;
    core.decide(Decision::Allow).await;
    core.finished(turn.id).await;
    core.stop().await;
}

#[tokio::test]
async fn one_command_acts_at_a_time() {
    let folder = Folder::new();
    let mac = Mac::new(&folder);
    let (mut core, thread) = begun(&folder, mac.env(json!({}))).await;
    let turn = core.prompt(thread, "/run boite desktop click --app TextEdit @3").await;
    let card = core.hear::<Requested>(|_| true).await.0;
    let why = refused(&core, thread, "list_apps", json!({})).await;
    assert!(why.ends_with("another Codex Computer Use command of this conversation is still running"), "{why}");
    core.allow(card.id).await;
    core.finished(turn.id).await;
    holds(&core.last_words(thread).await, &["clicked"]);
    core.stop().await;
    mac.is_over().await;
}

#[tokio::test]
async fn one_that_is_no_longer_wanted_does_not_act() {
    let folder = Folder::new();
    let mac = Mac::new(&folder);
    let (core, thread) = begun(&folder, mac.env(json!({}))).await;
    let begins = async |count: usize| {
        let started = async || mac.told().iter().filter(|line| line.starts_with("home ")).count() == count;
        soon("it starts", started).await;
    };
    let stop = async || core.call::<Stop>(ThreadParams { thread_id: thread }).await;
    let off = async || core.set(json!({ "codexComputerUse": false })).await;
    mac.write("slow", "");
    let (why, ()) = tokio::join!(refused(&core, thread, "list_apps", json!({})), async {
        begins(1).await;
        stop().await;
    });
    assert_eq!(why, "Codex Computer Use was stopped while it started");
    let (why, ()) = tokio::join!(refused(&core, thread, "list_apps", json!({})), async {
        begins(2).await;
        off().await;
    });
    assert_eq!(why, "Codex Computer Use was stopped while it started");
    assert!(!mac.methods().iter().any(|method| method == "mcpServer/tool/call"));

    // One that acts already ends too.
    fs::remove_file(mac.0.join("slow")).unwrap();
    core.set(json!({ "codexComputerUse": true })).await;
    core.ask::<ComputerUse>(asks(thread, "list_apps", json!({}))).await;
    off().await;
    mac.is_over().await;
    assert_eq!(status(&core, thread).await.backend, Backend::AgentDesktop);
    core.stop().await;
}

#[tokio::test]
async fn a_model_that_begins_to_work_in_it_ends_it() {
    let folder = Folder::new();
    let mac = Mac::new(&folder);
    // An older ChatGPT has the app inside, where its own client does not look.
    let (core, thread) = begun(&folder, mac.env(json!({ "home": null }))).await;
    core.ask::<ComputerUse>(asks(thread, "list_apps", json!({}))).await;
    let place = mac.place();
    let link = place.join("turn-ended-home/computer-use").join(mac.0.file_name().unwrap());
    assert_eq!(host::real(link).unwrap(), host::real(&mac.0).unwrap());
    let why = refused(&core, thread, "press_key", json!({ "app": "TextEdit", "key": "Return" })).await;
    assert!(why.contains("model-turn activity (turn/started)"), "{why}");
    soon("it is gone", async || acting(&core, thread).await.is_none() && !place.exists()).await;
    assert!(mac.0.exists(), "only the link goes");
    core.stop().await;
}

#[tokio::test]
async fn a_policy_that_forbids_desktops_ends_it() {
    let folder = Folder::new();
    let mac = Mac::new(&folder);
    let file = folder.path().join("policy.json");
    let [found] = mac.env(json!({}));
    let env = [found, ("BOITE_POLICY_FILE", file.to_string_lossy().into_owned())];
    let (core, thread) = begun(&folder, env).await;
    core.ask::<ComputerUse>(asks(thread, "list_apps", json!({}))).await;
    fs::write(&file, r#"{ "agentDesktop": false }"#).unwrap();
    let forbidden = "the policy of your organization turns it off, rule agentDesktop";
    let why = refused(&core, thread, "list_apps", json!({})).await;
    assert_eq!(why, format!("no Codex Computer Use: {forbidden}"));
    mac.is_over().await;
    let status = status(&core, thread).await;
    assert_eq!(status.backend, Backend::AgentDesktop);
    assert_eq!(status.computer_use.unwrap().support.reason.as_deref(), Some(forbidden));
    core.stop().await;
}
