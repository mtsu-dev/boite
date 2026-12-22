use super::*;
use crate::{About, Ask, Background, Failure, PartEvent, Reply};
use api::{
    hooks::{Outcome as Came, Ran},
    messages::{Part, Tool, ToolStatus},
    threads::BackgroundKind,
    turns::Usage,
};

/// A conversation with a Codex that this test plays.
struct Talk(Codex);

impl Talk {
    /// Up to an open conversation, `t`.
    fn open(session: Session) -> Self {
        let mut talk = Self(Codex::open(&session, &mut Out::default()));
        talk.hear([answer(1, json!({})), answer(2, json!({ "config": {} })), answer(3, json!({ "data": [] }))]);
        talk.hear([answer(4, json!({ "data": [] })), answer(6, json!({ "thread": { "id": "t" } }))]);
        talk
    }

    /// The same, in its turn `u`.
    fn running(session: Session) -> Self {
        let mut talk = Self::open(session);
        talk.tell(prompt("go"));
        talk.hear([notice("turn/started", json!({ "turn": { "id": "u" } }))]);
        talk
    }

    /// Every line goes to a codec that was saved and read back, as after a restart.
    fn hear(&mut self, lines: impl IntoIterator<Item = Value>) -> (Vec<Event>, Vec<Value>) {
        let mut out = Out::default();
        for line in lines {
            self.0 = serde_json::from_value(self.0.save()).unwrap();
            self.0.line(&line.to_string(), &mut out);
        }
        said(out)
    }

    fn tell(&mut self, command: Command) -> (Vec<Event>, Vec<Value>) {
        let mut out = Out::default();
        self.0.command(command, &mut out);
        said(out)
    }
}

fn said(out: Out) -> (Vec<Event>, Vec<Value>) {
    (out.events, out.stdin.lines().map(|line| serde_json::from_str(line).unwrap()).collect())
}

fn answer(id: u64, result: Value) -> Value {
    json!({ "id": id, "result": result })
}

fn refusal(id: &Value, message: &str) -> Value {
    json!({ "id": id, "error": { "code": -32600, "message": message } })
}

fn notice(method: &str, params: Value) -> Value {
    json!({ "method": method, "params": params })
}

fn over(status: &str, error: Value) -> Value {
    notice("turn/completed", json!({ "threadId": "t", "turn": { "id": "u", "status": status, "error": error } }))
}

fn prompt(text: &str) -> Command {
    Command::Prompt(Prompt { text: text.into(), ..Prompt::default() })
}

fn failure(event: &Event) -> Failure {
    let Event::Done(Outcome::Failed { why, .. }) = event else { panic!("{event:?}") };
    *why
}

