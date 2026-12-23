//! How a conversation opens, and what is set before its prompt.

use super::*;

fn waits(session: Session, capabilities: Value) -> (Talk, Vec<Value>) {
    let (mut talk, _) = Talk::open(&session);
    talk.command(prompt("hello"));
    let sent = talk.answers(json!({ "agentCapabilities": capabilities })).1;
    (talk, sent)
}

#[test]
fn a_conversation_that_does_not_open_is_kept_unless_it_is_gone() {
    let gone = |why: &str| {
        let message = format!(
            "opencode no longer has this conversation ({why}). Send the message again: Boite starts a new session that \
             carries the conversation so far."
        );
        (Failure::Lost, message)
    };
    let kept = |kind, why: &str| {
        let message = format!(
            "opencode could not open this conversation ({why}). The session is kept: send the message again to retry."
        );
        (kind, message)
    };
    let service = json!({ "service": "session" });
    for (code, message, data, expected) in [
        (-32603, "Internal error: disk full", json!({}), kept(Failure::Unsure, "disk full")),
        (-32000, "Authentication required", json!({}), kept(Failure::Other, "Authentication required")),
        (-32002, "no", json!({}), gone("no")),
        // OpenCode 2, then 1, then one that hides its reason.
        (-32602, "session not found: s", json!({}), gone("session not found: s")),
        (-32603, "OpenCode service failure", service, kept(Failure::Unsure, "OpenCode service failure")),
        (-32603, "Internal error", json!({ "details": "No such conversation" }), gone("No such conversation")),
    ] {
        let old = Session { resume: Some("s".into()), ..session("opencode", &["acp"]) };
        let (mut talk, sent) = waits(old, json!({ "sessionCapabilities": { "resume": {} } }));
        assert_eq!(only(&sent).0, "session/resume");
        let error = json!({ "code": code, "message": message, "data": data });
        let (events, _) = talk.line(&json!({ "id": talk.last, "error": error }).to_string());
        assert_eq!(failed(&events), (expected.0, &*expected.1));
        assert_eq!(only(&talk.command(prompt("hello")).1).0, "session/resume", "the core decides what to forget");
    }
    let old = Session { resume: Some("s".into()), ..session("local", &[]) };
    let (mut talk, _) = Talk::open(&old);
    talk.command(prompt("hello"));
    let (events, sent) = talk.answers(json!({}));
    assert_eq!((failed(&events).0, sent.len()), (Failure::Lost, 0), "it has no way to go back to one");
}

fn option(id: &str, category: &str, current: &str, values: &[&str]) -> Value {
    let values: Vec<_> = values.iter().map(|value| json!({ "value": value, "name": value })).collect();
    json!({ "id": id, "category": category, "type": "select", "currentValue": current, "options": values })
}

/// OpenCode's option, with its groups, then what Grok sends beside it.
#[test]
fn the_models_of_an_agent_are_listed() {
    let options = json!([{ "id": "model", "category": "model", "currentValue": "a/two", "options": [
        { "group": "a", "name": "A", "options": [{ "value": "a/one", "name": "One" }, { "value": "a/two", "name": "Two" }] },
        { "value": "b", "name": "B" },
    ] }, option("effort", "thought_level", "low", &["high", "low"])]);
    let told = json!({
        "sessionId": "s",
        "configOptions": options,
        "models": { "currentModelId": "grok-5", "availableModels": [{ "modelId": "grok-5", "name": "Grok 5", "_meta": {
            "reasoningEfforts": [{ "id": "high", "label": "High", "default": true }, { "id": "low", "label": "Low" }] } }] },
    });
    let listed = |program: &str| {
        let (mut talk, sent) = Talk::open(&Session { look: true, ..session(program, &[]) });
        assert_eq!(sent.len(), 1);
        talk.answers(json!({ "agentCapabilities": { "sessionCapabilities": { "delete": {} } } }));
        let (events, sent) = talk.answers(told.clone());
        assert_eq!(events, [Event::Session { id: "s".into(), resume_at: None }]);
        assert_eq!(only(&sent), ("session/delete", &json!({ "sessionId": "s" })), "nobody goes on with it");
        let (events, _) = talk.refuses(-32601, "no");
        let [Event::Models(models)] = &events[..] else { panic!("{events:?}") };
        let levels = |model: &Model| {
            let effort = model.effort.as_ref()?;
            Some((
                effort.levels.iter().map(|level| level.id.clone()).collect::<Vec<_>>().join(" "),
                effort.default.clone()?,
            ))
        };
        models.iter().map(|model| (model.id.clone(), model.default, levels(model))).collect::<Vec<_>>()
    };
    let plain = |id: &str| (id.to_string(), false, None);
    let scale = |default: &str| Some(("low high".to_string(), default.to_string()));
    assert_eq!(listed("opencode"), [plain("a/one"), ("a/two".into(), true, scale("low")), plain("b")]);
    assert_eq!(listed("grok"), [("grok-5".into(), true, scale("high"))]);
}

