use super::*;

fn permission(session: &str) -> Value {
    json!({ "sessionID": session, "id": "per_1", "action": "shell", "metadata": { "command": "git status" },
        "message": "Run git status" })
}

#[test]
fn a_subagent_is_answered_for_its_permission() {
    let mut scene = Scene::open();
    let reply = "/api/session/ses_child/permission/per_1/reply";
    scene.event("permission.asked", permission("ses_child"));
    assert!(scene.said().is_empty(), "it is of another conversation");
    scene.event("session.created", json!({ "sessionID": "ses_child", "parentID": "ses_1" }));
    for (option, decision) in [("once", "once"), ("reject", "reject")] {
        scene.event("permission.asked", permission("ses_child"));
        let asked = scene.said().remove(0);
        let call = &asked["params"]["toolCall"];
        assert_eq!((&call["name"], &call["title"]), (&json!("shell"), &json!("Run git status")));
        assert_eq!(call["rawInput"], json!({ "command": "git status" }));
        let outcome = json!({ "outcome": { "outcome": "selected", "optionId": option } });
        let line = json!({ "id": asked["id"], "result": outcome }).to_string();
        scene.does(|bridge, steps| bridge.line(&line, steps));
        assert_eq!(scene.told(reply, Value::Null), Some(json!({ "decision": decision })));
    }
    // Somebody answered in OpenCode itself.
    scene.event("permission.asked", permission("ses_child"));
    let number = scene.said().remove(0)["id"].clone();
    scene.event("permission.replied", json!({ "sessionID": "ses_child", "requestID": "per_1" }));
    let taken_back = scene.said().remove(0);
    assert_eq!((&taken_back["method"], &taken_back["params"]["requestId"]), (&json!("$/cancel_request"), &number));
}

/// The end of a prompt takes its questions away from the person, and a subagent is not to wait for ever.
#[test]
fn what_nobody_answers_is_refused_at_the_end() {
    let mut scene = Scene::open();
    scene.event("session.created", json!({ "sessionID": "ses_child", "parentID": "ses_1" }));
    scene.prompts("go");
    scene.told(&format!("{OWN}/prompt"), json!({ "id": "msg_1" }));
    scene.event("permission.asked", permission("ses_child"));
    scene.event("session.inbox.delivered", json!({ "inboxID": "msg_1" }));
    scene.event("session.execution.succeeded", json!({}));
    let decision = scene.told("/api/session/ses_child/permission/per_1/reply", Value::Null);
    assert_eq!(decision, Some(json!({ "decision": "reject" })));
}

#[test]
fn a_form_is_a_question_for_each_field_that_counts() {
    let mut scene = Scene::open();
    let when = |op: &str| json!([{ "key": "target", "op": op, "value": "other" }]);
    let option = |id: &str, label: &str| json!({ "value": id, "label": label });
    let form = json!({ "id": "form_1", "sessionID": "ses_1", "title": "Review", "fields": [
        { "key": "target", "type": "string", "options": [option("parser", "Parser"), option("other", "")] },
        { "key": "other", "type": "string", "when": when("eq") },
        { "key": "from", "type": "string", "hidden": true, "default": "boite" },
        { "key": "attempts", "type": "integer", "title": "How often", "description": "At most", "when": when("neq") },
        { "key": "deep", "type": "boolean" },
        { "key": "files", "type": "multiselect", "custom": true, "options": [option("a", "A"), option("b", "B")] },
    ] });
    scene.event("form.created", json!({ "form": form }));
    let answers = [
        (json!({ "optionIds": ["parser"] }), "Review\ntarget"),
        (json!({ "optionIds": [], "text": "3" }), "Review\nHow often\nAt most"),
        (json!({ "optionIds": ["true"] }), "Review\ndeep"),
        (json!({ "optionIds": ["b"], "text": "c" }), "Review\nfiles"),
    ];
    let mut asked = vec![];
    for (answer, says) in answers {
        let question = scene.said().remove(0);
        assert_eq!((&question["method"], &question["params"]["text"]), (&json!("_boite/question"), &json!(says)));
        asked.push(question["params"].clone());
        let line = json!({ "id": question["id"], "result": answer }).to_string();
        scene.does(|bridge, steps| bridge.line(&line, steps));
    }
    let labels: Vec<_> = list(&asked[0]["options"]).map(|option| words(&option["label"])).collect();
    assert_eq!((labels, &asked[0]["allowText"]), (vec!["Parser", "other"], &json!(false)));
    assert_eq!((&asked[1]["allowText"], &asked[3]["multiple"]), (&json!(true), &json!(true)));
    let body = scene.told("/api/session/ses_1/form/form_1/reply", Value::Null).unwrap();
    let answer = json!({ "target": "parser", "from": "boite", "attempts": 3, "deep": true, "files": ["b", "c"] });
    assert_eq!(body["answer"], answer);

    scene.event("form.created", json!({ "form": form }));
    let number = scene.said().remove(0)["id"].clone();
    let line = json!({ "id": number, "result": null }).to_string();
    scene.does(|bridge, steps| bridge.line(&line, steps));
    assert_eq!(scene.call("/api/session/ses_1/form/form_1").method, "DELETE", "nobody fills it in");
}

#[test]
fn only_a_question_of_its_model_does_not_wait() {
    let mut scene = Scene::open();
    scene.event("session.created", json!({ "sessionID": "ses_child", "parentID": "ses_1" }));
    let field = json!({ "key": "q0", "type": "string", "custom": true, "options": [{ "value": "a", "label": "A" }] });
    let closed = json!({ "key": "q0", "type": "boolean" });
    let cases = [
        ("question", "ses_1", &field, false),
        ("question", "ses_child", &field, true),
        ("question", "ses_1", &closed, true),
        ("mcp-elicitation", "ses_1", &field, true),
    ];
    for (kind, session, field, waits) in cases {
        let form = json!({ "id": "form_1", "sessionID": session, "metadata": { "kind": kind }, "fields": [field] });
        scene.event("form.created", json!({ "form": form }));
        assert_eq!(scene.said().remove(0)["params"]["waits"], waits, "{kind} {session} {field}");
    }
}

/// A form that a program reads takes the answer as it is.
#[test]
fn only_a_model_reads_that_a_script_answered() {
    let options = json!([{ "value": "a", "label": "A" }]);
    let fields = json!([
        { "key": "open", "type": "string", "custom": true, "options": options },
        { "key": "closed", "type": "string", "options": options },
        { "key": "many", "type": "multiselect", "custom": true, "options": options },
        { "key": "sure", "type": "boolean" },
        { "key": "times", "type": "integer" },
    ]);
    let expected = [
        ("question", json!({ "open": "NOTE\na", "closed": "a", "many": ["a", "NOTE"], "sure": true, "times": 3 })),
        ("mcp-elicitation", json!({ "open": "a", "closed": "a", "many": ["a"], "sure": true, "times": 3 })),
    ];
    for (kind, expected) in expected {
        let mut scene = Scene::open();
        let form = json!({ "id": "form_1", "sessionID": "ses_1", "metadata": { "kind": kind }, "fields": fields });
        scene.event("form.created", json!({ "form": form }));
        for id in ["a", "a", "a", "true", "3"] {
            let number = scene.said().remove(0)["id"].clone();
            let line =
                json!({ "id": number, "result": { "optionIds": [id], "text": null, "note": "NOTE" } }).to_string();
            scene.does(|bridge, steps| bridge.line(&line, steps));
        }
        let body = scene.told("/api/session/ses_1/form/form_1/reply", Value::Null).unwrap();
        assert_eq!(body["answer"], expected, "{kind}");
    }
}
