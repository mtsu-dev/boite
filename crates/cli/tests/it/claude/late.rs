//! How long it is waited for: a Claude Code that a few lines of shell play does not do what it should, and the limits of
//! the core are short.

use crate::{
    brain::told,
    core::{Core, Folder, runs, script, sh, soon},
    providers::describe,
};
use api::{
    ThreadId, agent, providers,
    turns::{Turn, TurnStatus},
};
use serde_json::json;
use std::{
    fs,
    time::{Duration, Instant},
};
use tokio::time::sleep;

/// The longest that anything is waited for, in milliseconds.
const PATIENCE: u64 = 1500;

/// What each part of the program does. It writes down whether it goes on with a conversation, what it is told, and
/// whether the one before it still runs.
#[derive(Clone, Copy)]
struct Plays {
    /// When it never begins, and what it does about being told to end.
    hangs: &'static str,
    trap: &'static str,
    /// What comes before it begins, once it has its prompt.
    first: &'static str,
    /// What it does when it is asked to go on with another model, which it refuses then.
    refuses: &'static str,
    /// What it does once nothing more comes.
    last: &'static str,
}

const PLAYS: Plays = Plays { hangs: "false", trap: ":", first: ":", refuses: "false", last: ":" };
const NEVER: &str = "while :; do sleep 0.05; done";

const PLAYED: &str = r#"all="$*" left=
case "$all" in *--max-turns*) exit 1;; *stream-json*) ;; *) exit 1;; esac
[ -e "NOTES.pid" ] && kill -0 "$(cat "NOTES.pid")" 2> /dev/null && echo 'beside another' >> "NOTES"
echo "$$" > "NOTES.pid"
kind=new
case "$all" in *--resume*) kind=resumed;; esac
echo "$kind" >> "NOTES"
says() { printf '{"type":"%s","session_id":"s1",%s}\n' "$1" "$2"; }
begins() { says system '"subtype":"init","model":"default","permissionMode":"default"'; }
ends() { says result '"subtype":"success","is_error":false,"result":""'; }
if HANGS; then
    trap 'TRAP' TERM
    while :; do sleep 0.05; done
fi
while read -r line; do
    case "$line" in
        *'"type":"user"'*)
            printf '%s\n' "$line" >> "NOTES.told"
            uuid=${line##*'"uuid":"'}
            says command_lifecycle '"state":"started","command_uuid":"'"${uuid%%'"'*}"'"'
            FIRST
            begins
            says assistant '"parent_tool_use_id":null,"message":{"id":"m1","role":"assistant","content":[{"type":"text","text":"The answer."}]}'
            ends
            continue;;
    esac
    id=${line##*'"request_id":"'}
    said='{"models":[{"value":"claude-played-1","displayName":"Played 1","description":""}]}'
    how=success
    case "$line" in *'"set_model"'*) REFUSES && how=error;; esac
    printf '{"type":"control_response","response":{"subtype":"%s","request_id":"%s","response":%s}}\n' "$how" "${id%%'"'*}" "$said"
done
LAST"#;

async fn played(plays: Plays) -> (Folder, Core, ThreadId) {
    let folder = Folder::new();
    let notes = sh(&folder.path().join("notes"));
    let Plays { hangs, trap, first, refuses, last } = plays;
    let parts =
        [("HANGS", hangs), ("TRAP", trap), ("FIRST", first), ("REFUSES", refuses), ("LAST", last), ("NOTES", &notes)];
    let text = parts.into_iter().fold(PLAYED.to_string(), |text, (name, part)| text.replace(name, part));
    let program = script(&folder.path().join("played"), &text);
    let file = [json!({ "kind": "file", "value": program })];
    let levels = json!({ "levels": [{ "id": "low", "label": "Low" }], "default": "low" });
    let named = json!({ "id": "named", "name": "Named", "effort": levels });
    describe(&folder, "played", json!(file), json!({ "protocol": "claude-sdk", "models": [named] }));
    let core = Core::start_with(&folder, [("BOITE_PATIENCE", PATIENCE.to_string())]).await;
    let thread = core.thread_with(&folder, "played").await.id;
    (folder, core, thread)
}

fn read(folder: &Folder, name: &str) -> Vec<String> {
    fs::read_to_string(folder.path().join(name)).unwrap_or_default().lines().map(String::from).collect()
}

fn process(folder: &Folder) -> u32 {
    read(folder, "notes.pid")[0].parse().unwrap()
}

fn is_done(turn: &Turn) {
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Done, None));
}