#[test]
fn a_model_that_cannot_be_had_fails_the_prompt_rather_than_answer_from_another() {
    let options = |current: &str| json!([option("m", "model", current, &["a", "b"])]);
    let told = |current: &str| json!({ "sessionId": "s", "configOptions": options(current) });
    let on = |model: &str| Session { model: Some(model.into()), ..session("opencode", &["acp"]) };

    let (mut talk, sent) = Talk::answering(&on("b"), json!({}), told("a"));
    assert_eq!(only(&sent), ("session/set_config_option", &json!({ "sessionId": "s", "configId": "m", "value": "b" })));
    let (events, sent) = talk.refuses(-32603, "it is down");
    assert_eq!(failed(&events), (Failure::Other, "thread.model: opencode refused the model b: it is down"));
    assert_eq!(sent, [] as [Value; 0]);
    // The next prompt asks again, and back to its own model by its name.
    assert_eq!(only(&talk.command(prompt("again")).1).0, "session/set_config_option");
    assert_eq!(only(&talk.answers(json!({ "configOptions": options("b") })).1).0, "session/prompt");
    assert!(talk.adapt(&on("b"), &session("opencode", &["acp"])));
    assert_eq!(only(&talk.again("more").1).1["value"], "a");

    let mut talk = Talk::open(&on("c")).0;
    talk.command(prompt("hello"));
    talk.answers(json!({}));
    let (events, _) = talk.answers(told("a"));
    assert_eq!(failed(&events), (Failure::Other, "thread.model: opencode offers no model c; it offers a, b"));

    // One that Boite adds takes some time to be there.
    let added = Session { added: Some("douane/".into()), ..on("douane/x") };
    let (mut talk, sent) = Talk::answering(&added, json!({}), told("a"));
    assert_eq!(only(&sent).1["value"], "douane/x");
    assert_eq!(talk.refuses(-32603, "not yet"), (vec![], vec![]));
    let wait = talk.codec.waits();
    assert_eq!(wait, Some(Duration::from_millis(250)));
    let mut out = Out::default();
    talk.codec.woken(&mut out);
    assert_eq!(only(&talk.turn(out).1).1["value"], "douane/x");
    assert_eq!(only(&talk.answers(json!({})).1).0, "session/prompt");
}

/// A conversation it goes on with may not say which model is its own, nor what there is to choose from.
#[test]
fn another_conversation_says_what_this_one_does_not() {
    let wanted = Session {
        model: Some("default".into()),
        effort: Some("high".into()),
        resume: Some("s".into()),
        ..session("local", &[])
    };
    let able = json!({ "loadSession": true, "sessionCapabilities": { "delete": {} } });
    let (mut talk, sent) = waits(wanted, able);
    assert_eq!(only(&sent).0, "session/load");
    let (_, sent) = talk.answers(json!({}));
    assert_eq!(only(&sent), ("session/new", &json!({ "cwd": "/project", "mcpServers": [] })));
    let options = json!([option("m", "model", "own", &["own"]), option("e", "thought_level", "low", &["low", "high"])]);
    let (events, sent) = talk.answers(json!({ "sessionId": "t", "configOptions": options }));
    assert!(matches!(&events[..], [Event::Models(models)] if models[0].id == "own"), "{events:?}");
    let sent: Vec<_> = sent.iter().map(|sent| (sent["method"].as_str().unwrap(), sent["params"].clone())).collect();
    let set = json!({ "sessionId": "s", "configId": "e", "value": "high" });
    assert_eq!(sent, [("session/delete", json!({ "sessionId": "t" })), ("session/set_config_option", set)]);

    // The next one that goes on knows it from the start, and asks for its model the way the option wants.
    let cold =
        Session { model: Some("other".into()), resume: Some("s".into()), known: talk.known, ..session("local", &[]) };
    let (mut talk, _) = waits(cold.clone(), json!({ "loadSession": true }));
    let (events, _) = talk.answers(json!({}));
    assert_eq!(failed(&events).1, "thread.model: local offers no model other; it offers own");
    let cold = Session { model: Some("own".into()), effort: Some("low".into()), ..cold };
    let (mut talk, _) = waits(cold, json!({ "loadSession": true }));
    let (_, sent) = talk.answers(json!({}));
    assert_eq!(
        only(&sent),
        ("session/set_config_option", &json!({ "sessionId": "s", "configId": "m", "value": "own" }))
    );
}

