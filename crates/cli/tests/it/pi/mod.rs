//! pi: a small one of ours that keeps its conversations as the real one does, and the real one with a model of ours
//! behind it.

mod pictures;
mod real;

pub use real::{ALONE, Set};

use crate::{
    core::{Core, Folder, repository, script, soon, write},
    providers::describe,
    titles::named,
};
use api::{
    ThreadId,
    asides::{AsideAnswered, AskAside, AskAsideParams},
    branches::{Fork, Memory},
    messages::Role,
    providers::{Probe, ProbeParams},
    threads::{TitleSource, Update},
    trace,
    turns::{Switched, TurnStatus},
};
use serde_json::json;
use std::fs;

const PACKAGE: &str = "@earendil-works/pi-coding-agent";

/// Puts a pi of ours where the core finds one. npm leaves a script on Windows, which Boite does not start: it has the
/// Node beside it read the package.
fn install(folder: &Folder, text: &str) {
    let bin = folder.path().join("bin");
    if cfg!(windows) {
        script(&bin.join("node"), text);
        write(&bin, "pi.cmd", "@exit 1\r\n");
        let about = json!({ "name": PACKAGE, "bin": { "pi": "cli.js" } }).to_string();
        write(&bin.join("node_modules").join(PACKAGE), "package.json", about);
        write(&bin.join("node_modules").join(PACKAGE), "cli.js", "");
    } else {
        script(&bin.join("pi"), text);
    }
}

/// `pi --mode rpc`. It says how many prompts its file has, and which model it runs. `/theirs` is a command of an
/// extension that also brings a model, and `wait` a run that goes on until it is stopped.
const PROGRAM: &str = r#"
echo "$*" >> "$HOME/started"
model=b
while [ $# -gt 0 ]; do
    case "$1" in
        --session-id) id=$2; shift ;;
        --session-dir) dir=$(printf %s "$2" | tr '\\' /); shift ;;
        --model) model=${2#a/}; shift ;;
        --no-session) id=none dir=$HOME; shift 0 ;;
        --no-extensions) is_bare=yes ;;
        --version) echo 1.11.0; exit ;;
    esac
    shift
done
[ "$is_bare" = yes ] || theirs=',{"provider":"theirs","id":"d","name":"D","input":["text"]}'
if [ "$is_bare" = yes ] && [ "${model#theirs/}" != "$model" ]; then
    echo 'Unknown provider "theirs". Use --list-models to see available providers/models.' >&2
    exit 1
fi
mkdir -p "$dir"
# On Windows, as a program there has it, and as JSON writes that.
cwd=$(pwd -W 2> /dev/null | sed 's,/,\\\\,g')
file=$(ls "$dir"/*_"$id".jsonl 2> /dev/null | head -n 1)
if [ -z "$file" ]; then
    file=$dir/1_$id.jsonl
    echo "{\"type\":\"session\",\"id\":\"$id\",\"cwd\":\"${cwd:-$PWD}\"}" > "$file"
fi
text() { rest=${line#*\"$1\":\"}; printf '%s\n' "${rest%%\"*}"; }
did() { printf '{"type":"response","id":"%s","success":true,"data":%s}\n' "$(text id)" "$1"; }
model() { echo "{\"provider\":\"a\",\"id\":\"$1\",\"name\":\"The $1\",\"input\":[\"text\"],\"reasoning\":true}"; }
says() { echo "{\"type\":\"message_update\",\"assistantMessageEvent\":{\"type\":\"text_delta\",\"delta\":\"$1\"}}"; }
keep() {
    last=$(tail -n 1 "$file" | grep -o '"id":"e[0-9]*"' | head -n 1 | cut -d: -f2)
    count=$(grep -c '"type":"message"' "$file")
    echo "{\"type\":\"message\",\"id\":\"e$((count + 1))\",\"parentId\":${last:-null},\"text\":\"$1\"}" >> "$file"
}
while read -r line; do
    kind=$(text type)
    case "$kind" in
        get_state)
            did "{\"model\":$(model "$model"),\"thinkingLevel\":\"medium\",\"isStreaming\":${busy:-false},\"sessionId\":\"$id\"}" ;;
        get_available_models) did "{\"models\":[$(model b),$(model c)$theirs]}" ;;
        get_session_stats) did "{\"contextUsage\":{\"tokens\":5,\"contextWindow\":100},\"sessionFile\":\"$file\"}" ;;
        set_model) model=$(text modelId); did "$(model "$model")" ;;
        abort) busy=false; did '{}' ;;
        prompt)
            prompt=$(text message)
            # What the core puts before the words may have quotes.
            case "$line" in *wait\"*) prompt=wait ;; esac
            case "$prompt" in
                *wait) busy=true; did '{}'; says "I wait." ;;
                */theirs)
                    echo '{"type":"extension_ui_request","id":"1","method":"notify","message":"Mine."}'
                    did '{"disposition":"handled"}' ;;
                *)
                    keep "$(printf %s "${prompt##*\\n}" | tr -d '"\\')"
                    did '{}'
                    says "$(grep -c '"type":"message"' "$file") on $model"
                    echo '{"type":"agent_settled"}' ;;
            esac ;;
        *) did '{}' ;;
    esac