/// It runs for as long as it is waited for, and no longer.
async fn is_ended(process: u32, since: Instant) {
    assert!(runs(process), "it has a while");
    soon("it is ended", async || !runs(process)).await;
    assert!(since.elapsed() >= Duration::from_millis(PATIENCE - 500), "{:?}", since.elapsed());
}

#[tokio::test]
async fn another_one_is_told_what_was_said_when_it_does_not_start() {
    let (folder, mut core, thread) = played(Plays { hangs: r#"[ "$kind" = resumed ]"#, ..PLAYS }).await;
    is_done(&core.turn(thread, "The first question.").await);
    is_done(&core.turn(thread, "The second question.").await);
    assert_eq!(read(&folder, "notes"), ["new", "resumed", "new"], "each once the one before is gone");
    let told = read(&folder, "notes.told");
    let [_, again] = &told[..] else { panic!("{told:?}") };
    let all = ["The first question.", "The answer.", "The second question."];
    assert!(all.iter().all(|said| again.contains(said)), "{again}");
    assert_eq!(core.row(thread).await.session_generation, 1);
    assert_eq!(core.last_words(thread).await, "The answer.");
    core.stop().await;
}

#[tokio::test]
async fn another_one_is_told_what_was_said_when_it_only_complains_of_a_lost_conversation() {
    // As Claude Code does on Windows, where it can end before the line that says so has left it.
    let lost = r#"[ "$kind" = resumed ] && echo 'No conversation found with session ID: s1' >&2 && exit 1"#;
    let (folder, mut core, thread) = played(Plays { hangs: lost, ..PLAYS }).await;
    is_done(&core.turn(thread, "The first question.").await);
    is_done(&core.turn(thread, "The second question.").await);
    // One that was made ready before the second question can have died of it too.
    let started = read(&folder, "notes");
    assert!(started.contains(&"resumed".into()) && started.last().unwrap() == "new", "{started:?}");
    let told = read(&folder, "notes.told");
    assert!(told.last().unwrap().contains("The first question."), "{told:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_turn_whose_agent_does_not_start_twice_says_so() {
    let (folder, mut core, thread) = played(Plays { hangs: "true", ..PLAYS }).await;
    let turn = core.turn(thread, "hello").await;
    let why = "Claude Code did not start within 90 s";
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Error, Some(why)));
    assert_eq!(read(&folder, "notes"), ["new", "new"]);
    core.stop().await;
}

#[tokio::test]
async fn it_may_sum_up_for_longer_than_it_has_to_start() {
    let first = r#"[ "$kind" = resumed ] && {
        says system '"subtype":"status","status":"compacting"'
        sleep 2.5
        says system '"subtype":"status","status":null,"compact_result":"success"'
    }"#;
    let (folder, mut core, thread) = played(Plays { first, ..PLAYS }).await;
    is_done(&core.turn(thread, "The first question.").await);
    is_done(&core.turn(thread, "/compact").await);
    assert_eq!(read(&folder, "notes"), ["new", "resumed"]);
    assert_eq!(core.row(thread).await.session_generation, 0);
    core.stop().await;
}