#[test]
fn what_comes_too_early_waits() {
    let mut talk = Talk(Codex::open(&Session { cwd: "/p".into(), ..Session::default() }, &mut Out::default()));
    assert_eq!(talk.tell(prompt("/hello you")), (vec![], vec![]));
    let (_, asked) = talk.hear([answer(1, json!({}))]);
    let methods = asked.iter().map(|asked| asked["method"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(methods, ["initialized", "config/read", "model/list", "skills/list", "hooks/list"]);
    let (_, asked) = talk.hear([answer(2, json!({ "config": {} }))]);
    assert_eq!(
        (&asked[0]["method"], &asked[0]["params"]["sandbox"]),
        (&json!("thread/start"), &json!("workspace-write"))
    );
    let (events, asked) = talk.hear([answer(6, json!({ "thread": { "id": "t" } }))]);
    assert_eq!(events, [Event::Session { id: "t".into(), resume_at: None }]);
    assert!(asked.is_empty(), "it may name a skill");
    let skill = |name: &str, enabled: bool| json!({ "name": name, "enabled": enabled, "description": "Says it." });
    let skills = json!({ "data": [{ "skills": [skill("hello", true), skill("hello", true), skill("off", false)] }] });
    let (events, asked) = talk.hear([answer(4, skills)]);
    let menu = api::threads::Command { name: "hello".into(), description: Some("Says it.".into()), hint: None };
    assert_eq!(events, [Event::Commands(vec![menu])]);
    assert_eq!(asked[0]["params"]["input"][0]["text"], "$hello you");
    // Stopped before the turn has a name.
    assert_eq!(talk.tell(Command::Interrupt), (vec![], vec![]));
    let (_, asked) = talk.hear([answer(7, json!({ "turn": { "id": "u" } }))]);
    assert_eq!((&asked[0]["method"], &asked[0]["params"]["turnId"]), (&json!("turn/interrupt"), &json!("u")));
    let end = [over("interrupted", Value::Null), over("interrupted", Value::Null)];
    assert_eq!(talk.hear(end).0, [Event::Done(Outcome::Stopped)], "once");
}

#[test]
fn what_codex_does_not_take_is_given_back() {
    let more = || Command::Steer(Prompt { text: "more".into(), added: Some(7), ..Prompt::default() });
    let refused = "cannot steer a compact turn";
    let mut talk = Talk::running(Session::default());
    let (_, asked) = talk.tell(more());
    assert_eq!((&asked[0]["method"], talk.0.steers()), (&json!("turn/steer"), true));
    let events = talk.hear([refusal(&asked[0]["id"], refused)]).0;
    assert_eq!((events, talk.0.steers()), (vec![Event::Untold(7)], false), "it has a turn that hears nothing");
    let (_, asked) = talk.tell(more());
    assert_eq!(talk.hear([over("completed", Value::Null)]).0.last(), Some(&Event::Done(Outcome::Done)));
    assert_eq!(talk.hear([refusal(&asked[0]["id"], refused)]).0, [Event::Untold(7)], "the refusal can be late");
    assert!(talk.0.steers(), "the next turn hears again");

    let mut talk = Talk::open(Session::default());
    talk.tell(prompt("go"));
    assert_eq!(talk.tell(more()), (vec![], vec![]), "the turn has no name yet");
    let events = talk.hear([refusal(&json!(7), "no")]).0;
    assert_eq!((&events[0], failure(&events[1])), (&Event::Untold(7), Failure::Other));
}

#[test]
fn a_hook_is_told_and_shown_when_it_ends_the_turn() {
    let mut talk = Talk::running(Session::default());
    let hook = |status: &str, event: &str| {
        let said = json!([{ "kind": "context", "text": "for the agent" }, { "kind": "stop", "text": " not now " }]);
        let run = json!({ "eventName": event, "sourcePath": "/h.json", "status": status, "entries": said });
        notice("hook/completed", json!({ "threadId": "t", "turnId": "u", "run": run }))
    };
    let ran = |outcome, event: &str, message: Option<&str>| {
        let message = message.map(String::from);
        Event::Hook(Ran { event: event.into(), name: "/h.json".into(), outcome, message })
    };
    let (events, _) = talk.hear([hook("running", "stop"), hook("completed", "stop"), hook("blocked", "preToolUse")]);
    let told = [ran(Came::Ok, "stop", None), ran(Came::Blocked, "preToolUse", Some("not now"))];
    assert_eq!(events, told, "a call that was refused shows it itself");
    let (events, _) = talk.hear([hook("blocked", "userPromptSubmit")]);
    let line = crate::hooks::ended("userPromptSubmit", Came::Blocked, "not now");
    assert_eq!(events, [line, ran(Came::Blocked, "userPromptSubmit", Some("not now"))]);

    let hook = |trust: &str, enabled: bool| json!({ "eventName": "stop", "sourcePath": "/h.json", "enabled": enabled, "trustStatus": trust });
    let hooks = [hook("trusted", true), hook("untrusted", false), hook("modified", true)];
    let (events, _) = talk.hear([answer(5, json!({ "data": [{ "hooks": hooks }] }))]);
    let [Event::Hook(skipped)] = &events[..] else { panic!("{events:?}") };
    assert_eq!((skipped.outcome, &*skipped.event), (Came::Skipped, "stop"));
}

#[test]
fn a_conversation_codex_put_away_is_found_again() {
    let open = |fault: &str| {
        let session = Session { resume: Some("t".into()), ..Session::default() };
        let mut talk = Talk(Codex::open(&session, &mut Out::default()));
        talk.tell(prompt("go"));
        talk.hear([answer(1, json!({}))]);
        let (_, asked) = talk.hear([answer(2, Value::Null)]);
        assert_eq!((&asked[0]["method"], &asked[0]["params"]["threadId"]), (&json!("thread/resume"), &json!("t")));
        let (events, asked) = talk.hear([refusal(&asked[0]["id"], fault)]);
        (talk, events, asked)
    };
    let (mut talk, events, asked) = open("session t is archived. Run `codex unarchive t` to unarchive it first.");
    assert_eq!((events.len(), &asked[0]["method"]), (0, &json!("thread/unarchive")));
    let (_, asked) = talk.hear([json!({ "id": asked[0]["id"], "result": {} })]);
    assert_eq!(asked[0]["method"], "thread/resume");

    let (_, events, asked) = open("no rollout found for thread id t");
    assert_eq!((failure(&events[0]), asked.len()), (Failure::Lost, 0));

    let (mut talk, events, asked) = open("config is broken");
    assert_eq!((failure(&events[0]), asked.len()), (Failure::Other, 0));
    assert_eq!(talk.tell(prompt("again")).1[0]["method"], "thread/resume", "the next prompt tries again");
}

#[test]
fn a_conversation_goes_back_to_one_of_its_turns() {
    let session = Session { resume: Some("t".into()), resume_at: Some("u".into()), ..Session::default() };
    let mut talk = Talk(Codex::open(&session, &mut Out::default()));
    talk.hear([answer(1, json!({}))]);
    let (_, asked) = talk.hear([answer(2, Value::Null)]);
    let point = json!([asked[0]["method"], asked[0]["params"]["threadId"], asked[0]["params"]["lastTurnId"]]);
    assert_eq!(point, json!(["thread/fork", "t", "u"]));
    let (events, _) = talk.hear([json!({ "id": asked[0]["id"], "result": { "thread": { "id": "copy" } } })]);
    assert_eq!(events, [Event::Session { id: "copy".into(), resume_at: None }]);
}

#[test]
fn a_conversation_opens_with_the_settings_its_codex_takes() {
    let config = |session: &Session, agent: &str| {
        let mut talk = Talk(Codex::open(session, &mut Out::default()));
        talk.hear([answer(1, json!({ "userAgent": agent }))]);
        let person = json!({ "config": { "mcp_servers": { "own": {} } } });
        talk.hear([answer(2, person)]).1[0]["params"]["config"].clone()
    };
    let (plain, bare) = (Session::default(), Session { bare: true, ..Session::default() });
    for (agent, has_key) in [
        ("boite/0.144.6 (Linux)", false),
        ("boite/0.145.0 (Linux)", true),
        ("boite/0.0.0 (Linux)", true),
        ("boite/1.2.0 (Linux)", true),
        ("", true),
    ] {
        let config = config(&plain, agent);
        assert_eq!((config["features.multi_agent"] == false, config["agents.enabled"] == false), (true, has_key));
        assert_eq!((&config["features.hooks"], &config["mcp_servers"]), (&Value::Null, &Value::Null), "the person's");
    }
    let mochi = config(&Session { mochi: true, ..plain.clone() }, "boite/0.179.0 (Linux)");
    assert_eq!((&mochi["features.hooks"], &mochi["project_doc_max_bytes"]), (&json!(false), &json!(0)));
    let config = config(&bare, "boite/0.179.0 (Linux)");
    assert_eq!((&config["features.shell_tool"], &config["features.hooks"]), (&json!(false), &json!(false)));
    assert_eq!((&config["mcp_servers"]["own"]["enabled"], &config["web_search"]), (&json!(false), &json!("disabled")));

    assert_eq!(launch(&Session { args: vec!["app-server".into()], ..plain }).args, ["app-server"]);
    assert_eq!(launch(&bare).args, settings::PLUGINS);
}

#[test]
fn calls_are_cards() {
    let card = |item: Value| {
        let mut talk = Talk::running(Session::default());
        let (events, _) =
            talk.hear([notice("item/completed", json!({ "threadId": "t", "turnId": "u", "item": item }))]);
        let Event::Tool(tool) = events[0].clone() else { panic!("{events:?}") };
        *tool
    };
    let tool = |name: &str, input: Value, output: Option<&str>, status| Tool {
        tool_id: "i".into(),
        name: name.into(),
        input,
        output: output.map(String::from),
        status,
        ..Tool::default()
    };
    let cases = [
        (
            json!({ "type": "commandExecution", "id": "i", "command": "ls", "cwd": "/p", "status": "declined" }),
            tool("Bash", json!({ "command": "ls", "cwd": "/p" }), None, ToolStatus::Denied),
        ),
        (
            json!({ "type": "fileChange", "id": "i", "changes": [{ "diff": "one" }], "status": "failed" }),
            tool("ApplyPatch", json!({ "changes": [{ "diff": "one" }] }), None, ToolStatus::Error),
        ),
        (
            json!({ "type": "mcpToolCall", "id": "i", "tool": "find", "arguments": { "a": 1 }, "status": "completed",
                "result": { "content": [] }, "error": null }),
            tool("find", json!({ "a": 1 }), Some(r#"{"content":[]}"#), ToolStatus::Done),
        ),
        (
            json!({ "type": "mcpToolCall", "id": "i", "tool": "find", "status": "failed", "error": { "message": "no" } }),
            tool("find", Value::Null, Some("no"), ToolStatus::Error),
        ),
        (
            json!({ "type": "sleep", "id": "i", "durationMs": 5 }),
            tool("Sleep", json!({ "durationMs": 5 }), None, ToolStatus::Done),
        ),
    ];
    for (item, expected) in cases {
        assert_eq!(card(item), expected);
    }
}

#[test]
fn text_comes_once_and_in_paragraphs() {
    let mut talk = Talk::running(Session::default());
    let thinks = |index: u64, delta: &str| {
        notice("item/reasoning/summaryTextDelta", json!({ "itemId": "r", "summaryIndex": index, "delta": delta }))
    };
    let whole =
        |id: &str| notice("item/completed", json!({ "item": { "type": "agentMessage", "id": id, "text": "Hi." } }));
    let says = notice("item/agentMessage/delta", json!({ "itemId": "a", "delta": "Hi." }));
    let other = notice("item/agentMessage/delta", json!({ "threadId": "other", "itemId": "a", "delta": "Hi." }));
    let (events, _) = talk.hear([thinks(0, "One"), thinks(1, "Two"), other, says, whole("a"), whole("b")]);
    assert_eq!(events, [Event::Thinking("One\n\nTwo".into()), Event::Text("Hi.\n\nHi.".into())]);
}

#[test]
fn tokens_are_counted_once() {
    let used = |total: u64, last: u64, window: u64| {
        let counts = |input: u64| {
            json!({ "inputTokens": input, "cachedInputTokens": input / 10, "outputTokens": 1,
            "totalTokens": input + 1 })
        };
        let usage = json!({ "total": counts(total), "last": counts(last), "modelContextWindow": window });
        notice("thread/tokenUsage/updated", json!({ "threadId": "t", "turnId": "u", "tokenUsage": usage }))
    };
    let input = |events: &[Event]| {
        let input = |event: &Event| if let Event::Usage(usage) = event { Some(usage.input_tokens) } else { None };
        events.iter().filter_map(input).collect::<Vec<_>>()
    };
    let mut talk = Talk::open(Session::default());
    let (events, _) = talk.hear([used(1000, 100, 9)]);
    assert_eq!(events, [Event::Context { tokens: 101, window: Some(9) }], "what it was before this turn");
    talk.tell(prompt("go"));
    talk.hear([notice("turn/started", json!({ "turn": { "id": "u" } }))]);
    let (events, _) = talk.hear([used(1200, 200, 9), used(1200, 200, 9), used(1300, 100, 9)]);
    assert_eq!(input(&events), [180, 180, 270]);

    // The summary: its requests are not what the window holds, and the recount is no request.
    let item = |method: &str| notice(method, json!({ "item": { "type": "contextCompaction", "id": "c" } }));
    let zeros = json!({ "total": { "inputTokens": 2300, "cachedInputTokens": 130, "outputTokens": 1 },
        "last": { "totalTokens": 40 } });
    let recount = notice("thread/tokenUsage/updated", json!({ "tokenUsage": zeros }));
    let (events, _) = talk.hear([item("item/started"), used(2300, 1000, 9), recount, item("item/completed")]);
    let contexts = events.iter().filter(|event| matches!(event, Event::Context { .. })).collect::<Vec<_>>();
    assert_eq!(contexts, [&Event::Context { tokens: 40, window: None }]);
    let summary = Part::Compaction {
        trigger: api::messages::Trigger::Auto,
        pre_tokens: Some(101),
        post_tokens: Some(40),
        summary: None,
    };
    assert_eq!(events.last(), Some(&Event::Part(Box::new(PartEvent(summary)))));
    let usage = Usage { input_tokens: 9, output_tokens: 1, cache_read_tokens: 1, ..Usage::default() };
    let mut talk = Talk::running(Session::default());
    assert_eq!(talk.hear([used(10, 10, 9)]).0[0], Event::Usage(usage));
}

#[test]
fn a_failure_calls_for_something() {
    let status = |status: u64| json!({ "httpConnectionFailed": { "httpStatusCode": status } });
    let cases = [
        (json!("usageLimitExceeded"), "", Failure::Limit { resets_at: Some(9000) }),
        (Value::Null, "You\u{2019}ve hit your usage limit.", Failure::Limit { resets_at: Some(9000) }),
        (json!("gatewaySpendLimitExceeded"), "Ask Ada for more.", Failure::Limit { resets_at: Some(9000) }),
        (json!("organizationSpendLimitExceeded"), "", Failure::Limit { resets_at: Some(9000) }),
        (json!("unauthorized"), "", Failure::SignedOut),
        (status(401), "", Failure::SignedOut),
        (status(429), "", Failure::Busy),
        (json!("serverOverloaded"), "", Failure::Busy),
        (json!("rateLimitExceeded"), "", Failure::Busy),
        (status(400), "", Failure::Other),
    ];
    let limits = json!({ "rateLimits": { "limitId": "codex", "primary": { "usedPercent": 100, "resetsAt": 9 },
        "secondary": { "usedPercent": 40, "windowDurationMins": 10080, "resetsAt": 99 } } });
    let limits = notice("account/rateLimits/updated", limits);
    let sparse = notice("account/rateLimits/updated", json!({ "rateLimits": { "primary": null, "secondary": null } }));
    for (code, message, why) in cases {
        let mut talk = Talk::running(Session::default());
        let (events, _) = talk.hear([limits.clone(), sparse.clone()]);
        let [Event::Limits(shown)] = &events[..] else { panic!("{events:?}") };
        let labels = shown.windows.iter().map(|window| window.label.as_str()).collect::<Vec<_>>();
        assert_eq!(labels, ["5 hours", "Weekly"]);
        let (events, _) = talk.hear([over("failed", json!({ "message": message, "codexErrorInfo": code }))]);
        assert_eq!(failure(&events[0]), why, "{code} {message}");
    }
}

#[test]
fn a_request_waits_for_its_answer() {
    let ask = |method: &str, params: Value| json!({ "id": 7, "method": method, "params": params });
    let command =
        || ask("item/commandExecution/requestApproval", json!({ "command": "rm", "cwd": "/p", "reason": "?" }));
    let rights = || ask("item/permissions/requestApproval", json!({ "permissions": { "network": true } }));
    let form = |required: Value| {
        let params =
            json!({ "serverName": "s", "mode": "form", "message": "Go?", "requestedSchema": { "required": required } });
        ask("mcpServer/elicitation/request", params)
    };
    let cases = [
        (command(), Reply::Allow { always: false }, json!({ "decision": "accept" })),
        (command(), Reply::Allow { always: true }, json!({ "decision": "acceptForSession" })),
        (command(), Reply::Deny, json!({ "decision": "decline" })),
        (rights(), Reply::Allow { always: false }, json!({ "permissions": { "network": true }, "scope": "turn" })),
        (rights(), Reply::Deny, json!({ "permissions": {}, "scope": "turn" })),
        (form(json!([])), Reply::Allow { always: false }, json!({ "action": "accept", "content": {} })),
    ];
    for (request, reply, expected) in cases {
        let mut talk = Talk::running(Session::default());
        let (events, sent) = talk.hear([request]);
        let [Event::Ask(asked)] = &events[..] else { panic!("{events:?}") };
        assert!(sent.is_empty() && matches!(asked.about, About::Permission { .. }));
        assert_eq!(talk.tell(Command::Answer { ask: asked.id.clone(), reply }).1[0]["result"], expected);
    }
    let mut talk = Talk::running(Session::default());
    assert_eq!(talk.hear([form(json!(["name"]))]).1[0]["result"]["action"], "decline");
    assert_eq!(talk.hear([ask("attestation/generate", json!({}))]).1[0]["error"]["code"], -32603);
    talk.hear([command()]);
    let gone = notice("serverRequest/resolved", json!({ "threadId": "t", "requestId": 7 }));
    assert_eq!(talk.hear([gone]).0, [Event::Withdraw("7".into())]);
    let mut talk = Talk::running(Session { permission_mode: PermissionMode::Yolo, ..Session::default() });
    let (events, sent) = talk.hear([command()]);
    assert_eq!((events.len(), &sent[0]["result"]["decision"]), (0, &json!("accept")));

    let questions =
        json!([{ "id": "a", "question": "A?", "options": [{ "label": "x" }] }, { "id": "b", "question": "B?" }]);
    let (events, _) = talk.hear([ask("item/tool/requestUserInput", json!({ "questions": questions }))]);
    let asked = |event: &Event| if let Event::Ask(ask) = event { Ask::clone(ask).id } else { panic!("{event:?}") };
    let given = api::questions::QuestionAnswer { option_ids: vec!["x".into()], text: Some("more".into()), value: None };
    assert_eq!(
        talk.tell(Command::Answer { ask: asked(&events[0]), reply: Reply::Answered(given) }).1,
        [] as [Value; 0]
    );
    let (_, sent) = talk.tell(Command::Answer { ask: asked(&events[1]), reply: Reply::Skipped });
    let answers = json!({ "answers": { "a": { "answers": ["x", "more"] }, "b": { "answers": [] } } });
    assert_eq!(sent[0]["result"], answers);
}

#[test]
fn a_command_outlives_its_turn() {
    let mut talk = Talk::running(Session::default());
    let item = json!({ "type": "commandExecution", "id": "i", "command": "serve" });
    let item = |method: &str| notice(method, json!({ "threadId": "t", "turnId": "u", "item": item }));
    talk.hear([item("item/started")]);
    let (events, _) = talk.hear([over("completed", Value::Null)]);
    let left = Background {
        id: "i".into(),
        kind: BackgroundKind::Shell,
        description: "serve".into(),
        tool_id: Some("i".into()),
    };
    let point = Event::Session { id: "t".into(), resume_at: Some("u".into()) };
    assert_eq!(events, [point, Event::Background(vec![left]), Event::Done(Outcome::Done)]);
    assert_eq!(talk.hear([item("item/completed")]).0, [Event::Background(vec![])]);
}

#[test]
fn a_prompt_can_change_the_model_and_the_mode() {
    let from = Session { model: Some("a".into()), ..Session::default() };
    let to = Session { model: Some("b".into()), permission_mode: PermissionMode::Plan, ..from.clone() };
    let mut talk = Talk::open(from.clone());
    assert!(talk.0.adapt(&from, &to, &mut Out::default()));
    let (_, sent) = talk.tell(prompt("go"));
    let turn = &sent[0]["params"];
    assert_eq!(
        (&turn["model"], &turn["approvalPolicy"], &turn["sandboxPolicy"]["type"]),
        (&json!("b"), &json!("never"), &json!("readOnly"),)
    );
    for other in [Session::default(), Session { cwd: "/other".into(), ..to.clone() }] {
        assert!(!talk.0.adapt(&to, &other, &mut Out::default()), "{other:?}");
    }
}
