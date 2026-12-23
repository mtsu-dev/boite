//! What each agent does in a way of its own.

use super::*;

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
