use super::*;

struct Talk(Broker);

impl Talk {
    /// Up to a broker that takes calls, on the conversation `t`.
    fn open() -> Self {
        let client = Client { path: "/client".into(), cwd: "/work".into(), home: "/home".into() };
        let mut out = Out::default();
        let mut talk = Self(Broker::open(client, "boite_desktop", "3", &mut out));
        assert_eq!(asked(&out)[0]["method"], "initialize");
        let (_, told) = talk.hears(json!({ "id": 1, "result": {} }));
        assert_eq!((&told[0]["method"], &told[1]["method"]), (&json!("initialized"), &json!("thread/start")));
        assert_eq!(
            (&told[1]["params"]["ephemeral"], &told[1]["params"]["approvalPolicy"]),
            (&json!(true), &json!("never"))
        );
        let (said, _) = talk.hears(json!({ "id": 2, "result": { "thread": { "id": "t" } } }));
        assert_eq!(said, [Said::Ready]);
        talk
    }

    fn hears(&mut self, line: Value) -> (Vec<Said>, Vec<Value>) {
        let mut out = Out::default();
        (self.0.hear(&line.to_string(), &mut out), asked(&out))
    }

    fn call(&mut self, tool: &str) -> (Result<(), String>, Vec<Value>) {
        let mut out = Out::default();
        (self.0.call(tool, json!({ "app": "TextEdit" }), &mut out), asked(&out))
    }

    fn rest(&mut self) -> Vec<Value> {
        let mut out = Out::default();
        self.0.rest(&mut out);
        asked(&out)
    }
}