done"#;

#[tokio::test]
async fn a_conversation_with_pi_is_kept_continued_and_branched() {
    let folder = Folder::new();
    let drafts = folder.path().join("drafts").to_string_lossy().into_owned();
    install(&folder, PROGRAM);
    let env = [("BOITE_DRAFTS_DIR", drafts)];
    let mut core = Core::start_with(&folder, env.clone()).await;
    let thread = core.thread_with(&folder, "pi").await;
    let probe = json!({ "providerId": "pi", "accountId": thread.account_id });
    let models = core.call::<Probe>(serde_json::from_value::<ProbeParams>(probe).unwrap()).await.models.read().unwrap();
    assert_eq!(
        models.iter().map(|model| &*model.name).collect::<Vec<_>>(),
        ["pi default", "A / The b", "A / The c", "Theirs / D"]
    );

    assert_eq!(core.answer(thread.id, "one").await, "1 on b");
    assert_eq!(core.answer(thread.id, "/theirs").await, "pi: Mine.");
    core.crash().await;
    let mut core = Core::start_with(&folder, env).await;
    core.keep_agents().await;
    core.subscribe(thread.id).await;
    assert_eq!(core.answer(thread.id, "two").await, "2 on b");
    core.change(thread.id, json!({ "model": "a/c" })).await;
    assert_eq!(core.answer(thread.id, "three").await, "3 on c", "another process goes on with the same file");
    let process = folder.agent();
    core.change(thread.id, json!({ "model": "a/b" })).await;
    assert_eq!(core.answer(thread.id, "four").await, "4 on b");
    assert_eq!(folder.agent(), process, "it changes between two models that it lists");

    // In another conversation from the first answer on, and in this one from the second.
    let answers = core.said_by(Role::Assistant, thread.id).await;
    let fork = core.ask::<Fork>(json!({ "threadId": thread.id, "messageId": answers[0] })).await.read().unwrap();
    assert_eq!(fork.fork_origin.as_ref().unwrap().mode, Memory::Native);
    let fork = fork.id;
    core.subscribe(fork).await;
    assert_eq!(core.answer(fork, "another two").await, "2 on b");
    let prompts = core.said_by(Role::User, thread.id).await;
    assert_eq!(core.rewind(thread.id, prompts[3]).await.session, Memory::Native);
    assert_eq!(core.answer(thread.id, "another three").await, "3 on b");
    let kept = |thread: ThreadId| folder.data().join("pi-sessions").join(thread.to_string());
    assert_eq!((kept(fork).read_dir().unwrap().count(), kept(thread.id).read_dir().unwrap().count()), (1, 2));

    // One question starts no extension, and so lacks what one of them brings: the model pi has by itself answers.
    core.change(thread.id, json!({ "model": "theirs/d" })).await;
    let asked = AskAsideParams { thread_id: thread.id, question: "and?".into(), request_id: "question-one".into() };
    core.call::<AskAside>(asked).await;
    let beside = core.hear::<AsideAnswered>(|_| true).await;
    assert!(beside.answer.as_ref().is_some_and(|answer| answer.ends_with(" on b")), "{beside:?}");
    core.change(thread.id, json!({ "model": "a/b" })).await;

    let turn = core.prompt(thread.id, "wait").await;
    core.writes().await;
    assert_eq!(core.stop_turn(&turn).await.status, TurnStatus::Stopped);

    // A private conversation leaves no file, and the next process is told what was said.
    let hidden = core.incognito("pi").await;
    core.turn(hidden.id, "secretly").await;
    core.stop().await;
    let started = fs::read_to_string(folder.path().join("home/started")).unwrap();
    assert!(started.lines().last().unwrap().contains("--no-session"), "{started}");
    assert!(!kept(hidden.id).exists());
}

/// What it does last may still write in the file of the conversation, which the next one goes on with.
#[tokio::test]
async fn a_pi_that_leaves_has_its_time_when_the_turn_behind_it_is_stopped() {
    let folder = Folder::new();
    // Another one gives the conversation its title.
    let last = r#"[ "$id" = none ] || { : > "$HOME/leaves"; sleep 3; : > "$HOME/left"; }"#;
    install(&folder, &format!("{PROGRAM}\n{last}"));
    let mut core = Core::start(&folder).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "pi").await.id;
    assert_eq!(core.answer(thread, "one").await, "1 on b");
    core.change(thread, json!({ "model": "a/c" })).await;
    let turn = core.prompt(thread, "two").await;
    let home = folder.path().join("home");
    soon("it makes way for another one", async || home.join("leaves").exists()).await;
    assert_eq!(core.stop_turn(&turn).await.status, TurnStatus::Stopped);
    let asked = trace::GetParams { thread_id: thread, limit: None };
    soon("it is gone", async || core.call::<trace::Get>(asked).await.iter().all(|process| process.exited_at.is_some()))
        .await;
    assert!(home.join("left").exists(), "it was ended before its last word");
    core.stop().await;
}

