//! What is shown beside a conversation: how full it is, how long it is kept, its commands, and what could be asked next.
//! A few lines of shell play a Claude Code that says what each test wrote.

use crate::{
    accounts,
    core::{Core, Folder, script, sh, soon},
    providers::describe,
    stage::Stage,
    team,
    turns::turns,
};
use api::{
    ThreadId,
    activity::SuggestionChanged,
    branches::{Fork, Memory, Rewind},
    gateway::Configure,
    messages::Role,
    providers::Probe,
    team::Get,
    threads::{Compact, CompactParams},
    turns::{Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::fs;

/// What it says to its prompt of that number is in a file of that name. A word in it is a file that it waits for.
/// It guesses what comes next when it was asked to, and writes down whether it was.
const PLAYED: &str = r#"all="$*"
case "$all" in *--max-turns*) exit 1;; *stream-json*) ;; *) exit 1;; esac
while read -r line; do
    id=${line##*'"request_id":"'}
    said='{}'
    case "$line" in
        *'"subtype":"initialize"'*)
            guesses=no
            case "$line" in *'"promptSuggestions":true'*) guesses=yes;; esac
            echo "$guesses" >> "HERE/guesses"
            said=$(cat "HERE/begins");;
        *'"type":"user"'*)
            echo turn >> "HERE/turns"
            printf '%s\n' "$line" >> "HERE/prompts"
            uuid=${line##*'"uuid":"'}
            echo '{"type":"system","subtype":"init","session_id":"s1","model":"one","permissionMode":"default"}'
            printf '{"type":"command_lifecycle","command_uuid":"%s","state":"started"}\n' "${uuid%%'"'*}"
            while read -r answer; do
                case "$answer" in
                    '{'*) printf '%s\n' "$answer";;
                    *) while [ ! -e "HERE/$answer" ]; do sleep 0.05; done;;
                esac
            done < "HERE/$(($(wc -l < "HERE/turns")))"
            [ "$guesses" = no ] || echo '{"type":"prompt_suggestion","suggestion":"Run the tests"}'
            continue;;
    esac
    printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":%s}}\n' "${id%%'"'*}" "$said"
done"#;

/// A conversation with one that says this, turn by turn, in the same process unless something has it start again.
async fn played(says: &[&[Value]]) -> (Folder, Core, ThreadId) {
    played_with(says, None).await
}

/// The same with a gateway, which stands for the whole web.
async fn played_with(says: &[&[Value]], gateway: Option<&Stage>) -> (Folder, Core, ThreadId) {
    let folder = Folder::new();
    let here = folder.path().join("here");
    fs::create_dir(&here).unwrap();
    let commands = json!([
        { "name": "shout", "description": "In capitals", "argumentHint": "<text>" },
        { "name": "whisper", "description": "", "argumentHint": "" },
    ]);
    fs::write(here.join("begins"), json!({ "commands": commands }).to_string()).unwrap();
    for (number, lines) in says.iter().enumerate() {
        let line = |line: &Value| line.as_str().map_or_else(|| line.to_string(), String::from) + "\n";
        fs::write(here.join((number + 1).to_string()), lines.iter().map(line).collect::<String>()).unwrap();
    }
    let program = script(&folder.path().join("played"), &PLAYED.replace("HERE", &sh(&here)));
    let models = ["one", "two", "claude-small"].map(|id| json!({ "id": id, "name": id }));
    let more = json!({ "protocol": "claude-sdk", "models": models });
    describe(&folder, "played", json!([{ "kind": "file", "value": program }]), more);
    let own = folder.path().join("claude").to_string_lossy().into_owned();
    let web = gateway.map(|gateway| ("BOITE_WEB", gateway.url.trim_start_matches("http://").into()));
    let core = Core::start_with(&folder, [("CLAUDE_CONFIG_DIR", own)].into_iter().chain(web)).await;
    core.keep_agents().await;
    core.set(json!({ "autoCompact": null })).await;
    let thread = core.thread_with(&folder, "played").await.id;
    core.change(thread, json!({ "model": "one" })).await;
    (folder, core, thread)
}