/// A turn can be over before its files are copied, and a command waits for that copy with the agent that has it next.
#[tokio::test]
async fn it_waits_for_the_copy_of_an_earlier_turn() {
    let (folder, mut core, thread) = played(PLAYS).await;
    let (next, held) = (folder.path().join("next"), folder.path().join("held"));
    // The first copy from then on finds nothing out, and those after it are as fast as ever.
    let waits = format!(
        "case \"$*\" in *'stash list'*)
           mv '{next}' '{held}' 2> /dev/null && while [ -e '{held}' ]; do sleep 0.02; done;;
         esac",
        next = sh(&next),
        held = sh(&held),
    );
    let git = sh(&host::locate("git").unwrap());
    script(&folder.path().join("bin/git"), &format!("{waits}\nexec '{git}' \"$@\""));
    fs::write(&next, "").unwrap();
    is_done(&core.turn(thread, "The first question.").await);
    assert!(held.exists(), "its files are copied already");
    let turn = core.prompt(thread, "/compact").await;
    soon("another one is there", async || read(&folder, "notes").len() > 1).await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(read(&folder, "notes"), ["new", "resumed"]);
    assert_eq!(read(&folder, "notes.told").len(), 1, "it was told before the files were copied");
    fs::remove_file(&held).unwrap();
    is_done(&core.finished(turn.id).await);
    assert_eq!(read(&folder, "notes"), ["new", "resumed"]);
    core.stop().await;
}

/// It wakes up as it is told to end, and takes a while for that.
#[tokio::test]
async fn one_that_starts_too_late_is_gone_before_the_next_one() {
    let hangs = r#"[ ! -e "NOTES.once" ] && : > "NOTES.once""#;
    let (folder, mut core, thread) = played(Plays { hangs, trap: "begins; ends; sleep 0.5; exit 0", ..PLAYS }).await;
    is_done(&core.turn(thread, "hello").await);
    assert_eq!(read(&folder, "notes"), ["new", "new"]);
    assert_eq!(core.messages(thread).await.len(), 2, "the prompt and one answer");
    core.stop().await;
}

#[tokio::test]
async fn one_that_does_not_end_after_its_turn_is_ended() {
    let (folder, mut core, thread) = played(Plays { last: NEVER, ..PLAYS }).await;
    is_done(&core.turn(thread, "hello").await);
    is_ended(process(&folder), Instant::now()).await;
    core.stop().await;
}

#[tokio::test]
async fn one_that_does_not_end_after_it_listed_its_models_is_ended() {
    let last = "trap '' TERM; while :; do sleep 0.05; done";
    let (folder, core, thread) = played(Plays { last, ..PLAYS }).await;
    let account = core.row(thread).await.account_id;
    let asked = json!({ "providerId": "played", "accountId": account });
    let listed = core.ask::<providers::Probe>(asked).await.models.read().unwrap();
    assert!(listed.iter().any(|model| model.id == "claude-played-1"), "{listed:?}");
    is_ended(process(&folder), Instant::now()).await;
    core.stop().await;
}

/// What it takes is asked for the model it is on, and its list does not have what the file names.
#[tokio::test]
async fn an_agent_may_ask_for_a_model_that_only_the_file_names() {
    let first = r#"begins; while [ ! -e "NOTES.go" ]; do sleep 0.05; done"#;
    let (folder, mut core, thread) = played(Plays { first, ..PLAYS }).await;
    core.change(thread, json!({ "model": "claude-played-1" })).await;
    let turn = core.prompt(thread, "hello").await;
    soon("it works", async || !read(&folder, "notes.told").is_empty()).await;
    let asked = json!({ "threadId": thread, "model": "played/named", "effort": "low" });
    let pick = core.ask::<agent::SetModel>(asked).await.pick;
    assert_eq!((pick.model.as_deref(), pick.effort.as_deref()), (Some("named"), Some("low")));
    fs::write(folder.path().join("notes.go"), "").unwrap();
    is_done(&core.finished(turn.id).await);
    core.stop().await;
}

