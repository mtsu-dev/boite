//! Lines Claude Code 2.1 really wrote, cut down to what is read of them.

mod alone;
mod answers;
mod asks;
mod changes;
mod fits;
mod room;
mod starts;
mod steps;
mod words;

use super::*;
use crate::{Cached, Compaction, Failure, Launch, Protocol, Reply};
use api::{
    context::ContextMode,
    messages::{Document, Part, ToolStatus},
    questions::QuestionAnswer,
    threads::{BackgroundKind, BackgroundState},
};

fn limited(tokens: u64) -> Session {
    Session { compaction: Some(Compaction { tokens: Some(tokens), ..Compaction::default() }), ..Session::default() }
}

/// A conversation that moves to another core after every line.
struct Talk(Box<dyn Codec>);

impl Talk {
    fn new(session: &Session) -> Self {
        Self(Protocol::Claude.open(session, &mut Out::default()))
    }

    fn does(&mut self, act: impl FnOnce(&mut dyn Codec, &mut Out)) -> (Vec<Event>, Vec<Value>) {
        let mut out = Out::default();
        act(&mut *self.0, &mut out);
        self.0 = Protocol::Claude.resume(&self.0.save()).unwrap();
        (out.events, out.stdin.lines().map(|line| serde_json::from_str(line).unwrap()).collect())
    }

    /// Without what only the log has.
    fn reads(&mut self, lines: impl IntoIterator<Item = Value>) -> Vec<Event> {
        let read = |line: Value| self.does(|codec, out| codec.line(&line.to_string(), out)).0;
        lines.into_iter().flat_map(read).filter(|event| !matches!(event, Event::Log(..))).collect()
    }

    fn command(&mut self, command: Command) -> Vec<Value> {
        self.does(|codec, out| codec.command(command, out)).1
    }

    /// Sends a prompt, and gives the name it goes by.
    fn prompt(&mut self, text: &str) -> String {
        let sent = self.command(Command::Prompt(Prompt { text: text.into(), ..Prompt::default() }));
        sent.last().unwrap()["uuid"].as_str().unwrap().into()
    }

    fn asks(&mut self, tool: &str, about: Value) -> (Vec<Event>, Vec<Value>) {
        let mut request = json!({ "subtype": "can_use_tool", "tool_name": tool, "input": { "command": "ls" } });
        request.as_object_mut().unwrap().extend(about.as_object().unwrap().clone());
        let line = json!({ "type": "control_request", "request_id": "r1", "request": request });
        self.does(|codec, out| codec.line(&line.to_string(), out))
    }
}

fn state(id: &str, state: &str) -> Value {
    json!({ "type": "command_lifecycle", "command_uuid": id, "state": state })
}

fn init() -> Value {
    json!({ "type": "system", "subtype": "init", "session_id": "s1", "model": "claude-sonnet-5-6[1m]",
        "permissionMode": "default" })
}

fn stream(event: Value) -> Value {
    json!({ "type": "stream_event", "event": event, "parent_tool_use_id": null })
}

fn result(more: Value) -> Value {
    let mut line = json!({ "type": "result", "subtype": "success", "is_error": false, "result": "",
        "modelUsage": { "claude-sonnet-5-6[1m]": { "contextWindow": 1_000_000 } },
        "model_usage_since_last_result": { "claude-sonnet-5-6[1m]": { "inputTokens": 1000, "outputTokens": 50,
            "cacheReadInputTokens": 200, "cacheCreationInputTokens": 0, "costUSD": 0.5 } } });
    line.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    line
}

fn usage(results: u32) -> Event {
    let times = u64::from(results);
    Event::Usage(Usage {
        input_tokens: 1000 * times,
        output_tokens: 50 * times,
        cache_read_tokens: 200 * times,
        cost_usd_equivalent: Some(0.5 * f64::from(results)),
        ..Usage::default()
    })
}

/// What it gives when it counted nothing more.
fn none() -> Usage {
    Usage { cache_write_hour_tokens: Some(0), cost_usd_equivalent: Some(0.0), ..Usage::default() }
}

const MODEL: &str = "claude-sonnet-5-6";

/// It answers a prompt.
fn begun() -> Talk {
    let mut talk = Talk::new(&Session { model: Some(MODEL.into()), ..Session::default() });
    let prompt = talk.prompt("one");
    talk.reads([state(&prompt, "started"), init()]);
    talk
}