/// It has its prompt of that number.
async fn has(folder: &Folder, number: usize) {
    let told = || fs::read_to_string(folder.path().join("here/turns")).unwrap_or_default().lines().count();
    soon("it has its prompt", async || told() == number).await;
}

/// It goes on from where it waits.
fn go_on(folder: &Folder, word: &str) {
    fs::write(folder.path().join("here").join(word), "").unwrap();
}

/// A request to its model, by itself or for the call of an agent of its own.
fn asks(call: Option<&str>, usage: Value) -> Value {
    let message = json!({ "id": format!("m{usage}"), "model": "one", "usage": usage });
    json!({ "type": "stream_event", "event": { "type": "message_start", "message": message }, "parent_tool_use_id": call })
}

fn says(call: Option<&str>, block: Value) -> Value {
    let message = json!({ "id": "said", "role": "assistant", "model": "one", "content": [block] });
    json!({ "type": "assistant", "message": message, "parent_tool_use_id": call })
}

/// It sums up what was said, and may say how much is left.
fn sums_up(left: Option<u64>) -> Value {
    let about = json!({ "trigger": "manual", "pre_tokens": 95_000, "post_tokens": left });
    json!({ "type": "system", "subtype": "compact_boundary", "uuid": "cut", "compact_metadata": about })
}

/// It is done, and may say how large the window of its model is.
fn ends(window: Option<u64>) -> Value {
    let used = window.map(|window| json!({ "one": { "contextWindow": window } }));
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": "", "modelUsage": used })
}

fn is_done(turn: &Turn) {
    assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Done, None));
}

/// How full the conversation is, and of how much.
async fn meter(core: &Core, thread: ThreadId) -> (u64, Option<u64>) {
    core.row(thread).await.context.map(|context| (context.tokens, context.window)).unwrap_or_default()
}

async fn compact(core: &Core, thread_id: ThreadId) -> Turn {
    core.call::<Compact>(CompactParams { thread_id, expected_selection_version: None }).await
}

#[tokio::test]
async fn what_an_agent_of_its_own_says_is_no_part_of_the_conversation() {
    let (short, long) = (json!({ "ephemeral_5m_input_tokens": 900 }), json!({ "ephemeral_1h_input_tokens": 9000 }));
    let input = json!({ "description": "Parser review", "prompt": "Review the parser", "model": "small" });
    let result = json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "The parser is fine." }]);
    let turn = [
        asks(None, json!({ "input_tokens": 5, "cache_creation_input_tokens": 900, "cache_creation": short })),
        says(None, json!({ "type": "tool_use", "id": "t1", "name": "Agent", "input": input })),
        asks(Some("t1"), json!({ "input_tokens": 50_000, "cache_creation": long })),
        says(Some("t1"), json!({ "type": "text", "text": "I read it on my own." })),
        json!({ "type": "user", "message": { "content": result } }),
        ends(None),
    ];
    let (_folder, mut core, thread) = played(&[&turn]).await;
    is_done(&core.turn(thread, "Review").await);
    let own = core.ask::<Get>(json!({ "threadId": thread })).await.native_agents;
    let [own] = &own[..] else { panic!("{own:?}") };
    let own = ["name", "model", "status", "result"].map(|field| json!(own)[field].clone());
    assert_eq!(own, ["Parser review", "small", "done", "The parser is fine."]);
    let said = json!(core.messages(thread).await).to_string();
    assert!(!said.contains("on my own"), "{said}");
    assert_eq!(meter(&core, thread).await.0, 905);
    assert_eq!(core.row(thread).await.prompt_cache.unwrap().ttl_seconds, 300, "its own request was the last");
    core.stop().await;
}

