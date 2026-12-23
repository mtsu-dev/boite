//! What agents that this machine may not have answer, line by line.

mod agents;
mod antigravity;
mod opening;

use super::*;
use crate::{About, Ask, Failure, Protocol, Reply};
use api::{
    messages::{Document, Part, Tool, ToolStatus, Trigger},
    questions::QuestionAnswer,
    threads::{PermissionMode, Phase},
    turns::Usage,
};

/// A conversation with an agent whose part the test plays. The codec goes through its saved form at every step.
struct Talk {
    codec: Box<dyn Codec>,
    /// The id of the last request.
    last: u64,
    /// What it said last that the agent offers.
    known: Value,
    /// What it had the log hold.
    logged: Vec<String>,
}

impl Talk {
    fn open(session: &Session) -> (Self, Vec<Value>) {
        let mut out = Out::default();
        let codec = Protocol::Acp.open(session, &mut out);
        let mut talk = Self { codec, last: 0, known: Value::Null, logged: vec![] };
        let sent = talk.turn(out).1;
        (talk, sent)
    }

    /// With a prompt that waited for a conversation, which opened and answered `told`.
    fn answering(session: &Session, info: Value, told: Value) -> (Self, Vec<Value>) {
        let mut talk = Self::open(session).0;
        talk.command(prompt("hello"));
        talk.answers(json!({ "agentInfo": info, "agentCapabilities": { "loadSession": true } }));
        let (_, sent) = talk.answers(told);
        (talk, sent)
    }

    /// It ends its prompt, and gets another.
    fn again(&mut self, text: &str) -> (Vec<Event>, Vec<Value>) {
        self.answers(json!({ "stopReason": "end_turn" }));
        self.command(prompt(text))
    }

    /// Its files say nothing.
    fn turn(&mut self, mut out: Out) -> (Vec<Event>, Vec<Value>) {
        while self.codec.looks().is_some() {
            self.codec.seen(Seen::Nothing, &mut out);
        }
        self.codec = Protocol::Acp.resume(self.codec.save()).unwrap();
        let sent: Vec<Value> = out.stdin.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let mut asked = sent.iter().filter(|sent| sent["method"].is_string()).filter_map(|sent| sent["id"].as_u64());
        self.last = asked.next_back().unwrap_or(self.last);
        let mut events = vec![];
        for event in out.events {
            match event {
                Event::Offers(known) => self.known = known,
                Event::Log(level, text) => self.logged.push(format!("{level:?} {text}")),
                event => events.push(event),
            }
        }
        (events, sent)
    }

    fn command(&mut self, command: Command) -> (Vec<Event>, Vec<Value>) {
        let mut out = Out::default();
        self.codec.command(command, &mut out);
        self.turn(out)
    }

    fn line(&mut self, line: &str) -> (Vec<Event>, Vec<Value>) {
        let mut out = Out::default();
        self.codec.line(line, &mut out);
        self.turn(out)
    }

    /// It answers the last request.
    fn answers(&mut self, result: Value) -> (Vec<Event>, Vec<Value>) {
        self.line(&json!({ "jsonrpc": "2.0", "id": self.last, "result": result }).to_string())
    }

    fn refuses(&mut self, code: i64, message: &str) -> (Vec<Event>, Vec<Value>) {
        self.line(&json!({ "id": self.last, "error": { "code": code, "message": message } }).to_string())
    }

    fn says(&mut self, update: Value) -> Vec<Event> {
        self.line(&json!({ "method": "session/update", "params": { "sessionId": "s", "update": update } }).to_string())
            .0
    }

    fn text(&mut self, text: &str) -> Vec<Event> {
        self.says(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }))
    }

    fn asks(&mut self, call: Value, options: Value) -> (Vec<Event>, Vec<Value>) {
        let params = json!({ "sessionId": "s", "toolCall": call, "options": options });
        self.line(&json!({ "id": 7, "method": "session/request_permission", "params": params }).to_string())
    }

    fn adapt(&mut self, from: &Session, to: &Session) -> bool {
        self.codec.adapt(from, to, &mut Out::default())
    }
}

fn session(program: &str, args: &[&str]) -> Session {
    let args = args.iter().map(ToString::to_string).collect();
    let name = program.rsplit('/').next().unwrap_or_default().into();
    Session { program: program.into(), args, name, cwd: "/project".into(), ..Session::default() }
}

