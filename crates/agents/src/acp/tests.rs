//! What agents that this machine may not have answer, line by line.

use super::*;
use crate::{About, Ask, Protocol, Reply};
use api::{
    messages::{Document, Part, Tool, ToolStatus, Trigger},
    questions::QuestionAnswer,
    threads::{PermissionMode, Phase},
};

/// A conversation with an agent whose part the test plays. The codec goes through its saved form at every step.
struct Talk {
    codec: Box<dyn Codec>,
    /// The id of the last request.
    last: u64,
}

impl Talk {
    fn open(session: &Session) -> (Self, Vec<Value>) {
        let mut out = Out::default();
        let codec = Protocol::Acp.open(session, &mut out);
        let mut talk = Self { codec, last: 0 };
        let sent = talk.turn(out).1;
        (talk, sent)
    }

    /// With a conversation open, which answered `told`, and a prompt it has.
    fn answering(session: &Session, info: Value, told: Value) -> (Self, Vec<Value>) {
        let mut talk = Self::open(session).0;
        talk.answers(json!({ "agentInfo": info, "agentCapabilities": { "loadSession": true } }));
        let (_, mut sent) = talk.answers(told);
        assert!(sent.is_empty(), "nothing is said before a prompt: {sent:?}");
        sent = talk.command(prompt("hello")).1;
        (talk, sent)
    }