#[tokio::test]
async fn its_commands_are_those_it_named_last() {
    let changes = json!({ "type": "system", "subtype": "commands_changed",
        "commands": [{ "name": "yell", "description": "Louder", "argumentHint": "" }] });
    let (_folder, mut core, thread) = played(&[&[ends(None)], &[changes, ends(None)]]).await;
    is_done(&core.turn(thread, "hello").await);
    let first = json!([
        { "name": "shout", "description": "In capitals", "hint": "<text>" },
        { "name": "whisper", "description": null, "hint": null },
    ]);
    assert_eq!(core.open(thread).await["commands"], first);
    is_done(&core.turn(thread, "again").await);
    let then = json!([{ "name": "yell", "description": "Louder", "hint": null }]);
    assert_eq!(core.open(thread).await["commands"], then);
    core.stop().await;
}

#[tokio::test]
async fn a_compaction_makes_room_before_its_turn_is_over() {
    let full = || asks(None, json!({ "input_tokens": 95_000 }));
    let says: [&[Value]; 2] =
        [&[full(), ends(Some(200_000))], &[full(), sums_up(Some(20_000)), json!("go"), ends(None)]];
    let (folder, mut core, thread) = played(&says).await;
    is_done(&core.turn(thread, "fill it").await);
    assert_eq!(meter(&core, thread).await, (95_000, Some(200_000)));
    let turn = compact(&core, thread).await;
    soon("there is room", async || meter(&core, thread).await == (20_000, Some(200_000))).await;
    assert_eq!(turns(&core, thread).await[1].status, TurnStatus::Running);
    go_on(&folder, "go");
    is_done(&core.finished(turn.id).await);
    assert_eq!(meter(&core, thread).await, (20_000, Some(200_000)));
    core.stop().await;
}

/// Its person chooses another model while it works. What the turn says is of the model that it was asked for.
#[tokio::test]
async fn a_turn_tells_nothing_of_a_model_that_was_chosen_meanwhile() {
    let hour = |tokens: u64| json!({ "input_tokens": tokens, "cache_creation": { "ephemeral_1h_input_tokens": 9 } });
    let says: [&[Value]; 3] = [
        &[asks(None, hour(95_000)), ends(Some(200_000))],
        &[json!("go"), asks(None, hour(95_000)), sums_up(Some(20_000)), ends(Some(200_000))],
        &[asks(None, json!({ "input_tokens": 40_000 })), json!("on"), ends(Some(1_000_000))],
    ];
    let (folder, mut core, thread) = played(&says).await;
    is_done(&core.turn(thread, "fill it").await);
    let turn = compact(&core, thread).await;
    has(&folder, 2).await;
    assert_eq!(core.change(thread, json!({ "model": "two" })).await.context.unwrap().window, None);
    go_on(&folder, "go");
    is_done(&core.finished(turn.id).await);
    assert_eq!(meter(&core, thread).await, (20_000, None), "nobody said how large the other one is");
    let kept = core.row(thread).await.prompt_cache.unwrap().model;
    assert_eq!(kept.as_deref(), Some("one"), "the other one has read nothing yet");

    let turn = core.prompt(thread, "go on").await;
    soon("it is measured", async || meter(&core, thread).await.0 == 40_000).await;
    assert_eq!(meter(&core, thread).await, (40_000, None), "it has not said so yet");
    go_on(&folder, "on");
    is_done(&core.finished(turn.id).await);
    assert_eq!(meter(&core, thread).await, (40_000, Some(1_000_000)));
    core.stop().await;
}

#[tokio::test]
async fn a_compaction_for_the_account_that_was_left_is_in_its_session() {
    let full = |window| [asks(None, json!({ "input_tokens": 95_000 })), ends(Some(window))];
    let sums_up = [json!("go"), sums_up(None), ends(None)];
    let (folder, mut core, thread) = played(&[&full(200_000), &full(1_000_000), &sums_up]).await;
    is_done(&core.turn(thread, "fill it").await);
    let first = core.row(thread).await.account_id;
    let second = accounts::add(&core, "played", false).await.id;
    let goes = |account| json!({ "accountId": account, "requireSavedSession": true });
    core.change(thread, json!({ "accountId": second, "model": "one" })).await;
    is_done(&core.turn(thread, "fill the other").await);
    core.change(thread, goes(first)).await;
    let turn = compact(&core, thread).await;
    has(&folder, 3).await;
    core.change(thread, goes(second)).await;
    assert_eq!(meter(&core, thread).await, (95_000, Some(1_000_000)));
    go_on(&folder, "go");
    is_done(&core.finished(turn.id).await);
    assert_eq!(meter(&core, thread).await, (95_000, Some(1_000_000)));
    let back = core.change(thread, goes(first)).await.context.unwrap();
    assert_eq!((back.tokens, back.window, back.pending), (0, Some(200_000), Some(true)));
    core.stop().await;
}