/// It may still tell of what it left running, once that is over.
#[tokio::test]
async fn an_agent_whose_work_is_over_has_a_while_to_say_so() {
    let folder = Folder::new();
    let mut core = Core::start_with(&folder, [("BOITE_PATIENCE", PATIENCE.to_string())]).await;
    let thread = core.thread(&folder).await.id;
    is_done(&core.turn(thread, "/forget 100 the build\nit is on its way").await);
    let count = |sql: &str| folder.journal().query_row(sql, (), |row| row.get::<_, i64>(0)).unwrap();
    let is_left = || count("SELECT count(*) FROM runs WHERE json_array_length(data, '$.background') > 0") > 0;
    soon("its work is over", async || !is_left()).await;
    let since = Instant::now();
    assert_eq!(count("SELECT count(*) FROM runs"), 1, "it is still there");
    soon("it ends", async || count("SELECT count(*) FROM runs") == 0).await;
    assert!(since.elapsed() >= Duration::from_millis(PATIENCE - 500), "{:?}", since.elapsed());
    core.stop().await;
}

/// Something it leaves running, and the end of that.
const BUILDS: &str = r#"says system '"subtype":"background_tasks_changed","tasks":[{"task_id":"b1","task_type":"local_bash","description":"Build it"}]'; left=yes"#;
const BUILT: &str = r#"says system '"subtype":"task_notification","task_id":"b1","status":"completed"'"#;