#[test]
fn an_edit_is_written_then_done() {
    let mut talk = Talk::new(&Session::default());
    let prompt = talk.prompt("fix it");
    let asks = json!({ "type": "system", "subtype": "status", "status": "requesting" });
    let events = talk.reads([state(&prompt, "queued"), state(&prompt, "started"), init(), asks]);
    assert_eq!(events, [Event::Session { id: "s1".into(), resume_at: None }, Event::phase(Phase::Waiting)]);

    let input = json!({ "file_path": "/a", "old_string": "x", "new_string": "y" });
    let written = [
        json!({ "type": "message_start", "message": { "id": "m1", "model": "claude-sonnet-5-6",
            "usage": { "input_tokens": 1000, "cache_creation_input_tokens": 30, "cache_read_input_tokens": 200,
                "cache_creation": { "ephemeral_5m_input_tokens": 0, "ephemeral_1h_input_tokens": 30 } } } }),
        json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "I fix." } }),
        json!({ "type": "content_block_start", "index": 1,
            "content_block": { "type": "tool_use", "id": "t1", "name": "Edit", "input": {} } }),
        json!({ "type": "content_block_delta", "index": 1,
            "delta": { "type": "input_json_delta", "partial_json": "{\"file" } }),
    ];
    let call = Tool { tool_id: "t1".into(), name: "Edit".into(), input: json!({}), ..Tool::default() };
    let begun = Tool { input_text: Some(Some(String::new())), ..call.clone() };
    let text = Event::Input { tool_id: "t1".into(), text: "{\"file".into() };
    let context = |window| Event::Context { tokens: 1230, window, breakdown: None };
    let begins = Event::Request("m1".into());
    let kept = Event::Cached(Some(Cached { seconds: 3600, most: None, reported: true }));
    let expected = [begins, context(None), kept, Event::Text("I fix.".into()), Event::Tool(Box::new(begun)), text];
    assert_eq!(talk.reads(written.map(stream)), expected);

    let says = |block: Value, parent: Value| {
        let message = json!({ "id": "m1", "content": [block] });
        json!({ "type": "assistant", "message": message, "parent_tool_use_id": parent })
    };
    // The text came in pieces already, and the last line is a subagent's.
    let whole = [
        says(json!({ "type": "text", "text": "I fix." }), Value::Null),
        says(json!({ "type": "tool_use", "id": "t1", "name": "Edit", "input": input }), Value::Null),
        says(json!({ "type": "tool_use", "id": "t9", "name": "Bash", "input": {} }), json!("t0")),
    ];
    let documents = vec![Document::Diff { path: "/a".into(), old_text: "x".into(), new_text: "y".into() }];
    let call = Tool { input, documents, ..call };
    assert_eq!(talk.reads(whole), [Event::Tool(Box::new(call.clone()))]);

    let content =
        json!([{ "type": "tool_result", "tool_use_id": "t1", "content": [{ "type": "text", "text": "ok" }] }]);
    let results = json!({ "type": "user", "uuid": "u7", "message": { "content": content } });
    let done = Tool { status: ToolStatus::Done, output: Some("ok".into()), ..call };
    let point = Event::Session { id: "s1".into(), resume_at: Some("u7".into()) };
    let end = [Event::Tool(Box::new(done)), context(Some(1_000_000)), point, usage(1), Event::Done(Outcome::Done)];
    assert_eq!(talk.reads([results, result(json!({}))]), end);
}

#[test]
fn a_turn_ends_once_every_prompt_is_answered() {
    let mut talk = Talk::new(&Session::default());
    let (first, late) = (talk.prompt("one"), talk.prompt("two"));
    talk.reads([state(&first, "started"), init(), result(json!({}))]);
    let rest = [state(&first, "completed"), state(&late, "started"), init(), result(json!({}))];
    assert_eq!(talk.reads(rest), [usage(2), Event::Done(Outcome::Done)]);
}

/// What waits is answered all the same, and may end well.
#[test]
fn an_answer_that_failed_is_told_though_a_prompt_waits() {
    let mut talk = Talk::new(&Session::default());
    let (first, late) = (talk.prompt("one"), talk.prompt("two"));
    let failed = result(json!({ "subtype": "error_max_turns", "is_error": true, "result": null,
        "errors": ["No more turns"] }));
    let events = talk.reads([state(&first, "started"), init(), failed]);
    let told = Event::part(Part::Error { message: "No more turns".into() });
    assert_eq!(events.last(), Some(&told), "{events:?}");
    let refused = json!({ "type": "assistant", "error": "overloaded", "uuid": "a1",
        "message": { "content": [{ "type": "text", "text": "Busy" }] } });
    let again = talk.prompt("three");
    let failed = result(json!({ "is_error": true, "result": "Busy" }));
    let events = talk.reads([state(&late, "started"), init(), refused, failed]);
    assert!(matches!(events.last(), Some(Event::Part(_))), "{events:?}");
    let rest = [state(&again, "started"), init(), result(json!({}))];
    let events = talk.reads(rest);
    assert!(events.ends_with(&[usage(3), Event::Done(Outcome::Done)]), "the last one went well: {events:?}");
}

