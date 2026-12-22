//! Muse Code: a small host of ours that says what `muse serve` says, and the real one with a model of ours behind it.

use crate::{
    core::{Core, Folder, words},
    stage::{Line, Say, Stage},
};
use api::{
    ThreadId, TurnId,
    accounts::{self, AccountStatus, Login, LoginState},
    branches::Memory,
    messages::{self, Decision, Part, Role, Tool, ToolStatus},
    permissions,
    providers::{Probe, ProbeParams},
    questions, settings,
    threads::{self, PermissionMode, Thread},
    turns::{self, Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};

/// Puts a release of Muse in the home of the test, beside a launcher that is not to be started.
fn install(folder: &Folder, release: &str, script: &str) {
    let bin = folder.path().join("home/.local/bin");
    fs::create_dir_all(&bin).unwrap();
    for (name, script) in [("muse".to_string(), "exit 1"), (format!("muse-bin-{release}"), script)] {
        fs::write(bin.join(&name), format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(bin.join(name), PermissionsExt::from_mode(0o755)).unwrap();
    }
    fs::write(bin.join(".muse-version"), format!("{release}\n")).unwrap();
}

async fn change(core: &Core, thread: ThreadId, change: Value) {
    let mut params = change;
    params["threadId"] = json!(thread);
    core.call::<threads::Update>(serde_json::from_value(params).unwrap()).await;
}

async fn subscribe(core: &Core, thread: ThreadId) {
    core.call::<threads::Subscribe>(threads::ThreadParams { thread_id: thread }).await;
}

async fn parts(core: &Core, thread: ThreadId) -> Vec<Part> {
    let messages = core.messages(thread).await;
    messages.last().unwrap().parts.iter().map(|part| part.read().unwrap()).collect()
}

fn tools(parts: Vec<Part>) -> Vec<Tool> {
    let tool = |part| if let Part::Tool(tool) = part { Some(tool) } else { None };
    parts.into_iter().filter_map(tool).collect()
}

async fn done(core: &mut Core, turn: TurnId) -> Turn {
    let turn = core.finished(turn).await;
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Done, None));
    turn
}

/// Muse has begun to write.
async fn writes(core: &mut Core) {
    core.hear::<messages::PartChanged>(|part| matches!(part.part.read(), Ok(Part::Text(_)))).await;
}

async fn stop(core: &mut Core, turn: &Turn) {
    let params = turns::StopParams { thread_id: turn.thread_id, expected_turn_id: Some(turn.id) };
    core.call::<turns::Stop>(params).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Stopped);
}

async fn decide(core: &mut Core, decision: Decision) {
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    core.call::<permissions::Answer>(permissions::AnswerParams { request_id: asked.id, decision, always: false }).await;
}

/// `muse serve`, for one conversation. A prompt with `write` asks first, and one with `wait` waits to be stopped.
const HOST: &str = r#"
if [ "$1" = login ]; then
    echo "Open https://muse.example/device?code=AB-12"
    read -r _
    mkdir -p "$XDG_CONFIG_HOME/muse"
    echo '{}' > "$XDG_CONFIG_HOME/muse/auth.json"
    exit
fi
echo "$0 $*" >> "$HOME/started"
text() { rest=${line#*\"$1\":\"}; echo "${rest%%\"*}"; }
say() { printf '{"jsonrpc":"2.0",%s}\n' "$1"; }
answer() { rest=${line#*\"id\":}; say "\"id\":${rest%%,*},\"result\":$1"; }
note() { say "\"method\":\"$1\",\"params\":{\"sessionId\":\"s\",\"turnId\":\"$turn\",$2}"; }
finish() { note turn/completed "\"terminal\":\"$1\""; }
speak() { note item/completed "\"item\":{\"kind\":\"agentMessage\",\"itemId\":\"$turn$1\",\"text\":\"$2\"}"; }
while read -r line; do
    method=$(text method)
    echo "$method" >> "$HOME/heard"
    case "$method" in
        initialize) answer '{"schema":{"version":1}}' ;;
        session/start | session/resume)
            answer '{"session":{"sessionId":"s","modelId":"muse-one","approvalMode":{"mode":"promptUnmatched"}}}' ;;
        model/list) answer '{"models":[{"modelId":"muse-one","displayLabel":"Muse One","providerId":"meta"}]}' ;;
        turn/start)
            turn=$(text commandId)
            answer "{\"turnId\":\"$turn\",\"disposition\":\"started\"}"
            note turn/started '"startedAtMs":1'
            case "$line" in
                *write*)
                    speak 1 "I ask."
                    note approval/requested '"approvalId":"a","currentRequirementId":{"sourceIndex":0},
                        "availableChoices":[{"choiceId":"yes","decision":"approved","scope":"once"}],
                        "subject":{"kind":"fileAccess","path":"a.txt","access":"write"}' | tr -d '\n'
                    echo ;;
                *wait*) speak 1 "I wait." ;;
                *) speak 1 "Fine."; finish completed ;;
            esac ;;
        approval/decide)
            answer '{}'
            note approval/resolved '"approvalId":"a"'
            note item/completed '"item":{"kind":"toolCall","itemId":"c","tool":"write_file","status":"completed",
                "args":"{\"path\":\"a.txt\"}","visibleOutput":"written"}' | tr -d '\n'
            echo
            speak 2 "Written."
            finish completed ;;
        turn/interrupt) answer '{}'; finish cancelled ;;
    esac