/// The status of each turn, the first one first.
fn turns(folder: &Folder) -> Vec<String> {
    let journal = folder.journal();
    let mut all = journal.prepare("SELECT data ->> 'status' FROM turns ORDER BY queued, rowid").unwrap();
    all.query_map((), |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

/// Its input is closed, and it begins a turn about what it left running, which would end with it.
async fn reads_late((first, refuses, last): (String, String, String), next: Option<&str>) {
    let plays = Plays { first: first.leak(), refuses: refuses.leak(), last: last.leak(), ..PLAYS };
    let (folder, mut core, thread) = played(plays).await;
    is_done(&core.turn(thread, "The first question.").await);
    if let Some(next) = next {
        core.change(thread, json!({ "model": "claude-played-1" })).await;
        is_done(&core.turn(thread, next).await);
    }
    soon("the next one hears of it", async || read(&folder, "notes.told").len() == 2).await;
    core.rests(thread).await;
    assert_eq!(turns(&folder), ["done", "done"]);
    assert_eq!(read(&folder, "notes").iter().filter(|kind| *kind == "resumed").count(), 1);
    let told = read(&folder, "notes.told");
    assert_eq!(told[1].matches(r#"\"Build it\" (completed)"#).count(), 1, "{told:?}");
    assert!(next.is_none_or(|next| told[1].contains(next)), "{told:?}");
    core.stop().await;
}

#[tokio::test]
async fn what_ends_as_it_leaves_is_read_by_the_next_one() {
    // Only the one that built it: another may be there for a moment, to list its models.
    let late = |built: &str| format!(r#"[ -n "$left" ] && {{ {built}; begins; {NEVER}; }}"#);
    let builds = |then: &str| format!(r#"[ "$kind" = new ] && {{ {BUILDS}; {then}; }}"#);
    let asked = "The second question.";
    tokio::join!(
        // Before it is told to leave for another model, and after that.
        reads_late((builds(":"), BUILT.into(), late(":")), Some(asked)),
        reads_late((builds(":"), "true".into(), late(BUILT)), Some(asked)),
        // Nobody asks for anything else.
        reads_late((builds(BUILT), "false".into(), late(":")), None),
    );
}

/// An update of Boite changes them, and so does a setting. The one that works on hears of it once in a prompt, and the
/// next one is started with them.
#[tokio::test]
async fn other_words_of_boite_leave_what_an_agent_left_running() {
    let ends = format!(r#"[ -n "$left" ] && case "$line" in *"And now?"*) {BUILT};; esac"#);
    let first = format!(r#"if [ "$kind" = new ] && [ -z "$left" ]; then {BUILDS}; else {ends}; fi"#);
    let (folder, mut core, thread) = played(Plays { first: first.leak(), ..PLAYS }).await;
    core.keep_agents().await;
    is_done(&core.turn(thread, "Build it.").await);
    core.set(json!({ "incidents": true, "promptSuggestions": false, "toolSummaries": true, "shortAnswers": true }))
        .await;
    for asked in ["How far is it?", "And now?"] {
        is_done(&core.turn(thread, asked).await);
    }
    let resumed = || read(&folder, "notes").iter().filter(|kind| *kind == "resumed").count();
    assert_eq!(resumed(), 0, "its work would go with it");
    let hears = |line: &String| line.contains("keeps a private incident list");
    assert_eq!(read(&folder, "notes.told").iter().map(hears).collect::<Vec<_>>(), [false, true, false]);
    is_done(&core.turn(thread, "What else?").await);
    assert_eq!(resumed(), 1, "nothing of it runs any more");
    assert!(hears(&told(&folder, thread)) && !read(&folder, "notes.told").last().is_some_and(hears));
    core.stop().await;
}

#[tokio::test]
async fn one_that_ends_when_nobody_asked_it_to_fails_its_turn() {
    let (_folder, mut core, thread) = played(Plays { first: "begins; exit 3", ..PLAYS }).await;
    let turn = core.turn(thread, "hello").await;
    let why = "the played agent exited with code 3";
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Error, Some(why)));
    core.stop().await;
}

#[tokio::test]
async fn a_steer_frees_a_long_command_once_the_program_lists_it() {
    let first = r#"
begins
says stream_event '"event":{"type":"message_start","message":{"id":"m"}}'
says stream_event '"event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"build","name":"Bash","input":{}}}'
says assistant '"message":{"id":"m","content":[{"type":"tool_use","id":"build","name":"Bash","input":{"command":"build"}}]}'
says stream_event '"event":{"type":"message_delta","delta":{"stop_reason":"tool_use"}}'
says stream_event '"event":{"type":"message_stop"}'
read -r more
case "$more" in *'and wave'*) ;; *) exit 1;; esac
for how in error success; do
    read -r line
    case "$line" in *'"subtype":"background_tasks"'*'"tool_use_id":"build"'*) ;; *) exit 1;; esac
    id=${line##*'"request_id":"'}
    says control_response '"response":{"request_id":"'"${id%%'"'*}"'","subtype":"'"$how"'"}'
done
BUILDS
says user '"message":{"content":[{"type":"tool_result","tool_use_id":"build","content":"Running in background"}]}'
uuid=${more##*'"uuid":"'}
says command_lifecycle '"state":"started","command_uuid":"'"${uuid%%'"'*}"'"'
"#;
    let first = first.replace("BUILDS", BUILDS);
    let (folder, mut core, thread) = played(Plays { first: first.leak(), ..PLAYS }).await;
    let turn = core.prompt(thread, "build").await;
    core.hear::<api::messages::PartChanged>(|event| event.part.text().contains("build")).await;
    let since = Instant::now();
    core.steer(&turn, "and wave").await;
    let ended = tokio::time::timeout(Duration::from_secs(8), core.finished(turn.id)).await;
    let row = core.row(thread).await;
    core.stop().await;
    is_done(&ended.expect("the program never got a retry for the foreground command"));
    assert!(since.elapsed() >= Duration::from_secs(3));
    assert!(row.background_work.is_some());
    assert_eq!(read(&folder, "notes.told").len(), 1);
}

#[tokio::test]
async fn a_queued_message_frees_a_long_command_and_wakes_when_it_ends() {
    let first = r#"
begins
says stream_event '"event":{"type":"message_start","message":{"id":"m"}}'
says stream_event '"event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"build","name":"Bash","input":{}}}'
says assistant '"message":{"id":"m","content":[{"type":"tool_use","id":"build","name":"Bash","input":{"command":"build"}}]}'
says stream_event '"event":{"type":"message_delta","delta":{"stop_reason":"tool_use"}}'
says stream_event '"event":{"type":"message_stop"}'
read -r line
case "$line" in *'"subtype":"background_tasks"'*'"tool_use_id":"build"'*) ;; *) exit 1;; esac
id=${line##*'"request_id":"'}
says control_response '"response":{"request_id":"'"${id%%'"'*}"'","subtype":"success","response":{"backgrounded":false}}'
read -r line
case "$line" in *'"subtype":"background_tasks"'*'"tool_use_id":"build"'*) ;; *) exit 1;; esac
id=${line##*'"request_id":"'}
says control_response '"response":{"request_id":"'"${id%%'"'*}"'","subtype":"success","response":{"backgrounded":true}}'
BUILDS
says user '"message":{"content":[{"type":"tool_result","tool_use_id":"build","content":"Running in background"}]}'
says control_request '"request_id":"h1","request":{"subtype":"hook_callback","callback_id":"PostToolBatch","input":{"hook_event_name":"PostToolBatch","tool_calls":[{"tool_use_id":"build"}]}}'
read -r more
case "$more" in *'"type":"user"'*'and wave'*) ;; *) exit 1;; esac
read -r hook_reply
case "$hook_reply" in *'"request_id":"h1"'*) ;; *) exit 1;; esac
uuid=${more##*'"uuid":"'}
says command_lifecycle '"state":"started","command_uuid":"'"${uuid%%'"'*}"'"'
says assistant '"parent_tool_use_id":null,"message":{"id":"m2","role":"assistant","content":[{"type":"text","text":"Heard it."}]}'
ends
until [ -e "NOTES.go" ]; do sleep 0.05; done
BUILT
says system '"subtype":"background_tasks_changed","tasks":[]'
begins
"#;
    let first = first.replace("BUILDS", BUILDS).replace("BUILT", BUILT);
    let (folder, mut core, thread) = played(Plays { first: first.leak(), ..PLAYS }).await;
    let turn = core.prompt(thread, "build").await;
    core.hear::<api::messages::PartChanged>(|event| event.part.text().contains("build")).await;
    let put = json!({
        "section": "inputs", "id": thread, "expectedRevision": 0,
        "value": { "input": { "text": "", "attachments": [],
            "queued": [{ "id": "also", "text": "and wave", "attachments": [] }], "paused": false } }
    });
    assert!(core.ask::<api::composer::Put>(put).await.accepted);
    let ended = tokio::time::timeout(Duration::from_secs(8), core.finished(turn.id)).await;
    is_done(&ended.expect("queued composer message should background the command"));
    assert!(core.row(thread).await.background_work.is_some());
    fs::write(folder.path().join("notes.go"), "").unwrap();
    let wake = tokio::time::timeout(Duration::from_secs(5), core.next_end(thread)).await;
    is_done(&wake.expect("completion of backgrounded command should wake the agent"));
    core.rests(thread).await;
    core.stop().await;
}