/// A gateway may send any number.
#[test]
fn a_count_that_no_request_has_is_none() {
    let counted = |usage: Value| {
        stream(json!({ "type": "message_start",
        "message": { "id": "m1", "model": MODEL, "usage": usage } }))
    };
    let off = [
        json!({ "input_tokens": 999_999_999, "cache_read_input_tokens": 3, "cache_creation_input_tokens": 2_000_000 }),
        json!({ "input_tokens": 3, "cache_read_input_tokens": 9e15, "cache_creation_input_tokens": 1.5 }),
        json!({ "input_tokens": -5000, "cache_read_input_tokens": 3 }),
    ];
    for usage in off {
        let mut talk = begun();
        let events = talk.reads([counted(usage.clone()), result(json!({}))]);
        let is_count = |event: &&Event| match event {
            Event::Context { tokens, .. } => *tokens > 0,
            Event::Usage(_) => true,
            _ => false,
        };
        assert_eq!(events.iter().find(is_count), None, "{usage}");
        assert_eq!(events.last(), Some(&Event::Done(Outcome::Done)));
    }
    let end = json!({ "type": "message_delta", "delta": {}, "usage": { "output_tokens": 123_456_789 } });
    // What it did on the side has no line of its own.
    let side = json!({ "model_usage_since_last_result": { MODEL: { "inputTokens": 9_000_000_000_000_000_u64 } } });
    for end in [vec![stream(end), result(json!({}))], vec![result(side)]] {
        let counted = counted(json!({ "input_tokens": 3 }));
        let events = begun().reads([counted].into_iter().chain(end));
        assert!(!events.iter().any(|event| matches!(event, Event::Usage(_))), "{events:?}");
    }
}

/// Its file says what the whole conversation took, for whoever reads it after its process.
#[test]
fn what_came_after_a_turn_is_counted_once() {
    let used = |tokens: u64| json!({ "modelUsage": { MODEL: { "inputTokens": tokens } } });
    let more = |talk: &mut Talk| talk.does(|codec, out| codec.billed(&used(1300), out)).0;
    let mut talk = begun();
    talk.reads([result(used(1000))]);
    assert!(talk.0.bills().is_some());
    assert_eq!(more(&mut talk), [Event::Late(Usage { input_tokens: 300, ..none() })]);
    assert_eq!(more(&mut talk), [], "after a crash it is read again");
    let prompt = talk.prompt("two");
    let off = json!({ "type": "message_delta", "delta": {}, "usage": { "output_tokens": 123_456_789 } });
    talk.reads([state(&prompt, "started"), stream(off), result(used(1400))]);
    assert_eq!(talk.0.bills(), None, "it would pass for what that whole turn took");
}

#[test]
fn an_older_version_gives_no_cost() {
    let mut talk = Talk::new(&Session::default());
    let prompt = talk.prompt("one");
    let mut old = result(json!({ "usage": { "input_tokens": 7, "output_tokens": 2 } }));
    old.as_object_mut().unwrap().remove("model_usage_since_last_result");
    let events = talk.reads([state(&prompt, "started"), old]);
    let used = Usage { input_tokens: 7, output_tokens: 2, ..Usage::default() };
    assert_eq!(events[1..], [Event::Usage(used), Event::Done(Outcome::Done)]);
}

#[test]
fn a_stop_ends_the_turn_even_before_it_began() {
    let mut talk = Talk::new(&Session::default());
    let prompt = talk.prompt("one");
    assert_eq!(talk.command(Command::Interrupt)[0]["request"]["subtype"], "interrupt");
    let stopped = [Event::Usage(Usage::default()), Event::Done(Outcome::Stopped)];
    assert_eq!(talk.reads([state(&prompt, "cancelled")]), stopped);

    let (prompt, steer) = (talk.prompt("two"), talk.prompt("three"));
    talk.reads([state(&prompt, "started"), init()]);
    talk.command(Command::Interrupt);
    let aborted = result(json!({ "subtype": "error_during_execution", "is_error": true }));
    let events = talk.reads([state(&steer, "cancelled"), aborted, state(&prompt, "cancelled")]);
    assert_eq!(events[1..], [usage(1), Event::Done(Outcome::Stopped)]);
}