#[tokio::test]
async fn what_was_only_read_is_kept_for_as_long_as_before() {
    let read = json!({ "input_tokens": 5, "cache_read_input_tokens": 900 });
    let wrote = json!({ "input_tokens": 5, "cache_creation": { "ephemeral_1h_input_tokens": 900 } });
    let ends = |read| {
        let mut end = ends(None);
        end["usage"] = json!({ "input_tokens": 5, "cache_read_input_tokens": read });
        end
    };
    let read = [asks(None, read), ends(900)];
    let (_folder, mut core, thread) = played(&[&[asks(None, wrote), ends(0)], &read, &read]).await;
    is_done(&core.turn(thread, "hello").await);
    let before = core.row(thread).await.prompt_cache.unwrap();
    assert_eq!((before.ttl_seconds, before.read_tokens), (3600, 0));
    is_done(&core.turn(thread, "again").await);
    let after = core.row(thread).await.prompt_cache.unwrap();
    assert_eq!((after.ttl_seconds, after.read_tokens), (3600, 900));
    assert!(after.at > before.at, "it begins again");
    // How long another model keeps it, nobody has said.
    core.change(thread, json!({ "model": "two" })).await;
    is_done(&core.turn(thread, "with another").await);
    assert_eq!(json!(core.row(thread).await.prompt_cache), json!(after));
    core.stop().await;
}

/// A guess is one more request to a model.
#[tokio::test]
async fn what_could_be_asked_next_is_guessed_for_a_person_who_wants_it() {
    let end = [ends(None)];
    let (folder, mut core, thread) = played(&[&end, &end, &end, &end]).await;
    is_done(&core.turn(thread, "hello").await);
    let told = core.hear::<SuggestionChanged>(|told| told.suggestion.is_some()).await.suggestion.unwrap();
    assert_eq!(told.text, "Run the tests");
    team::spawn(&core, thread, "Look at the tests").await;
    soon(
        "its child is done, and it knows",
        async || matches!(&turns(&core, thread).await[..], [_, told] if told.status == TurnStatus::Done),
    )
    .await;
    core.set(json!({ "promptSuggestions": false })).await;
    is_done(&core.turn(thread, "again").await);
    let asked = fs::read_to_string(folder.path().join("here/guesses")).unwrap();
    assert_eq!(asked.lines().collect::<Vec<_>>(), ["yes", "no", "no"], "for the child, and once it is turned off");
    core.stop().await;
}

/// Its process ends with its turn, and only its own file says what the guess that it was still at took.
#[tokio::test]
async fn what_a_guess_took_is_of_the_turn_before_it() {
    let used = |input: u64, wrote: u64, cost: f64| {
        json!({ "one": { "inputTokens": input, "outputTokens": 5, "cacheReadInputTokens": 0,
            "cacheCreationInputTokens": wrote, "cacheCreationEphemeral1hInputTokens": wrote, "costUSD": cost } })
    };
    let mut end = ends(None);
    (end["modelUsage"], end["model_usage_since_last_result"]) = (used(20, 100, 0.25), used(20, 100, 0.25));
    let (folder, mut core, thread) = played(&[&[end]]).await;
    core.set(json!({ "warmProcessMinutes": 0 })).await;
    let name = core.row(thread).await.cwd.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    let projects = folder.path().join("claude/projects").join(name);
    fs::create_dir_all(&projects).unwrap();
    let tally = |used| json!({ "type": "cost-state", "sessionId": "s1", "modelUsage": used }).to_string();
    let lines = [tally(used(20, 100, 0.25)), tally(used(50, 400, 1.0)), json!({ "type": "last-prompt" }).to_string()];
    fs::write(projects.join("s1.jsonl"), lines.join("\n")).unwrap();
    is_done(&core.turn(thread, "hello").await);
    soon("the guess is counted", async || {
        let usage = turns(&core, thread).await[0].usage.unwrap();
        (usage.input_tokens, usage.cache_write_tokens, usage.cost_usd_equivalent) == (50, 400, Some(1.0))
    })
    .await;
    core.stop().await;
}