/// The levels of a model are those of the conversation that is on it.
#[test]
fn a_look_at_one_model_chooses_nothing_else() {
    let levels = |current: &str, levels: &[&str]| {
        let mode = option("mode", "mode", "build", &["build", "plan"]);
        json!([option("m", "model", current, &["a", "b"]), option("e", "thought_level", "low", levels), mode])
    };
    let look = Session { look: true, model: Some("b".into()), ..session("local", &[]) };
    let (mut talk, _) = Talk::open(&look);
    talk.answers(json!({}));
    let (_, sent) = talk.answers(json!({ "sessionId": "s", "configOptions": levels("a", &["low"]) }));
    assert_eq!(only(&sent).1["value"], "b");
    let (events, sent) = talk.answers(json!({ "configOptions": levels("b", &["low", "max"]) }));
    assert_eq!(sent, [] as [Value; 0]);
    let [Event::Models(models)] = &events[..] else { panic!("{events:?}") };
    let shown = models.iter().map(|model| (&*model.id, model.default, model.effort.as_ref().map(|it| it.levels.len())));
    assert_eq!(shown.collect::<Vec<_>>(), [("a", true, None), ("b", false, Some(2))]);
}

#[test]
fn an_agent_without_a_way_to_compact_is_asked_for_a_summary_that_nobody_sees() {
    let wanted = Session { summary: Some("Sum it up.".into()), ..session("agent", &[]) };
    let mut talk = Talk::answering(&wanted, json!({}), json!({ "sessionId": "s" })).0;
    let compacts = Event::phase(Phase::Compacting);
    let summing = |talk: &mut Talk, last: &str| {
        talk.answers(json!({ "stopReason": "end_turn" }));
        let (_, sent) = talk.command(Command::Compact);
        assert_eq!(only(&sent).1["prompt"][0]["text"], "Sum it up.");
        assert_eq!(talk.text("Let me look first."), std::slice::from_ref(&compacts));
        let call = json!({ "sessionUpdate": "tool_call", "toolCallId": "c", "title": "Look", "status": "completed" });
        assert_eq!(talk.says(call), std::slice::from_ref(&compacts));
        talk.text(last);
        talk.answers(json!({ "stopReason": "end_turn" })).0
    };
    let events = summing(&mut talk, " ");
    assert_eq!(failed(&events).1, "The agent wrote no summary, so the conversation was not compacted.");
    assert!(!talk.codec.is_spent());
    let events = summing(&mut talk, "All of it. ");
    assert_eq!(events, [Event::Summed("All of it.".into()), Event::Done(Outcome::Done)]);
    assert!(talk.codec.is_spent(), "another process begins with it");
}

#[test]
fn who_sits_in_a_council_only_reads_or_does_not_answer() {
    let plan = Session { strict: true, permission_mode: PermissionMode::Plan, ..session("opencode", &["acp"]) };
    let (mut talk, _) = Talk::open(&plan);
    talk.command(prompt("hello"));
    talk.answers(json!({}));
    let (events, sent) = talk.answers(json!({ "sessionId": "s" }));
    let why = "execution.acp.permissionMode: native agent offers no exact mode for plan";
    assert_eq!((failed(&events).1, sent), (why, vec![]));

    let modes = json!({ "currentModeId": "build", "availableModes": [{ "id": "build" }, { "id": "plan" }] });
    let (mut talk, sent) = Talk::answering(&plan, json!({}), json!({ "sessionId": "s", "modes": modes }));
    assert_eq!(only(&sent).0, "session/set_mode");
    let (events, sent) = talk.refuses(-32603, "not today");
    let why = "execution.acp.permissionMode: native agent refused plan: not today";
    assert_eq!((failed(&events).1, sent), (why, vec![]));
}

#[test]
fn an_agent_is_given_the_servers_it_can_reach() {
    let server = Server { name: "notes".into(), url: "http://127.0.0.1:9/mcp/notes".into(), edition: 1 };
    for (resume, method) in [(None, "session/new"), (Some("s".to_string()), "session/load")] {
        let session = Session { servers: vec![server.clone()], resume, ..session("agent", &[]) };
        let given = |capabilities: Value| {
            let mut talk = Talk::open(&session).0;
            let sent = talk.answers(json!({ "agentCapabilities": capabilities })).1;
            assert_eq!(sent[0]["method"], method);
            sent[0]["params"]["mcpServers"].clone()
        };
        let headers = json!([{ "name": "Authorization", "value": format!("Bearer {TOKEN}") }]);
        let entry = json!([{ "type": "http", "name": "notes", "url": server.url, "headers": headers }]);
        assert_eq!(given(json!({ "loadSession": true, "mcpCapabilities": { "http": true } })), entry);
        assert_eq!(given(json!({ "loadSession": true })), json!([]), "it would refuse them");
    }
}
