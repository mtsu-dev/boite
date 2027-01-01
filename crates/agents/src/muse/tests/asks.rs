//! What Muse asks of the person.

use super::*;
use crate::command::{BY_SCRIPT, LATER};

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
            path: None,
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

    let (mut talk, _) = Talk::running(in_mode(PermissionMode::Default));
    for (decision, end) in
        [("approvedForSession", Event::Granted("a 0".into())), ("denied", Event::Withdraw("a 0".into()))]
    {
        talk.hear([approval("approval/requested", 0)]);
        let (events, _) = talk.hear([notice("approval/resolved", json!({ "approvalId": "a", "decision": decision }))]);
        assert_eq!(events, [end], "{decision}");
    }

    let (mut talk, _) = Talk::running(in_mode(PermissionMode::Yolo));
    let (events, asked) = talk.hear([approval("approval/requested", 0)]);
    assert_eq!((events, &asked[0]["params"]["choiceId"]), (vec![], &json!("once")), "nobody is asked");
}

#[test]
fn an_edit_that_muse_does_not_guard_is_for_the_core_to_place() {
    let asked = |access: &str, protected: Value, escalated: Value| {
        json!({ "sessionId": "s", "approvalId": "a", "currentRequirementId": { "sourceIndex": 0 },
            "protectedWrite": protected, "judgeEscalated": escalated, "availableChoices": [],
            "subject": { "kind": "fileAccess", "path": "a.txt", "access": access } })
    };
    let (yes, no) = (|| json!(true), || json!(false));
    let cases = [
        (asked("write", no(), no()), true),
        (asked("readWrite", no(), no()), true),
        (asked("write", Value::Null, Value::Null), true),
        (asked("read", no(), no()), false),
        (asked("write", yes(), no()), false),
        (asked("write", no(), yes()), false),
    ];
    for (params, is_edit) in cases {
        for mode in [PermissionMode::AcceptEdits, PermissionMode::Default] {
            let (mut talk, _) = Talk::running(in_mode(mode));
            let (events, _) = talk.hear([notice("approval/requested", params.clone())]);
            let expected = is_edit && mode == PermissionMode::AcceptEdits;
            assert_eq!(matches!(&events[0], Event::Edit { path, .. } if path == "a.txt"), expected, "{params}");
        }
    }
}

#[test]
fn questions_that_came_together_are_answered_together() {
    let question = |id: &str, mode: &str| {
        json!({ "id": id, "header": "Pick", "question": "Which?", "selection": { "mode": mode },
            "options": [{ "label": "A", "description": "a" }, { "label": "B" }, { "label": "A" }, { "label": "" }] })
    };
    let asked = notice(
        "userInput/requested",
        json!({ "sessionId": "s", "userInputId": "u", "questions": [question("x", "single"), question("y", "multiple")] }),
    );
    let picked = |labels: &[&str], text: Option<&str>| {
        let option_ids = labels.iter().map(ToString::to_string).collect();
        Reply::Answered(QuestionAnswer { option_ids, text: text.map(String::from), ..QuestionAnswer::default() })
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
        let texts = events.iter().filter_map(|event| match event {
            Event::Ask(ask) if let About::Question { text, options, .. } = &ask.about => {
                Some((&**text, options.iter().map(|option| &*option.id).collect::<Vec<_>>()))
            }
            _ => None,
        });
        assert_eq!(texts.collect::<Vec<_>>(), [("Pick: Which?", vec!["A", "B"]), ("Pick: Which?", vec!["A", "B"])]);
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
fn the_long_answer_of_a_script_fits() {
    for (length, is_cut) in [(300, false), (450, true)] {
        let (mut talk, _) = Talk::running(in_mode(PermissionMode::Default));
        let asked = json!({ "id": "x", "question": "Which?", "selection": { "mode": "single" } });
        talk.hear([notice(
            "userInput/requested",
            json!({ "sessionId": "s", "userInputId": "u", "questions": [asked] }),
        )]);
        let text = Some("\u{e9}".repeat(length));
        let reply = Reply::Answered(QuestionAnswer { text, by_script: Some(true), ..QuestionAnswer::default() });
        let (_, asked) = talk.tell(Command::Answer { ask: "u x".into(), reply });
        let said = asked[0]["params"]["answers"][0]["freeText"].as_str().unwrap();
        assert!(said.starts_with(BY_SCRIPT) && said.chars().count() <= 500, "{said}");
        assert_eq!(said.ends_with(" [cut]"), is_cut, "{said}");
    }
}

#[test]
fn a_question_of_its_model_is_answered_at_once() {
    let mut open = Talk::running(in_mode(PermissionMode::Default));
    let ask = |tool: &str, turn: &str| {
        let one = |id: &str| json!({ "id": id, "question": "Which?", "selection": { "mode": "single" } });
        let params = json!({ "sessionId": "s", "userInputId": "u", "turnId": turn, "toolName": tool,
            "questions": [one("x"), one("y")] });
        notice("userInput/requested", params)
    };
    let waits = |events: &[Event]| {
        let of = |event: &Event| match event {
            Event::Ask(ask) if let About::Question { waits, .. } = ask.about => Some(waits),
            _ => None,
        };
        events.iter().filter_map(of).collect::<Vec<_>>()
    };
    let (talk, turn) = (&mut open.0, open.1.clone());
    assert_eq!(waits(&talk.hear([ask("request_user_input", &turn)]).0), [false; 2]);
    let mut later = |ask: &str| talk.tell(Command::Answer { ask: ask.into(), reply: Reply::Later }).1;
    assert_eq!(later("u x"), [Value::Null; 0]);
    let said = |id: &str| json!({ "questionId": id, "freeText": LATER });
    assert_eq!(later("u y")[0]["params"]["answers"], json!([said("x"), said("y")]));
    assert!(LATER.chars().count() <= 500, "Muse takes no more");

    // Of something else than the tool of its model, or of a subagent that no message reaches.
    for asked in [ask("some_server", &turn), ask("request_user_input", "another")] {
        let (mut talk, _) = Talk::running(in_mode(PermissionMode::Default));
        assert_eq!(waits(&talk.hear([asked]).0), [true; 2]);
    }
}