#[test]
fn what_it_left_running_starts_a_turn() {
    let mut talk = Talk::new(&Session::default());
    let task = json!({ "task_id": "b1", "task_type": "local_bash", "description": "wait" });
    let changed = |tasks: Value| json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": tasks });
    let started = json!({ "type": "system", "subtype": "task_started", "task_id": "b1", "tool_use_id": "t1" });
    let runs = |tool_id: Option<&str>| {
        let (id, tool_id) = ("b1".into(), tool_id.map(str::to_string));
        Event::Background(vec![Background { id, kind: BackgroundKind::Shell, description: "wait".into(), tool_id }])
    };
    assert_eq!(talk.reads([changed(json!([task])), started]), [runs(None), runs(Some("t1"))]);

    let events = talk.reads([changed(json!([])), init(), result(json!({}))]);
    assert_eq!(events[0], Event::Background(vec![]));
    assert!(matches!(&events[2], Event::Begin { .. }), "{events:?}");
    assert_eq!(events.last(), Some(&Event::Done(Outcome::Done)));

    let states = [("completed", BackgroundState::Completed), ("failed", BackgroundState::Error)];
    for (status, state) in states.into_iter().chain([("stopped", BackgroundState::Cancelled)]) {
        let over = json!({ "type": "system", "subtype": "task_notification", "task_id": "b1", "status": status });
        assert_eq!(talk.reads([over]), [Event::Over { id: "b1".into(), state }]);
    }
}

#[test]
fn a_failure_says_what_to_do() {
    for (error, status, said, why, starts) in [
        ("authentication_failed", 401, "Invalid API key", Failure::SignedOut, "Claude could not authenticate"),
        (
            "authentication_failed",
            403,
            "Failed to authenticate. No",
            Failure::Other,
            "Claude refused this request; the",
        ),
        ("rate_limit", 429, "resets 5pm", Failure::Limit { resets_at: Some(5_000) }, "This Claude account has hit"),
        ("server_error", 529, "Overloaded", Failure::Busy, "Claude is overloaded"),
        ("billing_error", 400, "Credit balance is too low", Failure::Unpaid, "Claude reported a billing problem"),
        ("invalid_request", 400, "Prompt is too long", Failure::Other, "Claude refused the request as invalid. Prompt"),
        ("new_one", 400, "", Failure::Other, "Claude stopped on an API error (new_one)."),
        ("unknown", 400, "Autocompact is thrashing: ", Failure::Full, "Claude could not compact this conversation"),
    ] {
        let mut talk = Talk::new(&Session::default());
        let prompt = talk.prompt("one");
        let limit = json!({ "status": "rejected", "resetsAt": 5 });
        let events = talk.reads([
            state(&prompt, "started"),
            json!({ "type": "rate_limit_event", "rate_limit_info": limit }),
            json!({ "type": "assistant", "error": error, "message": { "content": [{ "type": "text", "text": said }] } }),
            result(json!({ "is_error": true, "api_error_status": status, "result": said })),
        ]);
        let Some(Event::Done(Outcome::Failed { why: found, message })) = events.last() else { panic!("{events:?}") };
        assert!(*found == why && message.starts_with(starts), "{found:?} {message}");
        assert!(!events.iter().any(|event| matches!(event, Event::Text(_))), "the core writes the error");
    }
}

#[test]
fn a_conversation_it_does_not_have_is_not_waited_for() {
    let mut talk = Talk::new(&Session { resume: Some("s".into()), ..Session::default() });
    talk.prompt("one");
    let missing = "No conversation found with session ID: s";
    let events = talk.reads([json!({ "type": "result", "subtype": "error_during_execution", "is_error": true,
        "errors": [missing], "startup_failure_reason": "resume_target_not_found" })]);
    let lost = Outcome::Failed { why: Failure::Lost, message: missing.into() };
    assert_eq!(events.last(), Some(&Event::Done(lost)));
}

