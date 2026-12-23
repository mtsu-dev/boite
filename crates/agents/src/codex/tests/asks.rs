//! What Codex asks of the person.

use super::*;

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
