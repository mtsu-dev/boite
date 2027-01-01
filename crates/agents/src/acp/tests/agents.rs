//! What each agent does in a way of its own.

use super::*;
use crate::command::LATER;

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
    let goes_on = [Event::Model("grok-4.6".into()), Event::phase(Phase::Waiting)];
    assert_eq!(events, goes_on, "the same turn goes on");
    assert!(!talk.codec.steers(), "it is not asked again");
    assert_eq!(only(&sent).1["prompt"][0]["text"], "in French");
    assert_eq!(talk.answers(json!({ "stopReason": "end_turn" })).0, [Event::Done(Outcome::Done)]);

    let low = Session { model: Some("grok-4.5".into()), effort: Some("low".into()), ..grok.clone() };
    assert!(!talk.adapt(&grok, &Session { permission_mode: PermissionMode::Plan, ..low.clone() }));
    assert!(talk.adapt(&grok, &low));
    let (_, sent) = talk.command(prompt("more"));
    let params = json!({ "sessionId": "s", "modelId": "grok-4.5", "_meta": { "reasoningEffort": "low" } });
    assert_eq!(only(&sent), ("session/set_model", &params));
    assert_eq!(only(&talk.answers(json!({})).1).0, "session/prompt");
}

#[test]
fn a_command_of_grok_shows_what_it_printed() {
    let (mut talk, _) = Talk::answering(&session("grok", &["agent", "stdio"]), json!({}), json!({ "sessionId": "s" }));
    let mut ends = |id: &str, given: Value| {
        let told = json!({ "sessionUpdate": "tool_call", "toolCallId": id, "status": "completed", "rawOutput": given });
        card(&talk.says(told)).output.clone().unwrap()
    };
    let ran = json!({ "type": "Bash", "output": b"no\n", "output_for_prompt": "exit: 1\nno\n", "exit_code": 1 });
    assert_eq!(ends("a", ran), "no\n");
    assert_eq!(ends("b", json!({ "output": [], "output_for_prompt": "exit: 0\n" })), "", "it printed nothing");
    assert_eq!(ends("c", json!({ "output_for_prompt": "for the model" })), "for the model");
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
    let models = json!({ "currentModelId": "a", "availableModels": [{ "modelId": "a" }, { "modelId": "b" }] });
    let (events, sent) = talk.answers(json!({ "sessionId": "s", "modes": modes, "models": models }));
    let model = |id: &str, default| Model { id: id.into(), name: id.into(), default, ..Model::default() };
    let opened = [
        Event::Session { id: "s".into(), resume_at: None },
        Event::Models(vec![model("a", true), model("b", false)]),
        Event::Model("a".into()),
        Event::phase(Phase::Waiting),
    ];
    assert_eq!((&events[..], only(&sent).0), (&opened[..], "session/prompt"));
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
            path: None,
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
fn opencode_2_calls_a_tool_by_its_name_and_gives_its_output_as_text() {
    let info = json!({ "name": "OpenCode", "version": "2.6.6" });
    let bridge = session("", &["opencode", "-", "/windows.json", "opencode2"]);
    let (mut talk, _) = Talk::answering(&bridge, info, json!({ "sessionId": "s" }));
    talk.says(json!({ "sessionUpdate": "tool_call", "toolCallId": "c", "title": "bash", "rawInput": {} }));
    let ended = talk.says(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c", "title": "Lists the files",
        "status": "completed", "rawOutput": { "exit": 0 }, "content": [{ "type": "content", "content": { "type": "text", "text": "notes.md" } }] }));
    let tool = card(&ended);
    assert_eq!((tool.name.as_str(), tool.output.as_deref(), tool.documents.len()), ("bash", Some("notes.md"), 0));
    assert_eq!(only(&talk.command(steer("in French")).1).0, "_session/steering");
}

/// In a sandbox that the bridge cannot reach into, it speaks for itself.
#[test]
fn opencode_2_without_its_bridge_makes_way_for_what_it_is_told() {
    let info = json!({ "name": "OpenCode", "version": "2.6.6" });
    let (mut talk, _) = Talk::answering(&session("opencode2", &["acp"]), info, json!({ "sessionId": "s" }));
    assert!(!talk.codec.steers());
    assert_eq!(talk.command(steer("in French")), (vec![], vec![]));
    let call = json!({ "sessionUpdate": "tool_call", "toolCallId": "c", "title": "bash", "status": "completed" });
    talk.says(call);
    let mut out = Out::default();
    talk.codec.yields(&mut out);
    assert_eq!(only(&talk.turn(out).1).0, "session/cancel");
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

#[test]
fn a_question_of_opencode_that_does_not_wait_is_answered_at_once() {
    let info = json!({ "name": "opencode", "version": "2.0.0" });
    let (mut talk, _) = Talk::answering(&session("opencode2", &["acp"]), info, json!({ "sessionId": "s" }));
    for (told, waits) in [(json!(true), true), (json!(false), false), (Value::Null, true)] {
        let params = json!({ "sessionId": "s", "text": "Which?", "options": [], "allowText": true, "waits": told });
        let line = json!({ "id": 7, "method": "_boite/question", "params": params });
        let (events, _) = talk.line(&line.to_string());
        let [Event::Ask(ask)] = &events[..] else { panic!("{events:?}") };
        assert!(matches!(ask.about, About::Question { waits: it, .. } if it == waits), "{ask:?}");
        let (_, sent) = talk.command(Command::Answer { ask: "7".into(), reply: Reply::Later });
        assert_eq!(sent[0]["result"], json!({ "optionIds": [], "text": LATER }));

        talk.line(&line.to_string());
        let answer = QuestionAnswer { text: Some("Red".into()), by_script: Some(true), ..QuestionAnswer::default() };
        let (_, sent) = talk.command(Command::Answer { ask: "7".into(), reply: Reply::Answered(answer) });
        assert_eq!(sent[0]["result"], json!({ "optionIds": [], "text": "Red", "note": crate::BY_SCRIPT }));
    }
}