#[tokio::test]
async fn send_now_stops_the_turn_instead_of_backgrounding() {
    let first = r#"
if [ ! -e "NOTES.seen" ]; then
    : > "NOTES.seen"
    begins
    says stream_event '"event":{"type":"message_start","message":{"id":"m"}}'
    says stream_event '"event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"build","name":"Bash","input":{}}}'
    says assistant '"message":{"id":"m","content":[{"type":"tool_use","id":"build","name":"Bash","input":{"command":"build"}}]}'
    says stream_event '"event":{"type":"message_delta","delta":{"stop_reason":"tool_use"}}'
    says stream_event '"event":{"type":"message_stop"}'
    read -r line
    case "$line" in *'"subtype":"interrupt"'*) ;; *) exit 1;; esac
    ends
    continue
fi
"#;
    let (_folder, mut core, thread) = played(Plays { first, ..PLAYS }).await;
    let turn = core.prompt(thread, "build").await;
    core.hear::<api::messages::PartChanged>(|event| event.part.text().contains("build")).await;
    let put = json!({
        "section": "inputs", "id": thread, "expectedRevision": 0, "sendNow": true, "sendNowFor": "now",
        "value": { "input": { "text": "", "attachments": [],
            "queued": [{ "id": "now", "text": "stop and do this", "attachments": [] }], "paused": false } }
    });
    assert!(core.ask::<api::composer::Put>(put).await.accepted);
    let stopped = tokio::time::timeout(Duration::from_secs(5), core.finished(turn.id)).await.unwrap();
    assert_eq!(stopped.status, TurnStatus::Stopped);
    let next = tokio::time::timeout(Duration::from_secs(5), core.next_end(thread)).await.unwrap();
    is_done(&next);
    core.stop().await;
}

