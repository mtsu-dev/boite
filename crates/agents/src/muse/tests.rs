use super::{launch::release, *};
use crate::{About, Ask, Reply};
use api::{
    messages::{Tool, ToolStatus, Trigger},
    questions::QuestionAnswer,
    threads::{PermissionMode, Task, TaskStatus},
};

/// A conversation with a Muse that this test plays.
struct Talk(Muse);

impl Talk {
    /// Up to an open conversation, `s`, that asks and has the model `m`.
    fn open(session: Session) -> (Self, Vec<Event>, Vec<Value>) {
        let mode = posture(session.permission_mode).0;
        let mut talk = Self(Muse::open(&session, &mut Out::default()));
        let (_, asked) = talk.hear([answer(1, json!({ "schema": { "version": 1 } }))]);
        let session = json!({ "sessionId": "s", "modelId": "m", "approvalMode": { "mode": mode } });
        let (events, _) = talk.hear([answer(2, json!({ "session": session })), answer(3, json!({ "models": [] }))]);
        (talk, events, asked)
    }

    /// The same, in a turn whose name it gives.
    fn running(session: Session) -> (Self, String) {
        let (mut talk, ..) = Self::open(session);
        let turn = talk.starts();
        (talk, turn)
    }

    fn starts(&mut self) -> String {
        let (_, asked) = self.tell(prompt("go"));
        let turn = text(&asked[0]["params"]["commandId"]);
        self.hear([notice("turn/started", json!({ "turnId": turn }))]);
        turn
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

fn refusal(asked: &Value, kind: &str) -> Value {
    json!({ "id": asked["id"], "error": { "code": -32000, "message": "no", "data": { "kind": kind } } })
}

fn notice(method: &str, params: Value) -> Value {
    json!({ "method": method, "params": params })
}

fn over(turn: &str, terminal: &str) -> Value {
    notice("turn/completed", json!({ "sessionId": "s", "turnId": turn, "terminal": terminal }))
}

fn prompt(text: &str) -> Command {
    Command::Prompt(Prompt { text: text.into(), ..Prompt::default() })
}

fn more(id: i64) -> Command {
    Command::Steer(Prompt { text: "more".into(), added: Some(id), ..Prompt::default() })
}

fn methods(asked: &[Value]) -> Vec<&str> {
    asked.iter().map(|asked| asked["method"].as_str().unwrap()).collect()
}

fn point(turn: &str) -> Event {
    Event::Session { id: "s".into(), resume_at: Some(turn.into()) }
}

fn in_mode(permission_mode: PermissionMode) -> Session {
    Session { cwd: "/p".into(), permission_mode, ..Session::default() }
}

fn why(outcome: Outcome) -> Failure {
    let Outcome::Failed { why, .. } = outcome else { panic!("{outcome:?}") };
    why
}

#[test]
fn a_new_conversation_hears_what_boite_tells_every_agent_once() {
    let session = Session { model: Some("m".into()), instructions: "Be good.".into(), ..in_mode(PermissionMode::Plan) };
    let (mut talk, events, asked) = Talk::open(session.clone());
    assert_eq!(methods(&asked), ["initialized", "session/start"]);
    let start = &asked[1]["params"];
    assert_eq!((&start["workspaceRoot"], &start["approvalMode"]), (&json!("/p"), &json!("denyUnmatched")));
    assert_eq!((&start["modelId"], &start["providerId"]), (&json!("m"), &json!("meta")));
    assert_eq!(events[0], Event::Session { id: "s".into(), resume_at: None });
    assert!(matches!(&events[1], Event::Models(models) if models.len() == 1), "{events:?}");
    for told in ["Be good.\n\ngo", "go"] {
        let (_, asked) = talk.tell(prompt("go"));
        assert_eq!(asked[0]["params"]["input"], json!([{ "type": "text", "text": told }]));
        let turn = text(&asked[0]["params"]["commandId"]);
        let (events, _) = talk.hear([notice("turn/started", json!({ "turnId": turn })), over(&turn, "completed")]);
        assert_eq!(events, [point(&turn), Event::Done(Outcome::Done)]);
    }

    let mut talk = Talk(Muse::open(&session, &mut Out::default()));
    talk.tell(prompt("go"));
    let (events, _) = talk.hear([answer(1, json!({ "schema": { "version": 2 } }))]);
    let [Event::Done(Outcome::Failed { message, .. })] = &events[..] else { panic!("{events:?}") };
    assert_eq!(message, "Muse speaks version 2 of its protocol, and Boite version 1. Update Muse Code or Boite.");
}

#[test]
fn a_turn_shows_everything_once() {
    let (mut talk, turn) = Talk::running(in_mode(PermissionMode::Default));
    let item = |when: &str, item: Value| {
        notice(&format!("item/{when}"), json!({ "sessionId": "s", "turnId": turn, "item": item }))
    };
    let delta = |id: &str, field: &str, delta: &str| {
        notice("item/delta", json!({ "sessionId": "s", "itemId": id, "field": field, "delta": delta }))
    };
    let call = |status: &str, output: Value| {
        json!({ "kind": "toolCall", "itemId": "c", "tool": "bash", "status": status,
            "args": r#"{"command":"ls"}"#, "visibleOutput": output })
    };
    let ran = json!({ "exit_code": 2, "output": "a\nb", "terminal_status": "exited" }).to_string();
    let used = json!({ "sessionId": "s", "turnId": turn, "totalTokens": 130, "usage":
        { "inputTokens": 100, "cacheReadTokens": 60, "cacheWriteTokens": 10, "outputTokens": 30 } });
    let (events, _) = talk.hear([
        item("started", json!({ "kind": "reasoning", "itemId": "r", "summary": [] })),
        delta("r", "summary.0", "Let me "),
        delta("r", "summary.0", "look."),
        item("completed", json!({ "kind": "reasoning", "itemId": "r", "summary": ["Let me look.", "So."] })),
        item("started", call("inProgress", Value::Null)),
        delta("c", "output", "a\n"),
        delta("other", "text", "of another turn"),
        item("updated", call("inProgress", json!("a\n"))),
        item("completed", call("completed", json!(ran))),
        item("completed", json!({ "kind": "agentMessage", "itemId": "m", "text": "Done." })),
        notice(
            "item/started",
            json!({ "sessionId": "s", "turnId": "another", "item": { "kind": "agentMessage",
            "itemId": "x", "text": "of another turn" } }),
        ),
        notice("session/tokenUsage", used.clone()),
        notice("session/tokenUsage", used),
        notice(
            "session/todoListChanged",
            json!({ "sessionId": "s", "turnId": turn, "items":
            [{ "text": "one", "status": "completed" }, { "text": "two", "status": "inProgress" }] }),
        ),
        over(&turn, "completed"),
    ]);
    let tool = Tool { tool_id: "c".into(), name: "Bash".into(), input: json!({ "command": "ls" }), ..Tool::default() };
    let ended = Tool { status: ToolStatus::Done, output: Some("a\nb".into()), exit_code: Some(2), ..tool.clone() };
    let busy = |phase| Event::Progress { phase, detail: None };
    let used = |times: u64| Usage {
        input_tokens: 30 * times,
        cache_read_tokens: 60 * times,
        cache_write_tokens: 10 * times,
        output_tokens: 30 * times,
        ..Usage::default()
    };
    let task = |id: &str, text: &str, status| Task { id: id.into(), text: text.into(), status };
    let window = Event::Context { tokens: 130, window: None };
    let expected = [
        busy(Phase::Thinking),
        Event::Thinking("Let me look.\n\nSo.".into()),
        Event::Tool(Box::new(tool)),
        busy(Phase::Tool),
        Event::Output { tool_id: "c".into(), text: "a\n".into() },
        Event::Tool(Box::new(ended)),
        busy(Phase::Waiting),
        busy(Phase::Working),
        Event::Text("Done.".into()),
        Event::Usage(used(1)),
        window.clone(),
        Event::Usage(used(2)),
        window,
        Event::Tasks(vec![task("0", "one", TaskStatus::Completed), task("1", "two", TaskStatus::InProgress)]),
        point(&turn),
        Event::Done(Outcome::Done),
    ];
    assert_eq!(events, expected);
}

/// An approval of the commands `a` and `b`, at one of them.
fn approval(method: &str, at: u64) -> Value {
    let stage = |index: u64, word: &str| json!({ "requirementId": { "sourceIndex": index }, "argv": [word, "-x"], "position": index + 1 });
    let choice =
        |id: &str, decision: &str, scope: &str| json!({ "choiceId": id, "decision": decision, "scope": scope });
    let choices = [
        choice("rule", "approvedPolicyAmendment", "localPersistent"),
        choice("once", "approved", "once"),
        choice("no", "abort", "once"),
    ];
    notice(
        method,
        json!({ "sessionId": "s", "approvalId": "a", "currentRequirementId": { "sourceIndex": at },
            "availableChoices": choices, "subject": { "kind": "shell", "command": "a -x && b -x",
            "stages": [stage(0, "a"), stage(1, "b")] } }),
    )
}

#[test]
fn an_answer_is_for_the_stage_it_was_shown_for() {
    let (mut talk, turn) = Talk::running(in_mode(PermissionMode::Default));
    assert_eq!(talk.hear([approval("approval/updated", 0)]).0, [], "nobody is asked yet");
    let (events, _) = talk.hear([approval("approval/requested", 0), approval("approval/updated", 0)]);
    let [Event::Ask(ask), Event::Progress { phase: Phase::Waiting, .. }] = &events[..] else { panic!("{events:?}") };
    let shown = |at: u64, of: &str| Ask {
        id: format!("a {at}"),
        about: About::Permission {
            tool: "Bash".into(),
            input: json!({ "kind": "shell", "command": "a -x && b -x" }),
            description: Some(of.into()),
        },
    };
    assert_eq!(**ask, shown(0, "Command 1 of 2: a -x"));
    // Answered elsewhere, it goes on to the next.
    let (events, _) = talk.hear([approval("approval/updated", 1)]);
    let second = Event::Ask(Box::new(shown(1, "Command 2 of 2: b -x")));
    assert_eq!(events[..2], [Event::Withdraw("a 0".into()), second]);
    let reply = |at: u64, reply| Command::Answer { ask: format!("a {at}"), reply };
    assert_eq!(talk.tell(reply(0, Reply::Allow { always: true })).1, [Value::Null; 0], "too late");
    let (_, asked) = talk.tell(reply(1, Reply::Allow { always: true }));
    let params = &asked[0]["params"];
    assert_eq!((&asked[0]["method"], &params["approvalId"]), (&json!("approval/decide"), &json!("a")));
    assert_eq!((&params["requirementId"]["sourceIndex"], &params["choiceId"]), (&json!(1), &json!("rule")));

    for (answer, choice) in [(Reply::Allow { always: false }, "once"), (Reply::Deny, "no")] {
        talk.hear([notice("approval/resolved", json!({ "approvalId": "a" })), approval("approval/requested", 0)]);
        assert_eq!(talk.tell(reply(0, answer)).1[0]["params"]["choiceId"], choice);
    }
    talk.hear([notice("approval/resolved", json!({ "approvalId": "a" })), approval("approval/requested", 0)]);
    let (events, _) = talk.hear([notice("approval/resolved", json!({ "approvalId": "a" })), over(&turn, "cancelled")]);
    assert_eq!(events, [Event::Withdraw("a 0".into()), Event::Done(Outcome::Stopped)]);

    let (mut talk, _) = Talk::running(in_mode(PermissionMode::Yolo));
    let (events, asked) = talk.hear([approval("approval/requested", 0)]);
    assert_eq!((events, &asked[0]["params"]["choiceId"]), (vec![], &json!("once")), "nobody is asked");
}

#[test]
fn an_edit_of_the_project_is_accepted_and_nothing_else() {
    let asked = |path: &str, access: &str, protected: Value, escalated: Value| {
        json!({ "sessionId": "s", "approvalId": "a", "currentRequirementId": { "sourceIndex": 0 },
            "protectedWrite": protected, "judgeEscalated": escalated,
            "availableChoices": [{ "choiceId": "once", "decision": "approved", "scope": "once" }],
            "subject": { "kind": "fileAccess", "path": path, "access": access } })
    };
    let (yes, no) = (|| json!(true), || json!(false));
    let cases = [
        (asked("/p/a.txt", "write", no(), no()), true),
        (asked("src/a.txt", "readWrite", no(), no()), true),
        (asked("/p/a.txt", "read", no(), no()), false),
        (asked("/p2/a.txt", "write", no(), no()), false),
        (asked("/p/../etc/a", "write", no(), no()), false),
        (asked("../a", "write", no(), no()), false),
        (asked("", "write", no(), no()), false),
        (asked("/p/.git/config", "write", yes(), no()), false),
        (asked("/p/a.txt", "write", no(), yes()), false),
        (asked("/p/a.txt", "write", Value::Null, no()), false),
    ];
    for (params, accepted) in cases {
        let (mut talk, _) = Talk::running(in_mode(PermissionMode::AcceptEdits));
        let (events, asked) = talk.hear([notice("approval/requested", params.clone())]);
        assert_eq!((asked.len() == 1, events.is_empty()), (accepted, accepted), "{params}");
    }
}

#[test]
fn questions_that_came_together_are_answered_together() {
    let question = |id: &str, mode: &str| {
        json!({ "id": id, "question": "Which?", "selection": { "mode": mode },
            "options": [{ "label": "A", "description": "a" }, { "label": "B" }] })
    };
    let asked = notice(
        "userInput/requested",
        json!({ "sessionId": "s", "userInputId": "u", "questions": [question("x", "single"), question("y", "multiple")] }),
    );
    let picked = |labels: &[&str], text: Option<&str>| {
        let option_ids = labels.iter().map(ToString::to_string).collect();
        Reply::Answered(QuestionAnswer { option_ids, text: text.map(String::from), value: None })
    };
    let x = || json!({ "questionId": "x", "selectedLabel": "B" });
    let cases = [
        (
            [picked(&["B"], None), picked(&["A", "B"], Some("both "))],
            json!([x(), { "questionId": "y", "selectedLabels": ["A", "B"], "freeText": "both" }]),
        ),
        ([picked(&["B"], None), Reply::Skipped], json!([x()])),
        ([Reply::Skipped, Reply::Skipped], Value::Null),
    ];
    for (replies, answers) in cases {
        let (mut talk, _) = Talk::running(in_mode(PermissionMode::Default));
        let (events, _) = talk.hear([asked.clone()]);
        assert_eq!(events.iter().filter(|event| matches!(event, Event::Ask(_))).count(), 2);
        let [first, second] = replies;
        assert_eq!(talk.tell(Command::Answer { ask: "u x".into(), reply: first }).1, [Value::Null; 0]);
        let (_, asked) = talk.tell(Command::Answer { ask: "u y".into(), reply: second });
        let method = if answers.is_null() { "userInput/cancel" } else { "userInput/answer" };
        assert_eq!((&*methods(&asked), &asked[0]["params"]["answers"]), (&[method][..], &answers));
        if !answers.is_null() {
            let (_, asked) = talk.hear([refusal(&asked[0], "invalid")]);
            assert_eq!(methods(&asked), ["userInput/cancel"], "it does not wait for ever");
        }
    }
}

#[test]
fn a_turn_goes_on_with_what_was_added_too_late() {
    let (mut talk, turn) = Talk::running(in_mode(PermissionMode::Default));
    let (_, asked) = talk.tell(more(7));
    assert_eq!((&*methods(&asked), &asked[0]["params"]["expectedTurnId"]), (&["turn/steer"][..], &json!(turn)));
    let added = text(&asked[0]["params"]["commandId"]);
    assert_eq!(talk.hear([over(&turn, "completed")]).0, [point(&turn)], "Muse starts another");
    talk.hear([notice("turn/started", json!({ "turnId": added }))]);
    assert_eq!(talk.hear([over(&added, "completed")]).0, [point(&added), Event::Done(Outcome::Done)]);

    // Stopped, so is the one that Muse starts.
    let turn = talk.starts();
    let (_, asked) = talk.tell(more(8));
    let added = text(&asked[0]["params"]["commandId"]);
    assert_eq!(methods(&talk.tell(Command::Interrupt).1), ["turn/interrupt"]);
    assert_eq!(talk.hear([over(&turn, "cancelled")]), (vec![], vec![]));
    let (_, asked) = talk.hear([notice("turn/started", json!({ "turnId": added }))]);
    assert_eq!((&*methods(&asked), &asked[0]["params"]["turnId"]), (&["turn/interrupt"][..], &json!(added)));
    assert_eq!(talk.hear([over(&added, "cancelled")]).0, [Event::Done(Outcome::Stopped)]);

    // Read in the turn itself, it is no reason for another.
    let turn = talk.starts();
    let (_, asked) = talk.tell(more(8));
    let read = json!({ "kind": "userMessage", "commandId": asked[0]["params"]["commandId"] });
    let read = notice("item/completed", json!({ "sessionId": "s", "turnId": turn, "item": read }));
    assert_eq!(talk.hear([read, over(&turn, "completed")]).0, [point(&turn), Event::Done(Outcome::Done)]);

    // Refused, before the turn ends and after.
    for is_late in [false, true] {
        let turn = talk.starts();
        let (_, asked) = talk.tell(more(9));
        let (refused, over) = (refusal(&asked[0], "staleTurn"), over(&turn, "completed"));
        let events = talk.hear(if is_late { [over, refused] } else { [refused, over] }).0;
        let (point, untold) = (point(&turn), Event::Untold(9));
        let expected = if is_late { [point, untold] } else { [untold, point] };
        assert_eq!((&events[..2], &events[2..]), (&expected[..], &[Event::Done(Outcome::Done)][..]));
    }
}

#[test]
fn what_changes_is_told_before_the_next_prompt() {
    use PermissionMode::{AcceptEdits, BypassPermissions, Default, DontAsk, Plan, Yolo};
    let to = |mode| Session { model: Some("other".into()), effort: Some("low".into()), ..in_mode(mode) };
    let cases = [(Default, AcceptEdits), (AcceptEdits, Default), (BypassPermissions, Yolo), (Yolo, DontAsk)];
    let others = [(Default, Plan), (Plan, Default), (Default, Yolo), (BypassPermissions, AcceptEdits)];
    for (cases, is_kept) in [(cases, true), (others, false)] {
        for (before, after) in cases {
            let (mut talk, ..) = Talk::open(in_mode(before));
            assert_eq!(
                talk.0.adapt(&in_mode(before), &to(after), &mut Out::default()),
                is_kept,
                "{before:?} {after:?}"
            );
        }
    }
    let (mut talk, ..) = Talk::open(in_mode(Default));
    let moved = Session { cwd: "/q".into(), ..in_mode(Default) };
    assert!(!talk.0.adapt(&in_mode(Default), &moved, &mut Out::default()));

    // The copy of a conversation forgets the mode it had.
    let session = Session { resume: Some("old".into()), resume_at: Some("t".into()), ..to(Yolo) };
    let mut talk = Talk(Muse::open(&session, &mut Out::default()));
    talk.tell(prompt("go"));
    let (_, asked) = talk.hear([answer(1, json!({ "schema": { "version": 1 } }))]);
    assert_eq!(
        (&asked[1]["method"], &asked[1]["params"]["cutPoint"]["lastTurnId"]),
        (&json!("session/fork"), &json!("t"))
    );
    let copy = json!({ "sessionId": "s", "modelId": "m", "approvalMode": { "mode": "onRequest" } });
    let (_, asked) = talk.hear([answer(2, json!({ "session": copy }))]);
    assert_eq!(methods(&asked), ["model/list", "session/setApprovalMode"]);
    assert_eq!(asked[1]["params"]["mode"], "allowAll");
    let (_, asked) = talk.hear([answer(4, json!({}))]);
    assert_eq!(
        (&*methods(&asked), &asked[0]["params"]["model"]["modelId"]),
        (&["session/setModel"][..], &json!("other"))
    );
    let (_, asked) = talk.hear([answer(5, json!({}))]);
    let params = &asked[0]["params"];
    assert_eq!((&*methods(&asked), &params["reasoningEffort"]), (&["turn/start"][..], &json!("low")));
    assert_eq!(params["sessionId"], "s");
}

#[test]
fn the_next_prompt_waits_for_a_summary() {
    let summary = |id: &str, status: &str, outcome: &str| {
        let item = json!({ "kind": "compaction", "itemId": id, "status": status, "outcome": outcome,
            "trigger": "manual", "tokensBefore": 900, "tokensAfter": 100, "reason": "enough" });
        notice("item/completed", json!({ "sessionId": "s", "turnId": "the last one", "item": item }))
    };
    let part = |part| Event::Part(Box::new(PartEvent(part)));
    let compacted =
        Part::Compaction { trigger: Trigger::Manual, pre_tokens: Some(900), post_tokens: Some(100), summary: None };
    let (mut talk, ..) = Talk::open(in_mode(PermissionMode::Default));
    assert_eq!(methods(&talk.tell(Command::Compact).1), ["session/compact"]);
    assert!(!talk.0.steers());
    let (events, _) = talk.hear([summary("1", "inProgress", ""), summary("1", "completed", "compacted")]);
    let context = || Event::Context { tokens: 100, window: None };
    let busy = Event::Progress { phase: Phase::Compacting, detail: None };
    assert_eq!(events, [busy, context(), part(compacted), Event::Done(Outcome::Done)]);
    assert_eq!(talk.hear([summary("1", "completed", "compacted")]).0, [], "once");

    talk.tell(Command::Compact);
    let (events, _) = talk.hear([summary("2", "completed", "noop")]);
    let nothing = Part::Notice {
        notice: json!({ "kind": "nothing_to_compact" }),
        detail: "Muse had nothing to compact (enough)".into(),
    };
    assert_eq!(events[1..], [part(nothing), Event::Done(Outcome::Done)]);

    talk.tell(Command::Compact);
    assert_eq!(talk.tell(Command::Interrupt).0, [Event::Done(Outcome::Stopped)]);
    assert_eq!(talk.tell(prompt("go")), (vec![], vec![]), "Muse still summarises");
    let (events, asked) = talk.hear([summary("3", "completed", "compacted")]);
    assert_eq!((events, methods(&asked)), (vec![context()], vec!["turn/start"]));

    let (mut talk, ..) = Talk::open(in_mode(PermissionMode::Default));
    let (_, asked) = talk.tell(Command::Compact);
    let (events, _) = talk.hear([refusal(&asked[0], "compactionUnavailable")]);
    assert!(matches!(&events[..], [Event::Done(Outcome::Failed { why: Failure::Other, .. })]), "{events:?}");
}

#[test]
fn a_failure_calls_for_something() {
    let cases = [
        (json!({ "message": "over", "quota": { "resetsAtMs": 5 } }), Failure::Limit { resets_at: Some(5) }),
        (json!({ "kind": "authRequired", "message": "bad key" }), Failure::SignedOut),
        (json!({ "kind": "modelError", "message": "not logged in: run /login" }), Failure::SignedOut),
        (json!({ "message": "try again", "retryable": true }), Failure::Busy),
        (json!({ "message": "oops" }), Failure::Other),
        (Value::Null, Failure::Other),
    ];
    for (error, expected) in cases {
        assert_eq!(why(account::failed(&error, "")), expected, "{error}");
    }

    let session = Session { resume: Some("gone".into()), ..in_mode(PermissionMode::Default) };
    let mut talk = Talk(Muse::open(&session, &mut Out::default()));
    talk.tell(prompt("go"));
    let (_, asked) = talk.hear([answer(1, json!({ "schema": { "version": 1 } }))]);
    assert_eq!((&asked[1]["method"], &asked[1]["params"]["sessionId"]), (&json!("session/resume"), &json!("gone")));
    let (events, _) = talk.hear([refusal(&asked[1], "sessionNotFound")]);
    assert!(matches!(&events[..], [Event::Done(Outcome::Failed { why: Failure::Lost, .. })]), "{events:?}");

    // Muse closes it in the middle of a turn, and opens it again for the next.
    let (mut talk, _) = Talk::running(in_mode(PermissionMode::Default));
    let (events, _) = talk.hear([notice("session/closed", json!({ "sessionId": "s", "reason": "idle" }))]);
    assert!(matches!(&events[..], [Event::Done(Outcome::Failed { .. })]), "{events:?}");
    assert_eq!(methods(&talk.tell(prompt("go")).1), ["session/resume"]);
}

#[test]
fn a_release_is_in_the_path_of_its_program() {
    let cases = [
        ("/home/a/.local/bin/muse-bin-1.4.14-R7309.1", Some([1, 4, 14])),
        (r"C:\agents\muse\1.4.13-R6996.1\muse.exe", Some([1, 4, 13])),
        ("/opt/1.2.3/bin/muse", None),
        ("/usr/bin/muse", None),
    ];
    for (program, expected) in cases {
        assert_eq!(release(program), expected, "{program}");
        let launch = launch(&Session { program: program.into(), args: vec!["serve".into()], ..Session::default() });
        let told: &[&str] = if expected.is_some() { &["serve", "-c", "run.reminder_roster={}"] } else { &["serve"] };
        assert_eq!(launch.args, told);
    }
}

#[test]
fn what_an_account_has_is_shown_in_words() {
    let row = |id: &str, label: &str| json!({ "modelId": id, "displayLabel": label, "providerId": "meta" });
    let mut spark = row("muse-spark-1.3", "muse-spark-1.3");
    (spark["variants"], spark["defaultReasoningEffort"]) = (json!(["minimal", "low"]), json!("low"));
    let foreign = json!({ "modelId": "x", "displayLabel": "X", "providerId": "other" });
    let models = account::models(&json!({ "models": [spark, row("m", "Em"), foreign] }));
    let shown: Vec<_> = models.iter().map(|model| (&*model.id, &*model.name, model.default)).collect();
    let expected = [("default", "Muse default", true), ("muse-spark-1.3", "Muse Spark 1.3", false), ("m", "Em", false)];
    assert_eq!(shown, expected);
    let efforts = |at: usize| {
        let efforts = models[at].effort.as_ref().unwrap();
        (efforts.levels.len(), efforts.default.as_deref())
    };
    assert_eq!((efforts(1), efforts(2)), ((2, Some("low")), (5, Some("high"))));

    let window =
        |used: f64, minutes: Value| json!({ "usedPercent": used, "windowDurationMins": minutes, "resetsAtMs": 7 });
    let limits = account::limits(&json!({ "window": window(12.5, json!(300)), "weekly": window(130.0, Value::Null) }));
    let shown: Vec<_> = limits.windows.iter().map(|window| (&*window.label, window.used_percent)).collect();
    assert_eq!(shown, [("5 hours", 12.5), ("Weekly", 100.0)]);
}