done"#;

#[tokio::test]
async fn the_whole_way_with_a_muse_of_this_test() {
    let folder = Folder::new();
    install(&folder, "1.4.14-R1", HOST);
    let mut core = Core::start(&folder).await;
    let params = accounts::AddParams { provider_id: "muse".into(), label: "Mine".into(), use_default_location: false };
    let account = core.call::<accounts::Add>(params).await;
    let of = || accounts::Named { account_id: account.id };
    core.call::<accounts::SignIn>(of()).await;
    let link = Some("https://muse.example/device?code=AB-12");
    core.hear::<Login>(|login| login.url.as_deref() == link).await;
    core.call::<accounts::SignInInput>(accounts::InputParams { account_id: account.id, text: "ok".into() }).await;
    core.hear::<accounts::Updated>(|event| event.0.status == AccountStatus::Ok).await;
    core.hear::<Login>(|login| login.state == LoginState::Done).await;
    let probe = json!({ "providerId": "muse", "accountId": account.id });
    let probe: ProbeParams = serde_json::from_value(probe).unwrap();
    let models = core.call::<Probe>(probe).await.models.read().unwrap();
    assert_eq!(models.iter().map(|model| &*model.name).collect::<Vec<_>>(), ["Muse default", "Muse One"]);

    let thread = core.thread_with(&folder, "muse").await;
    let turn = core.prompt(thread.id, "write").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    core.crash().await;
    let mut core = Core::start(&folder).await;
    subscribe(&core, thread.id).await;
    let answer = permissions::AnswerParams { request_id: asked.id, decision: Decision::Allow, always: false };
    core.call::<permissions::Answer>(answer).await;
    done(&mut core, turn.id).await;
    let shown = parts(&core, thread.id).await;
    let [Part::Text(first), Part::Permission { .. }, Part::Tool(call), Part::Text(last)] = &shown[..] else {
        panic!("{shown:?}")
    };
    assert_eq!((&*first.text, &*call.name, &*last.text), ("I ask.", "write_file", "Written."));

    let turn = core.prompt(thread.id, "wait").await;
    writes(&mut core).await;
    stop(&mut core, &turn).await;
    core.stop().await;

    // Another release takes the place of the one that was found, while the core runs.
    let mut core = Core::start(&folder).await;
    fs::remove_file(folder.path().join("home/.local/bin/muse-bin-1.4.14-R1")).unwrap();
    install(&folder, "1.4.15-R1", HOST);
    subscribe(&core, thread.id).await;
    let turn = core.prompt(thread.id, "go on").await;
    done(&mut core, turn.id).await;
    assert_eq!(core.last_words(thread.id).await, "Fine.");
    let read = |name: &str| fs::read_to_string(folder.path().join("home").join(name)).unwrap();
    assert!(read("heard").contains("turn/interrupt\ninitialize\ninitialized\nsession/resume\n"), "{}", read("heard"));
    let started = read("started");
    let last = "muse-bin-1.4.15-R1 serve --trust-workspace -c run.reminder_roster={}";
    assert!(started.trim_end().ends_with(last), "{started}");
    core.stop().await;
}

/// The real Muse in folders of its own, and the model it asks.
struct Set {
    folder: Folder,
    stage: Stage,
}