fn prompt(text: &str) -> Command {
    Command::Prompt(Prompt { text: text.into(), ..Prompt::default() })
}

fn steer(text: &str) -> Command {
    Command::Steer(Prompt { text: text.into(), ..Prompt::default() })
}

fn failed(events: &[Event]) -> (Failure, &str) {
    match events.last() {
        Some(Event::Done(Outcome::Failed { why, message })) => (*why, message),
        other => panic!("{other:?}"),
    }
}

fn card(events: &[Event]) -> &Tool {
    match events {
        [Event::Tool(tool)] => tool,
        other => panic!("{other:?}"),
    }
}

/// The method and the parameters of the only thing that was sent.
fn only(sent: &[Value]) -> (&str, &Value) {
    let [sent] = sent else { panic!("{sent:?}") };
    (sent["method"].as_str().unwrap_or_default(), &sent["params"])
}

#[test]
fn a_call_grows_then_ends() {
    let (mut talk, _) = Talk::answering(&session("opencode", &["acp"]), json!({}), json!({ "sessionId": "s" }));
    let text = |text: &str| json!([{ "type": "content", "content": { "type": "text", "text": text } }]);
    let call = |status: &str, more: Value| {
        let mut update = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c", "status": status });
        update.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        update
    };
    talk.says(json!({ "sessionUpdate": "tool_call", "toolCallId": "c", "title": "bash", "rawInput": {} }));
    let running = call("in_progress", json!({ "title": "ls", "rawInput": { "command": "ls" } }));
    let events = talk.says(running.clone());
    assert_eq!((card(&events).name.as_str(), &card(&events).input), ("ls", &json!({ "command": "ls" })));
    assert_eq!(talk.says(running), [], "nothing changed");
    let output = |text: &str| [Event::Output { tool_id: "c".into(), text: text.into() }];
    assert_eq!(talk.says(call("in_progress", json!({ "content": text("one\n") }))), output("one\n"));
    assert_eq!(talk.says(call("in_progress", json!({ "content": text("one\ntwo\n") }))), output("two\n"));

    let content = json!([text("Edited.")[0], { "type": "diff", "path": "a", "newText": "b" }]);
    let events = talk.says(call("completed", json!({ "content": content, "rawOutput": { "output": "all" } })));
    let ended = card(&events);
    assert_eq!((ended.status, ended.output.as_deref()), (ToolStatus::Done, Some("all")));
    let diff = Document::Diff { path: "a".into(), old_text: String::new(), new_text: "b".into() };
    assert_eq!(ended.documents, [Document::Markdown { title: None, text: "Edited.".into() }, diff]);
}

#[test]
fn what_was_added_to_a_turn_that_fails_is_given_back() {
    let (mut talk, _) = Talk::answering(&session("opencode", &["acp"]), json!({}), json!({ "sessionId": "s" }));
    let more = Prompt { text: "more".into(), added: Some(7), ..Prompt::default() };
    assert_eq!(talk.command(Command::Steer(more)), (vec![], vec![]), "it follows the answer to the prompt");
    let (events, _) = talk.refuses(-32603, "it broke");
    assert_eq!((&events[0], failed(&events)), (&Event::Untold(7), (Failure::Other, "it broke")));
}

#[test]
fn only_what_answers_the_prompt_is_shown_and_counted() {
    let (mut talk, _) = Talk::open(&Session { resume: Some("s".into()), ..session("opencode", &["acp"]) });
    let window = json!({ "sessionUpdate": "usage_update", "used": 9, "size": 100 });
    talk.answers(json!({ "agentCapabilities": { "loadSession": true } }));
    assert_eq!(talk.text("said before"), []);
    assert_eq!(talk.says(window.clone()), []);
    let modes = json!({ "currentModeId": "plan", "availableModes": [{ "id": "plan" }, { "id": "build" }] });
    assert_eq!(only(&talk.answers(json!({ "modes": modes })).1).0, "session/set_mode");
    assert_eq!(talk.says(window.clone()), [Event::Context { tokens: 9, window: Some(100) }], "it is open");
    talk.answers(json!({}));
    talk.command(prompt("hello"));
    let chunk = |id: &str, text: &str| json!({ "sessionUpdate": "agent_message_chunk", "messageId": id, "content": { "type": "text", "text": text } });
    assert_eq!(talk.says(chunk("a", "one ")), [Event::Text("one ".into())]);
    assert_eq!(talk.says(chunk("a", "two")), [Event::Text("two".into())]);
    assert_eq!(talk.says(chunk("b", "three")), [Event::Text("\n\nthree".into())]);
    assert_eq!(talk.says(window), [Event::Context { tokens: 9, window: Some(100) }]);
    let usage = json!({ "inputTokens": 3, "outputTokens": 2, "cachedReadTokens": 1 });
    let (events, _) = talk.answers(json!({ "stopReason": "max_tokens", "usage": usage }));
    let usage = Usage { input_tokens: 3, output_tokens: 2, cache_read_tokens: 1, ..Usage::default() };
    assert_eq!(events[0], Event::Usage(usage));
    assert_eq!(failed(&events), (Failure::Other, "the agent stopped: max_tokens"));
}