/// Claude Code says the largest window of a model that it does not know, and the gateway knows better.
#[tokio::test]
async fn the_window_of_a_model_is_the_one_its_gateway_says() {
    let end = |name: &str| {
        let mut end = ends(None);
        end["modelUsage"] = json!({ name: { "contextWindow": 1_000_000 } });
        end
    };
    let asks = |tokens: u64| {
        let mut asks = asks(None, json!({ "input_tokens": tokens }));
        asks["event"]["message"]["model"] = "claude-small".into();
        asks
    };
    let (small, large) = (end("claude-small"), end("claude-small[1m]"));
    let gateway = Stage::open([]).await;
    let says: [&[Value]; 2] = [&[asks(10), small], &[asks(20), large]];
    let (folder, mut core, thread) = played_with(&says, Some(&gateway)).await;
    // The list of the gateway waits for the one of the agent.
    let listed = json!({ "models": [{ "value": "claude-small", "displayName": "Small", "description": "" }] });
    fs::write(folder.path().join("here/begins"), listed.to_string()).unwrap();
    let row = json!({ "id": "claude-small", "supported_endpoint_types": ["anthropic"], "context_length": 8000 });
    gateway.give("/v1/models", 200, json!({ "data": [row] }));
    let url = &gateway.url;
    let proxy = json!({ "enabled": true, "kind": "cliproxyapi", "baseUrl": format!("{url}/v1"), "dashboardUrl": url });
    core.ask::<Configure>(json!({ "subscriptionProxy": proxy, "key": "key-one" })).await;
    let its = core.row(thread).await;
    let params = json!({ "providerId": its.provider_id, "accountId": its.account_id, "refresh": true });
    core.ask::<Probe>(params).await;
    core.change(thread, json!({ "model": "claude-small" })).await;
    for (window, why) in [(8000, "what the gateway has of it"), (1_000_000, "one that it knows by its larger window")] {
        is_done(&core.turn(thread, "hello").await);
        assert_eq!(meter(&core, thread).await.1, Some(window), "{why}");
    }
    core.stop().await;
}

/// The session of Claude Code keeps what it began with, whatever its next process is started with.
#[tokio::test]
async fn what_changed_of_its_guide_comes_with_the_next_prompt() {
    let end = [ends(None)];
    let (folder, mut core, thread) = played(&[&end, &end, &end, &[sums_up(Some(10)), ends(None)], &end, &end]).await;
    let guide = |words: &str| json!({ "boiteInstructions": { "coordination.guide": words } });
    let told = [None, Some("Speak up."), None, Some("Whisper."), None, Some("Sing.")];
    for (number, words) in told.into_iter().enumerate() {
        if let Some(words) = words {
            core.set(guide(words)).await;
        }
        is_done(&core.turn(thread, "hello").await);
        let prompts = fs::read_to_string(folder.path().join("here/prompts")).unwrap();
        let prompt = prompts.lines().nth(number).unwrap();
        for known in ["Speak up.", "Whisper.", "Sing."] {
            assert_eq!(prompt.contains(known), words == Some(known), "{number}: {prompt}");
        }
        assert_eq!(prompt.contains("Boite coordination"), words.is_some(), "{number}: {prompt}");
    }
    core.stop().await;
}