impl Set {
    /// Nothing where Muse is not installed: its tests have nothing to say there.
    async fn open(script: impl IntoIterator<Item = Line>) -> Option<Self> {
        let release = host::locate("muse").and_then(|launcher| {
            let release = fs::read_to_string(launcher.with_file_name(".muse-version")).ok()?.trim().to_string();
            Some((launcher.with_file_name(format!("muse-bin-{release}")), release))
                .filter(|(program, _)| program.is_file())
        });
        let Some((program, release)) = release else {
            eprintln!("skipped: muse is not installed");
            return None;
        };
        let (folder, stage) = (Folder::new(), Stage::open(script).await);
        // The key takes the place of an account, and nothing leaves this machine. In a window this small, Muse makes
        // room when it is told to.
        let limit = "context_compaction.provider_context_limit_tokens=60000";
        let script = format!(
            "export META_API_KEY=key HTTPS_PROXY=http://127.0.0.1:9\nexec '{}' \"$@\" -c {limit}",
            program.display()
        );
        install(&folder, &release, &script);
        let settings = json!({ "schema_version": 1, "model": "muse-one",
            "endpoint_transport": { "base_url": format!("{}/v1", stage.url), "auth": "bearer" } });
        fs::create_dir_all(folder.path().join("home/.config/muse")).unwrap();
        fs::write(folder.path().join("home/.config/muse/settings.json"), settings.to_string()).unwrap();
        Some(Self { folder, stage })
    }

    async fn core(&self) -> Core {
        let core = Core::start(&self.folder).await;
        let ready = json!({ "warmProcessMinutes": 5 });
        core.call::<settings::Set>(serde_json::from_value(ready).unwrap()).await;
        core
    }

    /// A conversation in this mode.
    async fn thread(&self, core: &Core, mode: PermissionMode) -> Thread {
        let thread = core.thread_with(&self.folder, "muse").await;
        change(core, thread.id, json!({ "permissionMode": mode })).await;
        thread
    }

    /// The process that has the conversation, as the journal knows it.
    fn process(&self) -> Value {
        let run = self.folder.journal().query_row("SELECT data FROM runs", (), |row| row.get::<_, String>(0)).unwrap();
        serde_json::from_str::<Value>(&run).unwrap()["child"].clone()
    }

    /// What the model was sent last.
    fn heard(&self) -> String {
        self.stage.asked().last().unwrap()["input"].to_string()
    }
}

fn shell(command: &str) -> Say {
    Say::Call("bash", json!({ "command": command, "description": "Try." }))
}

/// Muse asks before it writes there, whatever it may do in the rest of the project.
fn protected(text: &str) -> Say {
    Say::Call("write_file", json!({ "path": ".git/config", "content": text }))
}