#[tokio::test]
async fn a_title_takes_pi_little_thought() {
    let folder = Folder::new();
    install(&folder, PROGRAM);
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "pi").await.id;
    core.change(thread, json!({ "model": "a/b", "effort": "high" })).await;
    core.prompt(thread, "Fix the login").await;
    assert_eq!(named(&mut core, 2).await.title_source, TitleSource::Agent);
    core.stop().await;
    let started = fs::read_to_string(folder.path().join("home/started")).unwrap();
    let apart = started.lines().find(|line| line.contains("--no-tools")).unwrap();
    assert!(apart.ends_with("--model a/b --thinking low"), "{started}");
}

#[tokio::test]
async fn a_copy_in_a_worktree_goes_on_with_what_pi_knew() {
    let folder = Folder::new();
    repository(&folder);
    install(&folder, PROGRAM);
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "pi").await;
    core.change(thread.id, json!({ "model": "a/b" })).await;
    assert_eq!(core.answer(thread.id, "one").await, "1 on b");
    let answer = core.said_by(Role::Assistant, thread.id).await[0];
    let point = json!({ "threadId": thread.id, "messageId": answer, "worktree": true });
    let copy = core.ask::<Fork>(point).await.read().unwrap();
    assert!(copy.cwd != thread.cwd);
    assert_eq!(copy.fork_origin.unwrap().mode, Memory::Native);
    core.subscribe(copy.id).await;
    assert_eq!(core.answer(copy.id, "two").await, "2 on b");
    core.stop().await;
}

#[tokio::test]
async fn a_turn_starts_on_the_effort_that_pi_was_told_with_its_prompt() {
    let folder = Folder::new();
    let slow = PROGRAM.replacen("get_state)\n", "get_state)\nwhile [ -e \"$HOME/slow\" ]; do sleep 0.1; done\n", 1);
    install(&folder, &slow);
    let mut core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "pi").await.id;
    core.change(thread, json!({ "model": "a/b", "effort": "low" })).await;
    core.turn(thread, "one").await;
    let (home, wait) = (folder.path().join("home"), folder.path().join("home/slow"));
    let started = || fs::read_to_string(home.join("started")).unwrap().lines().count();

    for (before, sent) in [("high", "medium"), ("high", "low")] {
        core.change(thread, json!({ "effort": before })).await;
        let known = started();
        fs::write(&wait, "").unwrap();
        let turn = core.prompt(thread, "two").await;
        soon("pi starts", async || started() > known).await;
        core.change(thread, json!({ "effort": sent })).await;
        let told = core.hear::<Switched>(|_| true).await;
        assert_eq!((told.turn_id, told.effort), (turn.id, Some(Some(sent.into()))));
        fs::remove_file(&wait).unwrap();
        let done = core.finished(turn.id).await;
        assert_eq!((done.execution.effort.as_deref(), done.execution.started_on), (Some(sent), None));
        let sides = done.switched.map(|switch| (switch.from.effort.unwrap(), switch.to.effort.unwrap()));
        assert_eq!(sides, (sent != "low").then(|| ("low".into(), sent.into())), "what the turn before it was on");
        core.change(thread, json!({ "effort": "low" })).await;
        core.turn(thread, "three").await;
    }
    core.stop().await;
}

#[tokio::test]
async fn what_a_file_names_comes_beside_what_its_agent_lists() {
    let folder = Folder::new();
    let named = json!([{ "id": "default", "name": "Default" }, { "id": "a/mine", "name": "Mine" }]);
    let more = json!({ "protocol": "pi", "models": named });
    let place = match cfg!(windows) {
        true => json!({ "kind": "npm", "value": format!("{PACKAGE}#pi") }),
        false => json!({ "kind": "path", "value": "pi" }),
    };
    describe(&folder, "own", json!([place]), more);
    install(&folder, PROGRAM);
    let core = Core::start(&folder).await;
    let thread = core.thread_with(&folder, "own").await;
    for model in ["a/mine", "a/c", "a/mine"] {
        assert_eq!(core.change(thread.id, json!({ "model": model })).await.model.as_deref(), Some(model));
    }
    let refusal = core.refused::<Update>(json!({ "threadId": thread.id, "model": "a/none" })).await.message;
    assert_eq!(refusal, "model: own does not offer a/none.");
    core.stop().await;
}