/// Nothing goes ahead of a command, and the session it begins has the guide of then.
#[tokio::test]
async fn a_guide_that_changed_after_a_first_command_is_told() {
    let end = [ends(None)];
    let (folder, mut core, thread) = played(&[&end, &end]).await;
    is_done(&core.turn(thread, "/shout hello").await);
    core.set(json!({ "boiteInstructions": { "coordination.guide": "Speak up." } })).await;
    is_done(&core.turn(thread, "hello").await);
    let prompts = fs::read_to_string(folder.path().join("here/prompts")).unwrap();
    let told = prompts.lines().map(|prompt| prompt.contains("Speak up.")).collect::<Vec<_>>();
    assert_eq!(told, [false, true], "{prompts}");
    core.stop().await;
}

/// What came with a turn is not before it, and its session goes on there.
#[tokio::test]
async fn a_guide_that_changed_is_told_again_where_its_turn_is_not() {
    let answers = |id: &str| {
        let mut says = says(None, json!({ "type": "text", "text": "Fine." }));
        says["uuid"] = id.into();
        [says, ends(None)]
    };
    let all = ["a1", "a2", "a3", "a4", "a5"].map(answers);
    let (folder, mut core, thread) = played(&all.each_ref().map(|lines| &lines[..])).await;
    let hears = async |core: &mut Core, thread: ThreadId| {
        is_done(&core.turn(thread, "hello").await);
        let prompts = fs::read_to_string(folder.path().join("here/prompts")).unwrap();
        prompts.lines().last().unwrap().contains("Speak up.")
    };
    assert!(!hears(&mut core, thread).await);
    core.set(json!({ "boiteInstructions": { "coordination.guide": "Speak up." } })).await;
    assert!(hears(&mut core, thread).await, "it changed");
    let first = core.said_by(Role::Assistant, thread).await[0];
    let fork = core.ask::<Fork>(json!({ "threadId": thread, "messageId": first })).await.read().unwrap();
    assert_eq!(fork.fork_origin.unwrap().mode, Memory::Native);
    core.subscribe(fork.id).await;
    assert!(hears(&mut core, fork.id).await, "a copy from before that");
    let second = core.said_by(Role::User, thread).await[1];
    let back = core.ask::<Rewind>(json!({ "threadId": thread, "messageId": second })).await;
    assert_eq!(back.session, Memory::Native);
    assert!(hears(&mut core, thread).await, "it went back to before that");
    assert!(!hears(&mut core, thread).await, "once");
    core.stop().await;
}

/// Nobody knows what a turn read whose count is refused.
#[tokio::test]
async fn a_turn_without_a_count_read_no_zero() {
    let cached = |read: u64| {
        let wrote = json!({ "ephemeral_5m_input_tokens": 900 });
        asks(None, json!({ "input_tokens": 5, "cache_read_input_tokens": read, "cache_creation": wrote }))
    };
    let mut end = ends(None);
    end["model_usage_since_last_result"] = json!({ "one": { "inputTokens": 5, "cacheReadInputTokens": 700 } });
    let off = json!({ "type": "message_delta", "delta": {}, "usage": { "output_tokens": 999_999_999 } });
    let off = json!({ "type": "stream_event", "event": off, "parent_tool_use_id": null });
    let (_folder, mut core, thread) = played(&[&[cached(700), end], &[cached(800), off, ends(None)]]).await;
    for turn in ["counted", "refused"] {
        is_done(&core.turn(thread, "hello").await);
        assert_eq!(core.row(thread).await.prompt_cache.unwrap().read_tokens, 700, "{turn}");
    }
    core.stop().await;
}

/// Whatever its agent is, and whoever counted for it.
#[tokio::test]
async fn a_size_that_no_window_has_is_not_written() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    for prompt in ["/context 5000", "/context 999999999"] {
        is_done(&core.turn(thread, prompt).await);
        assert_eq!(meter(&core, thread).await.0, 5000, "{prompt}");
    }
    core.stop().await;
}