/// Recorded from OpenCode 2.6.6, with its ids cut.
#[test]
fn opencode_2_tells_when_it_compacts_and_tries_again() {
    let info = json!({ "name": "OpenCode", "version": "2.6.6" });
    let (mut talk, _) = Talk::answering(&session("opencode2", &["acp"]), info, json!({ "sessionId": "s" }));
    let mut told = |meta: Value| talk.says(json!({ "sessionUpdate": "session_info_update", "_meta": meta }));

    let started = told(json!({ "opencode/compaction": { "status": "started", "messageId": "m", "reason": "manual" } }));
    assert!(matches!(&started[..], [Event::Progress { phase: Phase::Compacting, detail: None }]), "{started:?}");
    let ended = told(json!({ "opencode/compaction": { "status": "completed", "messageId": "m", "reason": "manual" } }));
    let [Event::Part(part)] = &ended[..] else { panic!("{ended:?}") };
    assert!(matches!(part.0, Part::Compaction { trigger: Trigger::Manual, .. }), "{ended:?}");

    let retry = told(json!({ "opencode/retry": { "attempt": 2, "nextRetryAt": "2026-12-21T23:55:35.007Z",
        "error": { "type": "provider.rate-limit", "message": "slow down", "status": 429 } } }));
    let [Event::Progress { phase: Phase::Retrying, detail: Some(why) }] = &retry[..] else { panic!("{retry:?}") };
    assert_eq!(why, "slow down");
    assert!(told(json!({ "opencode/retry": null })).is_empty());
}

/// What a turn cost is what it added to the conversation, which another process may have begun.
#[test]
fn a_turn_costs_what_it_added() {
    let opencode = Session { resume: Some("s".into()), spent: Some(2.0), ..session("opencode", &["acp"]) };
    let (mut talk, _) = Talk::open(&opencode);
    talk.command(prompt("hello"));
    talk.answers(json!({ "agentCapabilities": { "loadSession": true } }));
    talk.answers(json!({}));
    let costs = |talk: &mut Talk, of: &str, amount: f64| {
        let update = json!({ "sessionUpdate": "usage_update", "used": 0, "size": 0, "cost": { "amount": amount, "currency": "USD" } });
        let told = json!({ "method": "session/update", "params": { "sessionId": of, "update": update } });
        assert_eq!(talk.line(&told.to_string()).0, []);
    };
    let ends = |talk: &mut Talk| match &talk.answers(json!({ "stopReason": "end_turn" })).0[..] {
        [Event::Usage(usage), .., Event::Done(Outcome::Done)] => usage.cost_usd_equivalent,
        [Event::Done(Outcome::Done)] => None,
        [Event::CountsAnew, Event::Usage(usage), Event::Done(Outcome::Done)] => {
            usage.cost_usd_equivalent.map(|cost| -cost)
        }
        other => panic!("{other:?}"),
    };
    costs(&mut talk, "s", 2.5);
    assert_eq!(ends(&mut talk), Some(0.5));
    talk.command(prompt("again"));
    costs(&mut talk, "a subagent of it", 2.75);
    assert_eq!(ends(&mut talk), Some(0.25));
    talk.command(prompt("again"));
    assert_eq!(ends(&mut talk), None, "it said nothing of this one");

    let (mut talk, _) = Talk::open(&opencode);
    talk.command(prompt("hello"));
    talk.answers(json!({ "agentCapabilities": { "loadSession": true } }));
    talk.answers(json!({}));
    costs(&mut talk, "s", 0.5);
    assert_eq!(ends(&mut talk), Some(-0.5), "it began again at zero");
}