#[test]
fn an_answer_goes_back_as_it_was_asked() {
    let session = Session::default();
    let mut talk = Talk::new(&session);
    talk.prompt("one");
    // What is allowed for good is the person's to say, and ours to remember.
    let rule = json!({ "type": "addRules", "behavior": "allow", "destination": "localSettings" });
    let (events, sent) = talk.asks("Bash", json!({ "permission_suggestions": [rule] }));
    assert!(matches!(&events[..], [Event::Ask(ask)] if ask.id == "r1") && sent.is_empty());
    let answer = |reply| Command::Answer { ask: "r1".into(), reply };
    let sent = talk.command(answer(Reply::Allow { always: true }));
    let told = &sent[0]["response"]["response"];
    assert_eq!((&told["behavior"], &told["updatedPermissions"]), (&json!("allow"), &Value::Null));

    // In Auto nobody is asked, whatever the program would rather do.
    let auto = Session { permission_mode: PermissionMode::BypassPermissions, ..session.clone() };
    let (_, sent) = talk.does(|codec, out| assert!(codec.adapt(&session, &auto, out)));
    assert_eq!(sent[0]["request"], json!({ "subtype": "set_permission_mode", "mode": "bypassPermissions" }));
    let check = |more: Value| {
        let mut check = json!({ "suppress_always_allow_rule": true, "decision_reason": "\u{1b}[1;31mempty\u{1b}[0m" });
        check.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        check
    };
    let (events, sent) = talk.asks("Bash", check(json!({})));
    let told = &sent[0]["response"]["response"];
    assert_eq!((events.len(), &told["behavior"]), (0, &json!("deny")));
    assert!(told["message"].as_str().unwrap().contains("approval here (empty), and"), "{told}");
    // A rule or a hook of the person asks all the same.
    let rule = json!({ "matched_ask_rule": { "source": "userSettings" } });
    for asks in [check(rule), json!({ "decision_reason_type": "hook" })] {
        assert_eq!(talk.asks("Bash", asks).0.len(), 1);
    }

    let other = Session { cwd: "/elsewhere".into(), ..auto.clone() };
    talk.does(|codec, out| assert!(!codec.adapt(&auto, &other, out), "a folder is for the life of a process"));

    let refused = json!({ "subtype": "error", "request_id": "r2", "model": "claude-sonnet-5-6" });
    let refused = talk.reads([json!({ "type": "control_response", "response": refused })]);
    assert_eq!(refused, [Event::Model("claude-sonnet-5-6".into())], "the model it goes on with");

    talk.asks("Edit", json!({}));
    let withdrawn = talk.reads([json!({ "type": "control_cancel_request", "request_id": "r1" })]);
    assert_eq!(withdrawn, [Event::Withdraw("r1".into())]);
}

#[test]
fn a_context_leaves_out_what_it_does_not_keep() {
    let launched = |session: Session| {
        let Launch { args, env, .. } = launch(&session);
        let set = |name: &str| env.iter().rev().find(|it| it.0 == name).and_then(|it| it.1.clone()).unwrap_or_default();
        let marks = ["BOITE_CONTEXT", "BOITE_GUIDES", "CLAUDE_CODE_DISABLE_CLAUDE_MDS"].map(set);
        (args.join(" "), marks.join(","))
    };
    let started = |context| launched(Session { context, ..Session::default() });
    let light = ContextMode {
        label: "light".into(),
        instructions: false,
        guides: false,
        mcp: false,
        hooks: false,
        tools: Some(vec!["Bash".into(), "Read".into()]),
        rules: None,
        partly: vec![],
    };
    let (args, marks) = started(Some(light.clone()));
    assert!(args.contains("--tools Bash,Read --strict-mcp-config --settings"), "{args}");
    assert!(args.contains(r#""disableAllHooks":true"#), "{args}");
    assert_eq!(marks, "light,0,1");
    let kept = ContextMode { instructions: true, guides: true, mcp: true, hooks: true, tools: None, ..light };
    assert_eq!(started(Some(kept)), (started(None).0, "light,,".into()));
    assert_eq!(started(None).1, ",,");

    // Its limit is said as the window that has it. One that no window has is left to it.
    for (limit, window) in [(200_000, Some("233000")), (50_000, None), (990_000, None)] {
        let (args, _) = launched(limited(limit));
        let (_, said) = args.split_once("autoCompactWindow\":").unzip();
        assert_eq!(said.and_then(|said| said.split([',', '}']).next()), window, "{args}");
    }

    // A mochi works from its own brain.
    let session = Session { mochi: true, ..Session::default() };
    let mut out = Out::default();
    Claude::open(&session, &mut out);
    let (args, marks) = launched(session);
    assert!(args.contains(r#""disableAllHooks":true"#) && args.contains(r#""outputStyle":"default""#), "{args}");
    assert!(args.contains(r#""claudeMdExcludes":["**"]"#), "{args}");
    assert_eq!(marks, ",,");
    let opened: Value = serde_json::from_str(&out.stdin).unwrap();
    assert_eq!(opened["request"]["skills"], json!([]));
}