    fn turn(&mut self, out: Out) -> (Vec<Event>, Vec<Value>) {
        self.codec = Protocol::Acp.resume(self.codec.save()).unwrap();
        let sent: Vec<Value> = out.stdin.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let mut asked = sent.iter().filter(|sent| sent["method"].is_string()).filter_map(|sent| sent["id"].as_u64());
        self.last = asked.next_back().unwrap_or(self.last);
        (out.events, sent)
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
    Session { program: program.into(), args, cwd: "/project".into(), ..Session::default() }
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
fn grok_has_its_mode_on_its_command_line_and_its_effort_with_its_model() {
    let grok = session("/home/me/.grok/bin/grok", &["agent", "stdio"]);
    let args = |mode| launch(&Session { permission_mode: mode, ..grok.clone() }).args.join(" ");
    assert_eq!(args(PermissionMode::Plan), "--permission-mode plan agent stdio");
    assert_eq!(args(PermissionMode::Yolo), "agent --always-approve stdio");

    let efforts = json!([{ "id": "high", "label": "High Effort" }, { "id": "low", "label": "Low Effort" }]);
    let model =
        |id: &str| json!({ "modelId": id, "_meta": { "reasoningEffort": "high", "reasoningEfforts": efforts } });
    let models = json!({ "currentModelId": "grok-4.6", "availableModels": [model("grok-4.6"), model("grok-4.5")] });
    let info = json!({ "name": "grok", "version": "1.0.13" });
    let (mut talk, sent) = Talk::answering(&grok, info, json!({ "sessionId": "s", "models": models }));
    assert_eq!(only(&sent).0, "session/prompt", "it is on the model and the effort it chose");
    assert_eq!(talk.line(r#"{"method":"_x.ai/models/update","params":{}}"#), (vec![], vec![]));

    let (_, sent) = talk.command(steer("in French"));
    assert_eq!(only(&sent), ("_x.ai/interject", &json!({ "sessionId": "s", "text": "in French" })));
    // It does not take them: they are the next prompt.
    let first = talk.last - 1;
    assert_eq!(talk.refuses(-32603, "no"), (vec![], vec![]));
    let ended = json!({ "id": first, "result": { "stopReason": "end_turn" } });
    let (events, sent) = talk.line(&ended.to_string());
    assert_eq!(events, [Event::Model("grok-4.6".into())], "the same turn goes on");
    assert_eq!(only(&sent).1["prompt"][0]["text"], "in French");
    assert_eq!(talk.answers(json!({ "stopReason": "end_turn" })).0, [Event::Done(Outcome::Done)]);

    let low = Session { model: Some("grok-4.5".into()), effort: Some("low".into()), ..grok.clone() };
    assert!(!talk.adapt(&grok, &Session { permission_mode: PermissionMode::Plan, ..low.clone() }));
    assert!(talk.adapt(&grok, &low));
    let (_, sent) = talk.command(prompt("more"));
    let params = json!({ "sessionId": "s", "modelId": "grok-4.5", "_meta": { "reasoningEffort": "low" } });
    assert_eq!(only(&sent), ("session/set_model", &params));
    // One request gives both, and goes out once for each.
    assert_eq!(only(&talk.answers(json!({})).1), ("session/set_model", &params));
    assert_eq!(only(&talk.answers(json!({})).1).0, "session/prompt");
}

#[test]
fn hermes_answers_nothing_for_a_conversation_it_lost() {
    let hermes = Session { resume: Some("old".into()), ..session("hermes", &["acp"]) };
    let (mut talk, _) = Talk::open(&hermes);
    talk.command(prompt("hello"));
    let about = json!({ "agentInfo": { "name": "hermes-agent" }, "agentCapabilities": { "loadSession": true } });
    assert_eq!(only(&talk.answers(about.clone()).1).0, "session/load");
    assert_eq!(failed(&talk.answers(json!({})).0).0, Failure::Lost);

    let hermes = session("hermes", &["acp"]);
    let (mut talk, _) = Talk::open(&hermes);
    talk.command(prompt("hello"));
    assert_eq!(only(&talk.answers(about).1).0, "session/new");
    let mode = |id: &str| json!({ "id": id, "name": id });
    let modes = json!({ "currentModeId": "default",
        "availableModes": [mode("default"), mode("accept_edits"), mode("dont_ask")] });
    let models = json!({ "currentModelId": "a", "availableModels": [] });
    let (events, sent) = talk.answers(json!({ "sessionId": "s", "modes": modes, "models": models }));
    let opened = vec![Event::Session { id: "s".into(), resume_at: None }, Event::Model("a".into())];
    assert_eq!((events, only(&sent).0), (opened, "session/prompt"));
    talk.answers(json!({ "stopReason": "end_turn" }));

    assert!(talk.adapt(&hermes, &Session { permission_mode: PermissionMode::AcceptEdits, ..hermes.clone() }));
    let (_, sent) = talk.command(prompt("again"));
    assert_eq!(only(&sent), ("session/set_mode", &json!({ "sessionId": "s", "modeId": "accept_edits" })));
    talk.answers(json!({}));

    // It asks before it names the call, and offers more than one way to say always.
    let call = json!({ "toolCallId": "perm-check-1", "title": "Edit notes.md", "rawInput": { "path": "notes.md" } });
    let option = |id: &str, kind: &str| json!({ "optionId": id, "name": id, "kind": kind });
    let options = json!([
        option("allow_once", "allow_once"),
        option("allow_session", "allow_always"),
        option("allow_always", "allow_always"),
        option("deny", "reject_once"),
        option("deny_always", "reject_always")
    ]);
    for (reply, picked) in [
        (Reply::Allow { always: false }, "allow_once"),
        (Reply::Allow { always: true }, "allow_session"),
        (Reply::Deny, "deny"),
    ] {
        let (events, _) = talk.asks(call.clone(), options.clone());
        let about = About::Permission {
            tool: "Edit notes.md".into(),
            input: json!({ "path": "notes.md" }),
            description: Some("Edit notes.md".into()),
        };
        assert_eq!(events, [Event::Ask(Box::new(Ask { id: "7".into(), about }))]);
        let (_, sent) = talk.command(Command::Answer { ask: "7".into(), reply });
        assert_eq!(sent[0]["result"]["outcome"], json!({ "outcome": "selected", "optionId": picked }));
    }
}

#[test]
fn vibe_thinks_under_another_name() {
    let option = |id: &str, category: &str, current: &str, values: [&str; 3]| {
        let values = values.map(|value| json!({ "value": value, "name": value }));
        json!({ "id": id, "category": category, "type": "select", "currentValue": current, "options": values })
    };
    let options = |thinking, mode| {
        json!([
            option("t", "thinking", thinking, ["off", "low", "high"]),
            option("m", "mode", mode, ["ask", "accept-edits", "auto-approve"])
        ])
    };
    let vibe = Session {
        effort: Some("high".into()),
        permission_mode: PermissionMode::BypassPermissions,
        ..session("vibe-acp", &[])
    };
    let info = json!({ "name": "@mistralai/mistral-vibe", "title": "Mistral Vibe" });
    let told = json!({ "sessionId": "s", "configOptions": options("off", "accept-edits") });
    let (mut talk, sent) = Talk::answering(&vibe, info, told);
    let set = |id: &str, value: &str| json!({ "sessionId": "s", "configId": id, "value": value });
    assert_eq!(only(&sent), ("session/set_config_option", &set("t", "high")));
    let (_, sent) = talk.answers(json!({ "configOptions": options("high", "accept-edits") }));
    assert_eq!(only(&sent), ("session/set_config_option", &set("m", "auto-approve")));
    // It keeps the mode it has: that is no reason not to answer.
    assert_eq!(only(&talk.refuses(-32602, "no").1).0, "session/prompt");
}

#[test]
fn antigravity_has_ways_of_its_own() {
    let program = session("/agents/agy_acp_server.par", &["--uid="]);
    let (_, sent) = Talk::open(&program);
    assert_eq!(only(&sent).1["clientInfo"]["name"], "zed");
    let info = json!({ "name": "agy", "version": "1.4.5" });
    let (mut talk, _) = Talk::open(&program);
    let (_, sent) = talk.answers(json!({ "agentInfo": info }));
    let off = json!({ "antigravity": { "disabledTools": ["run_workflow", "invoke_subagent"] } });
    assert_eq!(only(&sent).1["_meta"], off);

    let (mut talk, _) = Talk::answering(&program, info, json!({ "sessionId": "s" }));
    assert_eq!(talk.line("Open https://accounts.google.com/o/oauth2 to sign in"), (vec![], vec![]));

    let command = json!({ "CommandLine": "ls", "Cwd": "/project" });
    let events = talk.says(json!({ "sessionUpdate": "tool_call", "toolCallId": "c", "title": "Run ls",
        "status": "in_progress", "rawInput": command }));
    let input = json!({ "CommandLine": "ls", "Cwd": "/project", "command": "ls", "cwd": "/project" });
    assert_eq!(card(&events).input, input);
    let output = json!({ "combinedOutput": "notes.md\n", "formatted_output": "notes.md\n", "exitCode": 0 });
    let done = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c", "status": "completed",
        "rawOutput": output });
    let events = talk.says(done.clone());
    assert_eq!(card(&events).output.as_deref(), Some("notes.md\n[exit 0]"));
    assert_eq!(talk.says(done), [], "a call ends once");

    let options = json!([{ "optionId": "a", "name": "This one", "kind": "allow_once" }]);
    let (events, _) = talk.asks(json!({ "toolCallId": "interaction_1", "title": "Which one?" }), options);
    let [Event::Ask(ask)] = &events[..] else { panic!("{events:?}") };
    assert!(matches!(&ask.about, About::Question { text, options, .. } if text == "Which one?" && options.len() == 1));
    let answer = QuestionAnswer { option_ids: vec!["a".into()], ..QuestionAnswer::default() };
    let (_, sent) = talk.command(Command::Answer { ask: "7".into(), reply: Reply::Answered(answer) });
    assert_eq!(sent[0]["result"]["outcome"]["optionId"], "a");

    // Its failures come as its last words, and only as the last.
    assert_eq!(talk.text("Agent execution error: is what I looked for."), []);
    let events = talk.says(json!({ "sessionUpdate": "tool_call", "toolCallId": "d", "title": "Look" }));
    assert!(matches!(&events[..], [Event::Text(_), Event::Tool(_)]), "{events:?}");
    assert_eq!(talk.text("Usage Limit Reached\n\nYou have reached your current quota for this period."), []);
    let (events, _) = talk.answers(json!({ "stopReason": "end_turn" }));
    assert_eq!(failed(&events).0, Failure::Limit { resets_at: None });

    talk.command(prompt("again"));
    talk.command(Command::Interrupt);
    assert_eq!(talk.answers(json!({ "stopReason": "end_turn" })).0, [Event::Done(Outcome::Stopped)]);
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
fn a_conversation_that_does_not_open_is_kept_unless_it_is_gone() {
    let (mut talk, _) = Talk::open(&Session { resume: Some("s".into()), ..session("opencode", &["acp"]) });
    let about = json!({ "agentCapabilities": { "sessionCapabilities": { "resume": {} } } });
    assert_eq!(only(&talk.answers(about).1).0, "session/resume");
    for (error, why) in [
        (json!({ "code": -32603, "message": "Internal error: disk full" }), Failure::Other),
        (json!({ "code": -32000, "message": "Authentication required" }), Failure::SignedOut),
        // OpenCode 2, then 1.
        (json!({ "code": -32602, "message": "Invalid params: session not found: s" }), Failure::Lost),
        (
            json!({ "code": -32603, "message": "Internal error: OpenCode service failure", "data": { "service": "session" } }),
            Failure::Lost,
        ),
    ] {
        let mut talk = Talk { codec: Protocol::Acp.resume(talk.codec.save()).unwrap(), last: talk.last };
        talk.command(prompt("hello"));
        let (events, _) = talk.line(&json!({ "id": talk.last, "error": error }).to_string());
        assert_eq!(failed(&events).0, why);
        assert_eq!(only(&talk.command(prompt("hello")).1).0, "session/resume", "the core decides what to forget");
    }
}

#[test]
fn what_was_added_to_a_turn_that_fails_is_given_back() {
    let (mut talk, _) = Talk::answering(&session("opencode", &["acp"]), json!({}), json!({ "sessionId": "s" }));
    let more = Prompt { text: "more".into(), added: Some(7), ..Prompt::default() };
    assert_eq!(talk.command(Command::Steer(more)), (vec![], vec![]), "it follows the answer to the prompt");
    let (events, _) = talk.refuses(-32603, "it broke");
    assert_eq!((&events[0], failed(&events).0), (&Event::Untold(7), Failure::Other));
}

#[test]
fn only_what_answers_the_prompt_is_shown_and_counted() {
    let (mut talk, _) = Talk::open(&Session { resume: Some("s".into()), ..session("opencode", &["acp"]) });
    let window = json!({ "sessionUpdate": "usage_update", "used": 9, "size": 100 });
    talk.answers(json!({}));
    assert_eq!(talk.text("said before"), []);
    assert_eq!(talk.says(window.clone()), []);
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
    assert_eq!(failed(&events), (Failure::Other, "The agent stopped: max_tokens."));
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

/// OpenCode's option, with its groups, then what Grok sends beside it.
#[test]
fn the_models_of_an_agent_are_listed() {
    let option = json!({ "id": "model", "category": "model", "currentValue": "a/two", "options": [
        { "group": "a", "name": "A", "options": [{ "value": "a/one", "name": "One" }, { "value": "a/two", "name": "Two" }] },
        { "value": "b", "name": "B" },
    ] });
    let grok = json!({
        "configOptions": [option],
        "models": { "currentModelId": "grok-5", "availableModels": [{ "modelId": "grok-5", "name": "Grok 5", "_meta": {
            "reasoningEfforts": [{ "id": "high", "label": "High", "default": true }, { "id": "low", "label": "Low" }] } }] },
    });
    let listed = |agent| {
        let model = |model: api::providers::Model| {
            let effort = model.effort.map(|effort| (effort.levels.len(), effort.default.unwrap()));
            (model.id, model.default, effort)
        };
        options::models(&grok, agent).into_iter().map(model).collect::<Vec<_>>()
    };
    let plain = |id: &str, default| (id.to_string(), default, None);
    assert_eq!(listed(Agent::Other), [plain("a/one", false), plain("a/two", true), plain("b", false)]);
    assert_eq!(listed(Agent::Grok), [("grok-5".into(), true, Some((2, "high".into())))]);
}