#[test]
fn a_summary_empties_the_window_and_its_failure_is_that_of_the_turn() {
    let (mut talk, _) = Talk::answering(&session("opencode", &["acp"]), json!({}), json!({ "sessionId": "s" }));
    let told =
        |id: &str, status: &str| json!({ "sessionUpdate": "compaction_update", "compactionId": id, "status": status });
    let phase = |phase| Event::Progress { phase, detail: None };
    assert_eq!(talk.says(told("a", "in_progress")), [phase(Phase::Compacting)]);
    assert_eq!(talk.says(told("a", "completed")), [Event::Emptied, phase(Phase::Working)]);
    assert_eq!(talk.says(told("a", "completed")), [phase(Phase::Working)], "it ended once");
    talk.answers(json!({ "stopReason": "end_turn" }));
    assert_eq!(talk.says(told("b", "completed")), [Event::Emptied, phase(Phase::Working)], "with nothing asked of it");

    let (_, sent) = talk.command(Command::Compact);
    assert_eq!(only(&sent).1["prompt"][0]["text"], "/compact");
    let mut failed_one = told("c", "failed");
    failed_one["error"] = json!("the summary is empty");
    talk.says(failed_one);
    let (events, _) = talk.answers(json!({ "stopReason": "end_turn" }));
    assert_eq!(failed(&events), (Failure::Other, "the summary is empty"));
}

#[test]
fn what_a_card_cannot_show_is_said_instead() {
    let (mut talk, _) = Talk::answering(&session("vibe-acp", &[]), json!({}), json!({ "sessionId": "s" }));
    let says = |id: &str, content: Value, talk: &mut Talk| {
        let events = talk.says(
            json!({ "sessionUpdate": "tool_call", "toolCallId": id, "status": "completed", "content": [content] }),
        );
        card(&events).clone()
    };
    let long = "\u{e9}".repeat(65_540);
    let text = says("a", json!({ "type": "content", "content": { "type": "text", "text": long } }), &mut talk);
    let [Document::Markdown { title: None, text: shown }] = &text.documents[..] else { panic!("{text:?}") };
    assert!(shown.ends_with("\n[cut at 65536 characters]") && shown.chars().count() == 65_536 + 26, "{}", shown.len());
    let diff = says("b", json!({ "type": "diff", "path": "a.rs", "oldText": "", "newText": long }), &mut talk);
    let text = "The change is too large to show here (65540 characters).".into();
    assert_eq!(diff.documents, [Document::Markdown { title: Some("a.rs".into()), text }]);
    let data = "A".repeat(3 << 20);
    let image = says(
        "c",
        json!({ "type": "content", "content": { "type": "image", "mimeType": "image/png", "data": data } }),
        &mut talk,
    );
    let text = "The image is too large to show: 3.0 MB of base64, over the 2.0 MB cap.".into();
    assert_eq!(image.documents, [Document::Markdown { title: None, text }]);
}

/// A message that waits in the composer can be told between two calls, but not in the middle of something.
#[test]
fn a_prompt_makes_way_between_two_calls() {
    let (mut talk, _) = Talk::answering(&session("vibe-acp", &[]), json!({}), json!({ "sessionId": "s" }));
    let yields = |talk: &mut Talk| {
        let mut out = Out::default();
        talk.codec.yields(&mut out);
        talk.turn(out).1
    };
    let options = json!([{ "optionId": "yes", "name": "Yes", "kind": "allow_once" }]);
    talk.asks(json!({ "toolCallId": "c", "title": "ls" }), options);
    assert_eq!(yields(&mut talk), [] as [Value; 0], "a person has something to answer");
    talk.command(Command::Answer { ask: "7".into(), reply: Reply::Allow { always: false } });
    assert_eq!(yields(&mut talk), [] as [Value; 0], "what was allowed is about to run");
    talk.says(json!({ "sessionUpdate": "tool_call", "toolCallId": "c", "title": "ls", "status": "completed" }));
    assert_eq!(only(&yields(&mut talk)).0, "session/cancel");
    assert_eq!(yields(&mut talk), [] as [Value; 0], "it was asked already");
    assert_eq!(talk.answers(json!({ "stopReason": "end_turn" })).0, [Event::Done(Outcome::Done)], "it was done anyway");
}