fn asked(out: &Out) -> Vec<Value> {
    out.stdin.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn done(id: u64, words: &str) -> Value {
    json!({ "id": id, "result": { "content": [{ "type": "text", "text": words }] } })
}

fn ended(id: u64, code: i32) -> Value {
    json!({ "id": id, "result": { "exitCode": code } })
}

fn words_of(said: &[Said]) -> String {
    let [Said::Answer(Ok(answer))] = said else { panic!("{said:?}") };
    answer.read(|_| None).0
}

#[test]
fn a_tool_is_called_and_the_screen_given_back() {
    let mut talk = Talk::open();
    assert!(talk.rest().is_empty(), "nothing is on the screen yet");
    let (_, told) = talk.call("list_apps");
    let params = &told[0]["params"];
    assert_eq!(
        (&params["server"], &params["tool"], &params["threadId"]),
        (&json!("computer-use"), &json!("list_apps"), &json!("t"))
    );
    let turn = params["_meta"]["x-codex-turn-metadata"]["turn_id"].clone();
    assert_eq!(talk.call("list_apps").0, Err(BUSY.into()));
    assert!(talk.rest().is_empty(), "a tool still runs");
    assert_eq!(words_of(&talk.hears(done(3, "TextEdit")).0), "TextEdit");

    let told = talk.rest();
    let params = &told[0]["params"];
    assert_eq!((&params["command"][0], &params["command"][1]), (&json!("/client"), &json!("turn-ended")));
    assert_eq!(params["env"], json!({ "CODEX_HOME": "/home" }));
    assert!(params["command"][2].as_str().unwrap().contains(turn.as_str().unwrap()));
    assert_eq!(talk.0.patience(), Some(REST));
    // A call made meanwhile waits for the end of the turn, and is of the next one.
    assert_eq!(talk.call("list_apps"), (Ok(()), vec![]));
    let (said, told) = talk.hears(ended(4, 0));
    assert_eq!(said, [Said::Rested]);
    assert_ne!(told[0]["params"]["_meta"]["x-codex-turn-metadata"]["turn_id"], turn);
}

#[test]
fn an_app_waits_for_a_person() {
    let mut talk = Talk::open();
    let ask = |id: u64| {
        json!({ "id": format!("ask-{id}"), "method": "mcpServer/elicitation/request", "params": {
            "message": "Allow?", "requestedSchema": { "properties": { "persist": { "enum": ["always", "session"] } } },
            "_meta": { "tool_title": "TextEdit", "tool_params": { "app": "TextEdit" } } } })
    };
    let (_, told) = talk.hears(ask(0));
    assert_eq!(told[0]["result"], json!({ "action": "decline" }), "nobody called it");
    talk.call("click").0.unwrap();
    let wish = Wish { message: "Allow?".into(), title: Some("TextEdit".into()), params: json!({ "app": "TextEdit" }) };
    assert_eq!(talk.hears(ask(3)).0, [Said::Asks(wish)]);
    let mut out = Out::default();
    talk.0.allow(Ok(()), &mut out);
    let yes = json!({ "action": "accept", "content": { "persist": "session" } });
    assert_eq!((&asked(&out)[0]["id"], &asked(&out)[0]["result"]), (&json!("ask-3"), &yes));
    assert_eq!(words_of(&talk.hears(done(3, "clicked")).0), "clicked");

    talk.call("click").0.unwrap();
    talk.hears(ask(4));
    let mut out = Out::default();
    talk.0.allow(Err("the owner declined the approval card".into()), &mut out);
    assert_eq!(asked(&out)[0]["result"], json!({ "action": "decline" }));
    // Whatever the tool makes of it, the reason is the person's.
    let (said, _) = talk.hears(done(4, "not approved"));
    assert_eq!(said, [Said::Answer(Err("the owner declined the approval card".into()))]);
    assert_eq!(
        shortest(&json!({ "properties": { "persist": { "enum": ["always", "once"] } } })),
        json!({ "persist": "once" })
    );
    assert_eq!(shortest(&Value::Null), json!({}));
}

#[test]
fn a_turn_that_does_not_end_is_ended_once_more_before_anything_else() {
    for second in [0, 1] {
        let mut talk = Talk::open();
        let (_, first) = talk.call("list_apps");
        talk.hears(done(3, ""));
        let rest = talk.rest();
        assert_eq!(talk.hears(ended(4, 1)), (vec![], vec![]));
        let (_, again) = talk.call("list_apps");
        assert_eq!((again.len(), &again[0]["params"]), (1, &rest[0]["params"]));
        let (said, told) = talk.hears(ended(5, second));
        if second == 0 {
            assert_eq!((said, told.len()), (vec![Said::Rested], 1));
            assert_ne!(told[0]["params"], first[0]["params"]);
        } else {
            let why = "command/exec failed to end the previous turn: turn-ended did not exit successfully";
            assert_eq!(said, [Said::Answer(Err(why.into())), Said::Over(why.into())]);
            assert_eq!(talk.call("list_apps").0, Err(why.into()));
        }
    }
}

#[test]
fn a_model_that_starts_or_a_process_that_ends_is_the_end_of_it() {
    let mut talk = Talk::open();
    talk.call("press_key").0.unwrap();
    let (said, _) = talk.hears(json!({ "method": "turn/started", "params": {} }));
    let why = "the app-server started model-turn activity (turn/started), which Boite never asks for";
    assert_eq!(said, [Said::Answer(Err(why.into())), Said::Over(why.into())]);
    assert_eq!(talk.0.gone(Some(1), ""), [], "it is told once");

    let mut talk = Talk::open();
    let (_, told) = talk.hears(json!({ "id": "x", "method": "fs/read", "params": {} }));
    assert_eq!(told[0]["error"]["code"], UNSUPPORTED);
    let why = "the app-server exited (code 1): it reported an authentication failure";
    assert_eq!(talk.0.gone(Some(1), "Bearer refused"), [Said::Over(why.into())]);

    let client = Client { path: String::new(), cwd: String::new(), home: String::new() };
    let mut new = Broker::open(client, "boite_desktop", "3", &mut Out::default());
    let said = new.late(Duration::from_secs(15), &mut Out::default());
    let why = "the Codex Computer Use broker did not start: the app-server did not answer initialize within 15 s";
    assert_eq!(said, [Said::Over(why.into())]);
}

#[test]
fn the_app_server_has_no_model_no_shell_and_one_server() {
    let client = Client { path: r"C:\Apps\Client".into(), cwd: "/tmp/work".into(), home: "/home".into() };
    let config = config(&client, "/Apps/codex");
    for line in [
        r#"model_provider="direct_disabled""#,
        r#"web_search="disabled""#,
        "features.shell_tool=false",
        "features.unified_exec=false",
        "features.hooks=false",
        "features.plugins=false",
        r#"mcp_servers={"computer-use" = { command = "C:\\Apps\\Client", args = ["mcp"], cwd = "/tmp/work", enabled = true, startup_timeout_sec = 30, tool_timeout_sec = 900, env = { CODEX_CLI_PATH = "/Apps/codex" } }}"#,
    ] {
        assert!(config.lines().any(|known| known == line), "{line} is not in\n{config}");
    }
    let env = environment("/codex", "/temp", |name| (name == "LANG").then(|| "fr".into()));
    assert!(env.contains(&("LANG".into(), "fr".into())) && env.contains(&("HOME".into(), "/temp".into())));
    assert!(!env.iter().any(|(name, _)| name == "USER"));
}