#[tokio::test]
async fn a_turn_shows_what_muse_did() {
    let script = [
        vec![Say::Think("Let me look."), Say::Text("I look."), shell("echo out")],
        vec![Say::Text("It says out.")],
        vec![Say::Text("A picture.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::BypassPermissions).await;

    let turn = core.prompt(thread.id, "look").await;
    let used = done(&mut core, turn.id).await.usage.unwrap();
    assert_eq!((used.input_tokens, used.cache_read_tokens, used.output_tokens), (2000, 400, 100));
    let shown = parts(&core, thread.id).await;
    let [Part::Thinking(thought), Part::Text(first), Part::Tool(call), Part::Text(last)] = &shown[..] else {
        panic!("{shown:?}")
    };
    assert_eq!((&*thought.text, &*first.text, &*last.text), ("Let me look.", "I look.", "It says out."));
    assert_eq!((&*call.name, call.status, call.exit_code), ("Bash", ToolStatus::Done, Some(0)));
    assert_eq!(call.output.as_deref(), Some("out\n"));
    assert_eq!(core.open(thread.id).await["context"]["tokens"], 1250);

    // The same conversation, in another process.
    core.stop().await;
    let mut core = set.core().await;
    subscribe(&core, thread.id).await;
    let image = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": null });
    let params = json!({ "threadId": thread.id, "prompt": "and this?", "attachments": [image] });
    let turn = core.call::<turns::Start>(serde_json::from_value(params).unwrap()).await;
    done(&mut core, turn.id).await;
    let heard = set.heard();
    let told = ["I look.", "It says out.", "and this?", "data:image/png;base64,"];
    assert!(told.iter().all(|it| heard.contains(it)), "{heard}");
    core.stop().await;
}

const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[tokio::test]
async fn muse_asks_and_changes_its_ways() {
    let question = json!({ "questions": [{ "id": "pick", "header": "Pick", "question": "Which one?",
        "options": [{ "label": "A", "description": "a" }, { "label": "B", "description": "b" }],
        "selection": { "mode": "single" } }] });
    let script = [
        vec![protected("one\n")],
        vec![protected("two\n")],
        vec![Say::Call("request_user_input", question)],
        vec![Say::Text("As you like.")],
        vec![protected("three\n")],
        vec![Say::Text("Again.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    let config = set.folder.path().join("project/.git/config");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let turn = core.prompt(thread.id, "ask").await;
    decide(&mut core, Decision::Allow).await;
    decide(&mut core, Decision::Deny).await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    assert_eq!(asked.text, "Which one?");
    let answer = questions::QuestionAnswer { option_ids: vec![asked.options[1].id.clone()], text: None, value: None };
    core.call::<questions::Answer>(questions::AnswerParams { thread_id: thread.id, question_id: asked.id, answer })
        .await;
    done(&mut core, turn.id).await;
    let calls = tools(parts(&core, thread.id).await);
    let calls = calls.iter().map(|call| (&*call.name, call.status)).collect::<Vec<_>>();
    assert_eq!(calls, [("write_file", ToolStatus::Done), ("write_file", ToolStatus::Denied)]);
    assert_eq!(fs::read_to_string(&config).unwrap(), "one\n");

    let process = set.process();
    let to = PermissionMode::AcceptEdits;
    change(&core, thread.id, json!({ "permissionMode": to, "model": "muse-two", "effort": "low" })).await;
    let turn = core.prompt(thread.id, "again").await;
    decide(&mut core, Decision::Allow).await;
    done(&mut core, turn.id).await;
    assert_eq!(fs::read_to_string(&config).unwrap(), "three\n", "a protected file is no edit like another");
    let asked = set.stage.asked().pop().unwrap();
    assert_eq!((&asked["model"], &asked["reasoning"]["effort"]), (&json!("muse-two"), &json!("low")));
    assert_eq!(set.process(), process, "the process that was there goes on");
    core.stop().await;
}

#[tokio::test]
async fn muse_can_be_stopped_and_steered() {
    let script = [
        vec![Say::Text("One "), Say::Wait(Duration::from_secs(60)), Say::Text("two.")],
        vec![shell("until [ -e go ]; do sleep 0.02; done; echo went")],
        vec![Say::Text("Fine.")],
        vec![Say::Text("One "), Say::Wait(Duration::from_millis(1500)), Say::Text("two.")],
        vec![Say::Text("Hurried.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::BypassPermissions).await;
    let turn = core.prompt(thread.id, "count").await;
    writes(&mut core).await;
    stop(&mut core, &turn).await;
    let process = set.process();
    let steer = async |core: &Core, turn: &Turn, prompt: &str| {
        let steer = json!({ "threadId": thread.id, "turnId": turn.id, "prompt": prompt, "clientRequestId": prompt });
        assert!(core.call::<turns::Steer>(serde_json::from_value(steer).unwrap()).await.accepted);
    };

    let turn = core.prompt(thread.id, "wait").await;
    core.hear::<messages::PartChanged>(|part| matches!(part.part.read(), Ok(Part::Tool(_)))).await;
    steer(&core, &turn, "by the way").await;
    fs::write(set.folder.path().join("project/go"), "").unwrap();
    done(&mut core, turn.id).await;
    assert!(set.heard().contains("by the way"), "{}", set.heard());

    // Nothing is left to do in the turn: Muse starts another, which is the same for whoever waits.
    let turn = core.prompt(thread.id, "count").await;
    writes(&mut core).await;
    steer(&core, &turn, "hurry").await;
    done(&mut core, turn.id).await;
    let answer = core.messages(thread.id).await.into_iter().rfind(|said| said.head.role == Role::Assistant).unwrap();
    assert_eq!(words(&answer.parts), "One \n\ntwo.\n\nHurried.");
    assert!(set.heard().contains("hurry"), "{}", set.heard());
    assert_eq!(set.process(), process);
    core.stop().await;
}

#[tokio::test]
async fn a_turn_goes_on_when_the_core_does_not() {
    const TEXT: &str = "One two three four five six seven eight nine ten.";
    let script = [
        vec![protected("one\n")],
        vec![Say::Text("One two "), Say::Wait(Duration::from_millis(1500)), Say::Text(TEXT)],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    fs::create_dir_all(set.folder.path().join("project/.git")).unwrap();
    let turn = core.prompt(thread.id, "go").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    core.crash().await;

    let mut core = set.core().await;
    subscribe(&core, thread.id).await;
    let answer = permissions::AnswerParams { request_id: asked.id, decision: Decision::Allow, always: false };
    core.call::<permissions::Answer>(answer).await;
    writes(&mut core).await;
    core.crash().await;

    let mut core = set.core().await;
    subscribe(&core, thread.id).await;
    done(&mut core, turn.id).await;
    let shown = core.messages(thread.id).await;
    assert_eq!(words(&shown.last().unwrap().parts), format!("One two \n\n{TEXT}"), "every word, once");
    assert_eq!(set.stage.asked().len(), 2, "nothing was asked twice");
    core.stop().await;
}

#[tokio::test]
async fn muse_makes_room() {
    let script = ["Apricot noted.", "Blueberry noted.", "Cherry noted."].map(|text| vec![Say::Text(text)]);
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    for prompt in ["Buy an apricot", "Buy a blueberry"] {
        let turn = core.prompt(thread.id, prompt).await;
        done(&mut core, turn.id).await;
    }
    let compact = threads::CompactParams { thread_id: thread.id, expected_selection_version: None };
    let turn = core.call::<threads::Compact>(compact).await;
    done(&mut core, turn.id).await;
    let shown = parts(&core, thread.id).await;
    assert!(matches!(&shown[..], [Part::Compaction { pre_tokens: Some(_), .. }]), "{shown:?}");
    let turn = core.prompt(thread.id, "Buy a cherry").await;
    done(&mut core, turn.id).await;
    assert!(set.heard().contains("aside"), "what the stage says for a summary: {}", set.heard());
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_goes_back_and_one_it_lost_is_told_again() {
    let script = ["Apricot noted.", "Blueberry noted.", "Cherry noted.", "All noted."];
    let Some(set) = Set::open(script.map(|text| vec![Say::Text(text)])).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    for prompt in ["Buy an apricot", "Buy a blueberry"] {
        let turn = core.prompt(thread.id, prompt).await;
        done(&mut core, turn.id).await;
    }
    let prompts = core.said_by(Role::User, thread.id).await;
    assert_eq!(core.rewind(thread.id, prompts[1]).await.session, Memory::Native);
    let turn = core.prompt(thread.id, "Buy a cherry").await;
    done(&mut core, turn.id).await;
    let heard = set.heard();
    assert!(heard.contains("Apricot noted") && heard.contains("Buy a cherry"), "{heard}");
    assert!(!heard.contains("lueberry"), "{heard}");
    core.stop().await;

    set.folder.lose("00000000-0000-7000-8000-000000000000");
    let mut core = set.core().await;
    subscribe(&core, thread.id).await;
    let turn = core.prompt(thread.id, "What do I buy?").await;
    done(&mut core, turn.id).await;
    let heard = set.heard();
    assert!(heard.contains("Buy an apricot") && heard.contains("Cherry noted."), "{heard}");
    core.stop().await;
}

#[tokio::test]
async fn a_failure_says_what_muse_says() {
    let script = [vec![Say::Fail(401, "Incorrect API key provided")], vec![Say::Text("Back.")]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = set.thread(&core, PermissionMode::Default).await;
    let turn = core.prompt(thread.id, "try").await;
    let error = core.finished(turn.id).await.error.unwrap();
    assert!(error.ends_with("is signed out. Sign in again, then resume this conversation."), "{error}");
    let turn = core.prompt(thread.id, "try").await;
    done(&mut core, turn.id).await;
    assert_eq!(core.last_words(thread.id).await, "Back.");
    core.stop().await;
}

#[tokio::test]
async fn an_incognito_conversation_is_written_nowhere() {
    let script = ["Nice to meet you.", "You are Ada."].map(|text| vec![Say::Text(text)]);
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.incognito("muse").await;
    for prompt in ["My name is Ada", "Who am I?"] {
        let turn = core.prompt(thread.id, prompt).await;
        assert_eq!(core.finished(turn.id).await.error, None);
    }
    assert_eq!(set.heard().matches("My name is Ada").count(), 1);
    core.call::<threads::Remove>(threads::ThreadParams { thread_id: thread.id }).await;
    core.stop().await;
    assert_eq!(set.folder.holding("My name is Ada"), [""; 0].map(PathBuf::from));
}
