use super::*;

#[test]
fn a_conversation_opens_once_its_agents_are_read() {
    let mut scene = Scene::new(None, &[]);
    let headers = json!([{ "name": "Authorization", "value": "Bearer x" }]);
    let server = json!({ "type": "http", "name": "docs", "url": "http://127.0.0.1:1/mcp", "headers": headers });
    let number = scene.asks("session/new", json!({ "cwd": "/work", "mcpServers": [server] }));
    let Do::Start(start) = scene.todo.remove(0) else { panic!("it starts the server first") };
    let config: Value = serde_json::from_str(&start.config(None).unwrap()).unwrap();
    assert_eq!(
        config["mcp"]["docs"],
        json!({ "type": "remote", "url": "http://127.0.0.1:1/mcp", "headers": { "Authorization": "Bearer x" },
            "oauth": false, "enabled": true })
    );

    scene.does(|bridge, steps| bridge.started(Ok(()), steps));
    let body = scene.told(OWN, json!({ "id": "ses_1" }));
    assert_eq!(body, Some(json!({ "location": { "directory": "/work" } })));
    // The first list comes before OpenCode has read the folder.
    scene.told("/api/agent", json!([]));
    assert_eq!(scene.call("/api/agent").after, Duration::ZERO);
    scene.does(|bridge, steps| bridge.told(To::Part(AGENTS, 0), Ok(json!({ "data": [] })), steps));
    assert_eq!(scene.call("/api/agent").after, Duration::from_millis(250));
    let agents = json!([{ "id": "build", "name": "Build", "mode": "primary" }, { "id": "general", "mode": "subagent" },
        { "id": "title", "mode": "primary", "hidden": true }, { "id": "plan", "name": "Plan", "mode": "primary" }]);
    scene.does(|bridge, steps| bridge.told(To::Part(AGENTS, 0), Ok(json!({ "data": agents })), steps));
    let limit = json!({ "context": 1000, "input": 800 });
    let model = json!({ "providerID": "go", "id": "pickle", "name": "Pickle", "limit": limit });
    scene.told("/api/model", json!([model, { "providerID": "go", "id": "old", "enabled": false }]));
    scene.told("/api/model/default", json!({ "providerID": "go", "id": "pickle" }));
    assert!(scene.said().is_empty(), "it still waits for the commands");
    scene.told("/api/command", json!([{ "name": "review", "description": "Review it" }]));
    // Its tools come later still.
    let is = |status: &str| json!([{ "name": "docs", "status": { "status": status } }]);
    scene.told("/api/mcp", json!([]));
    scene.told("/api/mcp", is("pending"));
    assert!(scene.said().is_empty(), "the model would not see the tools of the server");
    assert_eq!(scene.call("/api/mcp").after, Duration::from_millis(250));
    scene.does(|bridge, steps| bridge.told(To::Part(4, 0), Ok(json!({ "data": is("connected") })), steps));

    let said = scene.said();
    let names: Vec<_> = list(&said[0]["availableCommands"]).map(|command| words(&command["name"])).collect();
    assert_eq!(names, ["compact", "review"]);
    assert_eq!((&said[1]["id"], &said[1]["result"]["sessionId"]), (&json!(number), &json!("ses_1")));
    let options = &said[1]["result"]["configOptions"];
    let values = |at: usize| list(&options[at]["options"]).map(|it| text(&it["value"])).collect::<Vec<_>>();
    assert_eq!((values(0), values(1)), (vec!["go/pickle".to_string()], vec!["default".to_string()]));
    assert_eq!((values(2), &options[2]["currentValue"]), (vec!["build".into(), "plan".into()], &json!("build")));
    let window = |place: &str| Do::Remember(place.into(), 800);
    assert_eq!(scene.todo, [window("ses_1"), window("/work")], "what a request may hold is less than the window");
}

/// It has its own models before those the person configured, and another one that it takes by itself.
#[test]
fn a_server_without_a_model_yet_is_waited_for() {
    let own = json!([{ "providerID": "free", "id": "one" }]);
    let begins = || {
        let mut scene = Scene::new(None, &[]);
        let number = scene.asks("session/new", json!({ "cwd": "/work" }));
        scene.does(|bridge, steps| bridge.started(Ok(()), steps));
        scene.told(OWN, json!({ "id": "ses_1" }));
        scene.told("/api/model/default", Value::Null);
        scene.told("/api/agent", json!([{ "id": "build" }]));
        scene.told("/api/command", json!([]));
        scene.told("/api/model", json!([]));
        (scene, number)
    };
    let models = |told: &Value| {
        let options = &told["result"]["configOptions"][0];
        let all: Vec<_> = list(&options["options"]).map(|model| text(&model["value"])).collect();
        (all, text(&options["currentValue"]))
    };

    let (mut scene, number) = begins();
    scene.told("/api/model/default", json!({ "providerID": "free", "id": "one" }));
    scene.told("/api/model", own.clone());
    assert!(scene.said().is_empty(), "nobody said that these are all");
    let late = scene.call("/api/model").to;
    scene.todo.clear();
    scene.event("model.updated", json!({}));
    scene.does(|bridge, steps| bridge.told(late, Ok(json!({ "data": own })), steps));
    scene.opens_with_parts();
    assert_eq!(models(&scene.answer(number)), (vec!["go/pickle".into()], "go/pickle".into()));

    // One that never says so has what it had after the last wait.
    let (mut scene, number) = begins();
    for _ in 0..6 {
        assert!(scene.said().is_empty());
        scene.told("/api/model/default", json!({ "providerID": "free", "id": "one" }));
        scene.told("/api/model", own.clone());
    }
    assert_eq!(models(&scene.answer(number)), (vec!["free/one".into()], "free/one".into()));
}

