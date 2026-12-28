//! What Codex asks of the person.

use super::*;
use crate::command::LATER;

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
    let given = api::questions::QuestionAnswer {
        option_ids: vec!["x".into()],
        text: Some("more".into()),
        ..api::questions::QuestionAnswer::default()
    };
    assert_eq!(
        talk.tell(Command::Answer { ask: asked(&events[0]), reply: Reply::Answered(given) }).1,
        [] as [Value; 0]
    );
    let (_, sent) = talk.tell(Command::Answer { ask: asked(&events[1]), reply: Reply::Skipped });
    let answers = json!({ "answers": { "a": { "answers": ["x", "more"] }, "b": { "answers": [] } } });
    assert_eq!(sent[0]["result"], answers);
}

#[test]
fn a_stop_answers_whatever_waits() {
    let ask = |id: u64, method: &str, params: Value| json!({ "id": id, "method": method, "params": params });
    let mut talk = Talk::running(Session::default());
    let questions = json!([{ "id": "a", "question": "A?" }, { "id": "b", "question": "B?" }]);
    talk.hear([
        ask(7, "item/commandExecution/requestApproval", json!({ "command": "rm" })),
        ask(8, "mcpServer/elicitation/request", json!({ "serverName": "s", "mode": "form", "message": "Go?" })),
        ask(9, "item/tool/requestUserInput", json!({ "questions": questions })),
    ]);
    let (_, sent) = talk.tell(Command::Interrupt);
    let answers = sent.iter().map(|said| (said["id"].as_u64().unwrap(), &said["result"])).collect::<Vec<_>>();
    let (word, call, none) = (json!({ "decision": "cancel" }), json!({ "action": "cancel" }), json!({ "answers": {} }));
    assert_eq!(answers[..3], [(7, &word), (8, &call), (9, &none)]);
    assert_eq!((sent.len(), &sent[3]["method"]), (4, &json!("turn/interrupt")));
}

#[test]
fn each_request_has_its_own_answers() {
    let ask = |id: u64, names: &[&str]| {
        let questions = names.iter().map(|name| json!({ "id": name, "question": "Which?" })).collect::<Vec<_>>();
        json!({ "id": id, "method": "item/tool/requestUserInput", "params": { "questions": questions } })
    };
    let mut talk = Talk::running(Session::default());
    let (events, _) = talk.hear([ask(7, &["a", "b"]), ask(8, &["a"])]);
    let mut skips = |event: &Event| {
        let Event::Ask(asked) = event else { panic!("{event:?}") };
        talk.tell(Command::Answer { ask: asked.id.clone(), reply: Reply::Skipped }).1
    };
    let none = json!({ "answers": [] });
    assert!(skips(&events[0]).is_empty());
    assert_eq!(skips(&events[2])[0]["result"], json!({ "answers": { "a": none } }));
    assert_eq!(skips(&events[1])[0]["result"], json!({ "answers": { "a": none, "b": none } }));
}

#[test]
fn a_question_of_its_model_is_answered_at_once() {
    let ask = |questions: Value, thread: &str| {
        let params = json!({ "threadId": thread, "questions": questions });
        json!({ "id": 7, "method": "item/tool/requestUserInput", "params": params })
    };
    let waits = |events: &[Event]| {
        let of = |event: &Event| match event {
            Event::Ask(ask) if let About::Question { waits, .. } = ask.about => (ask.id.clone(), waits),
            _ => panic!("{event:?}"),
        };
        events.iter().map(of).collect::<Vec<_>>()
    };
    let mut talk = Talk::running(Session::default());
    let two = json!([{ "id": "a", "question": "A?", "options": [{ "label": "x" }] }, { "id": "b", "question": "B?" }]);
    let asked = waits(&talk.hear([ask(two, "t")]).0);
    assert_eq!(asked, [("7 a".into(), false), ("7 b".into(), false)]);
    let mut later = |id: &str| talk.tell(Command::Answer { ask: id.into(), reply: Reply::Later }).1;
    assert!(later("7 a").is_empty());
    let said = json!({ "answers": [LATER] });
    assert_eq!(later("7 b")[0]["result"], json!({ "answers": { "a": said, "b": said } }));

    // A secret, what Codex asks by itself, and a subagent that no message reaches.
    let cases = [
        (json!([{ "id": "key", "question": "Key?", "isSecret": true }]), "t"),
        (json!([{ "id": "mcp_tool_call_approval_call_1", "question": "Allow?" }]), "t"),
        (json!([{ "id": "skill_mcp_dependency_install", "question": "Install?" }]), "t"),
        (json!([{ "id": "a", "question": "A?" }]), "other"),
    ];
    for (questions, thread) in cases {
        let (events, _) = Talk::running(Session::default()).hear([ask(questions.clone(), thread)]);
        assert!(waits(&events)[0].1, "{questions}");
    }
}