#[tokio::test]
async fn an_external_ask_holds_backgrounding_until_answered() {
    struct AnswerSecret;
    impl api::Method for AnswerSecret {
        const NAME: &'static str = "secrets.answer";
        const CALLERS: api::Callers = api::DEVICE;
        type Params = serde_json::Value;
        type Answer = api::Done;
    }

    let first = r#"
begins
says stream_event '"event":{"type":"message_start","message":{"id":"m"}}'
says stream_event '"event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"build","name":"Bash","input":{}}}'
says assistant '"message":{"id":"m","content":[{"type":"tool_use","id":"build","name":"Bash","input":{"command":"build"}}]}'
says stream_event '"event":{"type":"message_delta","delta":{"stop_reason":"tool_use"}}'
says stream_event '"event":{"type":"message_stop"}'
until [ -e "NOTES.ask" ]; do sleep 0.05; done
boite secret ask API_KEY --why "need it" >/dev/null 2>&1 &
while read -r line; do
    case "$line" in
        *'"subtype":"background_tasks"'*)
            : > "NOTES.asked"
            id=${line##*'"request_id":"'}
            printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{"backgrounded":true}}}\n' "${id%%'"'*}"
            break;;
    esac
done
says user '"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"build","content":"running in background"}]}}'
says control_request '"request_id":"hook1","request":{"subtype":"hook_callback","callback_id":"PostToolBatch","input":{"hook_event_name":"PostToolBatch","tool_calls":[{"tool_use_id":"build"}]}}'
while read -r line; do
    case "$line" in
        *'"type":"user"'*)
            uuid=${line##*'"uuid":"'}
            says command_lifecycle '"state":"started","command_uuid":"'"${uuid%%'"'*}"'"'
            break;;
    esac
done
says assistant '"parent_tool_use_id":null,"message":{"id":"m2","role":"assistant","content":[{"type":"text","text":"Heard it."}]}'
ends
continue
"#;
    let (folder, mut core, thread) = played(Plays { first, ..PLAYS }).await;
    let turn = core.prompt(thread, "build").await;
    core.hear::<api::messages::PartChanged>(|event| event.part.text().contains("build")).await;

    // Queue a message BEFORE the external ask opens.
    let put = json!({
        "section": "inputs", "id": thread, "expectedRevision": 0,
        "value": { "input": { "text": "", "attachments": [],
            "queued": [{ "id": "also", "text": "and wave", "attachments": [] }], "paused": false } }
    });
    assert!(core.ask::<api::composer::Put>(put).await.accepted);

    // Open a secret request so thread.status becomes Waiting.
    fs::write(folder.path().join("notes.ask"), "").unwrap();
    let card = tokio::time::timeout(Duration::from_secs(5), core.hear::<api::secrets::Requested>(|_| true))
        .await
        .expect("secret card should open")
        .0;

    // Wait past the 3 s grace window: the pending external ask must prevent background_tasks.
    sleep(Duration::from_millis(3500)).await;
    assert!(!folder.path().join("notes.asked").exists(), "must not background while waiting on an external ask");

    // Answer the secret request: thread.status returns to Running and triggers background_tasks after grace.
    core.ask::<AnswerSecret>(json!({
        "threadId": card.thread_id, "requestId": card.id, "value": "secret-val", "lifetime": "turn"
    }))
    .await;
    let ended = tokio::time::timeout(Duration::from_secs(8), core.finished(turn.id)).await;
    is_done(&ended.expect("answering the external ask should resume backgrounding"));
    assert!(folder.path().join("notes.asked").exists());
    core.stop().await;
}