#[test]
fn a_choice_is_the_conversations_once_the_server_took_it() {
    let mut scene = Scene::open();
    let set = |option: &str, value: &str| json!({ "sessionId": "ses_1", "configId": option, "value": value });
    scene.asks("session/set_config_option", set("thought_level", "high"));
    let body = scene.told(&format!("{OWN}/model"), Value::Null);
    assert_eq!(body, Some(json!({ "model": { "providerID": "go", "id": "pickle", "variant": "high" } })));
    assert_eq!(scene.said()[0]["result"]["configOptions"][1]["currentValue"], "high");
    scene.asks("session/set_mode", json!({ "modeId": "plan" }));
    scene.fails(&format!("{OWN}/agent"));
    assert_eq!(scene.said()[0]["error"]["message"], "no");
    let number = scene.asks("session/set_config_option", set("model", "pickle"));
    assert_eq!(scene.answer(number)["error"]["message"], "OpenCode model must be provider/model, received pickle");
}

/// A second conversation only says what a new one starts with.
#[test]
fn an_example_leaves_the_conversation_alone() {
    let mut scene = Scene::open();
    let number = scene.asks("session/new", json!({ "cwd": "/work" }));
    let Call { to, .. } = scene.call("/api/session");
    scene.does(|bridge, steps| bridge.told(to, Ok(json!({ "data": { "id": "ses_2" } })), steps));
    for (part, told) in [json!([]), json!({}), json!([{ "id": "build" }]), json!([])].into_iter().enumerate() {
        scene.does(|bridge, steps| bridge.told(To::Part(part, 0), Ok(json!({ "data": told })), steps));
    }
    let said = scene.said();
    assert_eq!((said.len(), &said[0]["result"]["sessionId"]), (1, &json!("ses_2")), "{number}");
    scene.todo.clear();
    scene.asks("session/delete", json!({ "sessionId": "ses_2" }));
    assert_eq!(scene.call("/api/session/ses_2").method, "DELETE");
    scene.prompts("go on");
    scene.call(&format!("{OWN}/prompt"));
}

#[test]
fn a_server_that_does_not_start_says_why() {
    let mut scene = Scene::new(None, &[]);
    let number = scene.asks("session/load", json!({ "sessionId": "ses_1" }));
    scene.does(|bridge, steps| bridge.started(Err("it left".into()), steps));
    assert_eq!(scene.answer(number)["error"]["message"], "it left");
    scene.asks("session/load", json!({ "sessionId": "ses_1" }));
    assert!(matches!(scene.todo.last(), Some(Do::Start(_))), "the next one tries again");
}

/// OpenCode sums up when less than the buffer is left, so the limit takes a window that only a server can say.
#[test]
fn the_limit_of_a_conversation_is_that_of_its_server() {
    let start = |buffer| Do::Start(Start { buffer, ..Start::default() });
    // The model may read 800 tokens, and not 600.
    let mut scene = Scene::new(Some(500), &[("/work", 600)]);
    scene.asks("session/new", json!({ "cwd": "/work" }));
    assert_eq!(scene.todo.remove(0), start(Some(100)));
    scene.does(|bridge, steps| bridge.started(Ok(()), steps));
    scene.opens();
    scene.todo.clear();
    scene.prompts("one");
    assert_eq!(scene.todo, [start(Some(300))], "no word goes before the server has the limit");
    scene.todo.clear();
    scene.does(|bridge, steps| bridge.started(Ok(()), steps));
    scene.call(&format!("{OWN}/prompt"));

    // One at the window is none, and what is known of the conversation comes before what is of its folder.
    for (limit, buffer) in [(Some(800), None), (Some(700), Some(100)), (None, None)] {
        let mut scene = Scene::new(limit, &[("/work", 600), ("ses_1", 800)]);
        scene.asks("session/load", json!({ "sessionId": "ses_1" }));
        assert_eq!(scene.todo, [start(buffer)]);
    }
}

/// The person may stop some words and write others before the server is there with the limit.
#[test]
fn words_wait_for_a_server_that_starts_again() {
    let mut scene = Scene::new(Some(500), &[("/work", 600)]);
    scene.asks("session/new", json!({ "cwd": "/work" }));
    scene.does(|bridge, steps| bridge.started(Ok(()), steps));
    scene.opens();
    scene.todo.clear();
    let number = scene.prompts("one");
    assert!(matches!(scene.todo.remove(0), Do::Start(_)));
    scene.stops();
    assert_eq!(scene.answer(number)["result"]["stopReason"], "cancelled");
    scene.prompts("two");
    assert_eq!(scene.todo, [], "nothing takes a call yet");
    scene.does(|bridge, steps| bridge.started(Ok(()), steps));
    assert_eq!(scene.call(&format!("{OWN}/prompt")).body.unwrap()["text"], "two");
}
