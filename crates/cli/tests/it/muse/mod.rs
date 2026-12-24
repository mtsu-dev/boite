//! Muse Code: a small host of ours that says what `muse serve` says, and the real one with a model of ours behind it.

mod real;

use crate::core::{Core, Folder, script, soon};
use api::{
    AccountId, Empty,
    accounts::{self, AccountStatus, Login, LoginState},
    composer::Prepare,
    messages::{Decision, Part},
    permissions,
    projects::Drafts,
    providers::{Probe, ProbeParams},
    threads::Create,
    turns::TurnStatus,
};
use serde_json::json;
use std::{env::consts::EXE_SUFFIX, fs};

/// Where Muse puts itself.
const BIN: &str = if cfg!(windows) { "home/AppData/Local/Programs/muse" } else { "home/.local/bin" };

/// Puts a release of Muse in the home of the test, beside a launcher that is not to be started.
fn install(folder: &Folder, release: &str, text: &str) {
    let bin = folder.path().join(BIN);
    let launcher = script(&bin.join("muse"), "exit 1");
    if cfg!(windows) {
        fs::rename(launcher, bin.join("muse.cmd")).unwrap();
    }
    script(&bin.join(format!("muse-bin-{release}")), text);
    fs::write(bin.join(".muse-version"), format!("{release}\n")).unwrap();
}

/// `muse serve`, for one conversation. A prompt that ends in `write` asks first, one in `rule` asks for what
/// a rule then allows, one in `wait` waits to be stopped.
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
                *'write"'*)
                    speak 1 "I ask."
                    note approval/requested '"approvalId":"a","currentRequirementId":{"sourceIndex":0},
                        "availableChoices":[{"choiceId":"yes","decision":"approved","scope":"once"}],
                        "subject":{"kind":"fileAccess","path":"a.txt","access":"write"}' | tr -d '\n'
                    echo ;;
                *'rule"'*)
                    note approval/requested '"approvalId":"r","currentRequirementId":{"sourceIndex":0},"availableChoices":[],
                        "subject":{"kind":"shell","command":"ls"}' | tr -d '\n'
                    echo
                    note approval/resolved '"approvalId":"r","decision":"approvedForSession"'
                    speak 1 "Allowed."; finish completed ;;
                *'wait"'*) speak 1 "I wait." ;;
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

/// An account of it that listed its models.
async fn sign_in(core: &mut Core) -> AccountId {
    let params = json!({ "providerId": "muse", "label": "Mine" });
    let account = core.ask::<accounts::Add>(params).await;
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
    account.id
}

/// Its session is open while the first message is written, and is the one that reads it.
#[tokio::test]
async fn a_session_is_open_before_the_first_prompt() {
    let folder = Folder::new();
    install(&folder, "1.4.14-R1", HOST);
    let mut core = Core::start(&folder).await;
    let account = sign_in(&mut core).await;
    let drafts = core.call::<Drafts>(Empty {}).await.id;
    let choice = json!({
        "projectId": drafts, "providerId": "muse", "accountId": account, "preparationId": "with-a-session",
    });
    let file = folder.path().join("home/heard");
    fs::remove_file(&file).unwrap();
    let heard = || fs::read_to_string(&file).unwrap_or_default();
    core.ask::<Prepare>(choice.clone()).await;
    let begun = "initialize\ninitialized\nsession/start\nmodel/list\n";
    soon("its session is open", async || heard() == begun).await;
    let thread = core.ask::<Create>(choice).await.read().unwrap().id;
    core.subscribe(thread).await;
    let turn = core.prompt(thread, "Good morning").await;
    core.done(turn.id).await;
    assert_eq!(core.last_words(thread).await, "Fine.");
    assert!(heard().starts_with(&format!("{begun}turn/start\n")), "{}", heard());
    core.stop().await;
}

#[tokio::test]
async fn the_whole_way_with_a_muse_of_this_test() {
    let folder = Folder::new();
    install(&folder, "1.4.14-R1", HOST);
    let mut core = Core::start(&folder).await;
    sign_in(&mut core).await;
    let started = fs::read_to_string(folder.path().join("home/started")).unwrap();
    assert!(started.contains(" --no-session-log --disable-write --disable-shell"), "{started}");

    let thread = core.thread_with(&folder, "muse").await;
    let turn = core.prompt(thread.id, "write").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    core.crash().await;
    let mut core = Core::start(&folder).await;
    core.subscribe(thread.id).await;
    core.allow(asked.id).await;
    core.done(turn.id).await;
    let shown = core.parts(thread.id).await;
    let [Part::Text(first), Part::Permission { .. }, Part::Tool(call), Part::Text(last)] = &shown[..] else {
        panic!("{shown:?}")
    };
    assert_eq!((&*first.text, &*call.name, &*last.text), ("I ask.", "write_file", "Written."));

    let turn = core.prompt(thread.id, "rule").await;
    core.done(turn.id).await;
    let shown = core.parts(thread.id).await;
    let by_rule = shown.iter().rev().find_map(|part| match part {
        Part::Permission { decision, unanswered, .. } => Some((*decision, *unanswered)),
        _ => None,
    });
    assert_eq!(by_rule, Some((Some(Decision::Allow), None)), "{shown:?}");

    let turn = core.prompt(thread.id, "wait").await;
    core.writes().await;
    assert_eq!(core.stop_turn(&turn).await.status, TurnStatus::Stopped);
    core.stop().await;

    // Another release takes the place of the one that was found, while the core runs.
    let mut core = Core::start(&folder).await;
    // What runs on Windows can have another name, and cannot go.
    let old = folder.path().join(format!("{BIN}/muse-bin-1.4.14-R1{EXE_SUFFIX}"));
    fs::rename(old, folder.path().join("old")).unwrap();
    install(&folder, "1.4.15-R1", HOST);
    core.subscribe(thread.id).await;
    let turn = core.prompt(thread.id, "go on").await;
    core.done(turn.id).await;
    assert_eq!(core.last_words(thread.id).await, "Fine.");
    let read = |name: &str| fs::read_to_string(folder.path().join("home").join(name)).unwrap();
    assert!(read("heard").contains("turn/interrupt\ninitialize\ninitialized\nsession/resume\n"), "{}", read("heard"));
    let started = read("started");
    let last = "muse-bin-1.4.15-R1 serve --trust-workspace -c run.reminder_roster={}";
    assert!(started.trim_end().ends_with(last), "{started}");
    core.stop().await;
}