/// A shell command that runs on after the answer keeps the process open, until the agent says that it ended.
#[test]
fn what_a_prompt_leaves_running_is_the_conversations() {
    let (mut talk, _) = Talk::answering(&session("opencode", &["acp"]), json!({}), json!({ "sessionId": "s" }));
    let call = |status: &str| {
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c", "kind": "execute", "title": "Serve",
        "status": status, "rawInput": { "command": "serve", "run_in_background": true } })
    };
    talk.says(call("in_progress"));
    let (events, _) = talk.answers(json!({ "stopReason": "end_turn" }));
    let [Event::Background(left), Event::Done(Outcome::Done)] = &events[..] else { panic!("{events:?}") };
    assert_eq!((left[0].id.as_str(), left[0].description.as_str()), ("c", "serve"));
    let over = Event::Over { id: "c".into(), state: BackgroundState::Completed };
    assert_eq!(talk.says(call("completed")), [over, Event::Background(vec![])]);
}

/// The mode goes at once, for what it allows must not wait. The turn is on an effort once the agent took it.
#[test]
fn a_change_reaches_the_prompt_that_runs() {
    let option = |id: &str, category: &str, values: &[&str]| {
        let rows: Vec<_> = values.iter().map(|value| json!({ "value": value })).collect();
        json!({ "id": id, "category": category, "currentValue": values[0], "options": rows })
    };
    let options =
        json!([option("e", "thought_level", &["low", "high", "max"]), option("m", "mode", &["build", "plan"])]);
    let from = Session { effort: Some("low".into()), ..session("opencode", &["acp"]) };
    let told = json!({ "sessionId": "s", "configOptions": options });
    let (mut talk, _) = Talk::answering(&from, json!({}), told);
    let adapts = |talk: &mut Talk, from: &Session, to: &Session| {
        let mut out = Out::default();
        let now = talk.codec.adapt_now(from, to, &mut out);
        (now, talk.turn(out).1)
    };
    let on = |effort: &str, permission_mode| Session { effort: Some(effort.into()), permission_mode, ..from.clone() };
    let wanted = on("high", PermissionMode::Plan);
    let (now, sent) = adapts(&mut talk, &from, &wanted);
    assert_eq!(now, on("low", PermissionMode::Plan));
    let values: Vec<_> = sent.iter().map(|sent| sent["params"]["value"].as_str().unwrap()).collect();
    assert_eq!(values, ["high", "plan"]);
    assert_eq!(adapts(&mut talk, &now, &wanted), (now.clone(), vec![]), "it was asked already");
    let took = json!({ "id": sent[0]["id"], "result": {} }).to_string();
    assert_eq!(talk.line(&took).0, [Event::Adapted]);
    assert_eq!(adapts(&mut talk, &now, &wanted), (wanted.clone(), vec![]));

    let more = on("max", PermissionMode::Plan);
    assert_eq!(adapts(&mut talk, &wanted, &more).0, wanted);
    assert_eq!(talk.refuses(-32603, "not now"), (vec![], vec![]));
    assert_eq!(talk.logged, ["Warn acp: the agent refused the thought_level max: not now"]);
    assert_eq!(adapts(&mut talk, &wanted, &more), (wanted, vec![]), "it is not asked twice");
}

/// Whoever wonders why an agent works another way than it was asked to finds it in the log.
#[test]
fn what_an_agent_does_not_do_is_in_the_log() {
    let wanted = Session { effort: Some("max".into()), ..session("opencode", &["acp"]) };
    let modes = json!({ "currentModeId": "chat", "availableModes": [{ "id": "chat" }, { "id": "plan" }] });
    let levels =
        json!([{ "id": "e", "category": "thought_level", "currentValue": "low", "options": [{ "value": "low" }] }]);
    let told = json!({ "sessionId": "s", "modes": modes, "configOptions": levels });
    let (mut talk, _) = Talk::answering(&wanted, json!({}), told);
    let missing = [
        "Warn acp: the agent offers no thought_level option with the value max",
        "Warn acp: no session mode matches the permission mode default; the agent offers chat, plan",
    ];
    assert_eq!(talk.logged, missing);
    talk.again("more");
    assert_eq!(talk.logged, missing, "once is enough");
    talk.says(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "plan" }));
    assert_eq!(talk.logged[2], "Info acp: the agent switched to the session mode plan");
    assert!(talk.adapt(&wanted, &Session { permission_mode: PermissionMode::Plan, ..wanted.clone() }));
    assert_eq!(only(&talk.again("more").1).0, "session/prompt", "it is in that mode already");
}
