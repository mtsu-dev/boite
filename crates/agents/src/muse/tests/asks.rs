//! What Muse asks of the person.

use super::*;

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
