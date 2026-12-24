//! How a conversation opens: what waits for it, which one it is, what it goes without.

use super::{
    super::opening::{ENDS, LISTS, READS},
    *,
};
use std::collections::BTreeMap;

impl Talk {
    /// The settings that a conversation opens with, where the person has the servers `own` and, turned off, `was`.
    fn settings(session: &Session, agent: &str) -> Value {
        let mut talk = Self(Codex::open(session, &mut Out::default()));
        talk.hear([answer(1, json!({ "userAgent": agent }))]);
        let person = json!({ "config": { "mcp_servers": { "own": {}, "was": { "enabled": false } } } });
        talk.hear([answer(2, person)]).1[0]["params"]["config"].clone()
    }
}

#[test]
fn what_comes_too_early_waits() {
    let mut talk = Talk(Codex::open(&Session { cwd: "/p".into(), ..Session::default() }, &mut Out::default()));
    assert_eq!(talk.tell(prompt(" /hello you")), (vec![], vec![]));
    let (_, asked) = talk.hear([answer(1, json!({}))]);
    let methods = asked.iter().map(|asked| asked["method"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(methods, ["initialized", "config/read", "model/list", "skills/list", "hooks/list"]);
    let (_, asked) = talk.hear([answer(2, json!({ "config": {} }))]);
    assert_eq!(
        (&asked[0]["method"], &asked[0]["params"]["sandbox"]),
        (&json!("thread/start"), &json!("workspace-write"))
    );
    let (events, asked) = talk.hear([answer(6, json!({ "thread": { "id": "t" } }))]);
    assert_eq!(events, [Event::Session { id: "t".into(), resume_at: None }]);
    assert!(asked.is_empty(), "it may name a skill");
    let skill = |name: &str, enabled: bool| json!({ "name": name, "enabled": enabled, "description": "Says it.", "path": "/h.md" });
    let listed = [skill("hello", true), skill("hello", true), skill("off", false), skill("two words", true)];
    let skills = json!({ "data": [{ "skills": listed }] });
    let (events, asked) = talk.hear([answer(4, skills)]);
    let menu = api::threads::Command { name: "hello".into(), description: Some("Says it.".into()), hint: None };
    assert_eq!(events, [Event::Commands(vec![menu])]);
    let [said, named] = &asked[0]["params"]["input"].as_array().unwrap()[..] else { panic!("{asked:?}") };
    assert_eq!(
        (&said["text"], named),
        (&json!(" $hello you"), &json!({ "type": "skill", "name": "hello", "path": "/h.md" }))
    );
    // Stopped before the turn has a name.
    assert_eq!(talk.tell(Command::Interrupt), (vec![], vec![]));
    let (_, asked) = talk.hear([answer(7, json!({ "turn": { "id": "u" } }))]);
    assert_eq!((&asked[0]["method"], &asked[0]["params"]["turnId"]), (&json!("turn/interrupt"), &json!("u")));
    let end = [over("interrupted", Value::Null), over("interrupted", Value::Null)];
    assert_eq!(talk.hear(end).0, [Event::Done(Outcome::Stopped)], "once");
}

#[test]
fn its_models_are_listed_without_a_conversation() {
    let look = || {
        let session = Session { look: true, private: true, ..Session::default() };
        let mut talk = Talk(Codex::open(&session, &mut Out::default()));
        let (_, asked) = talk.hear([answer(1, json!({}))]);
        let methods = asked.iter().map(|asked| asked["method"].as_str().unwrap()).collect::<Vec<_>>();
        assert_eq!(methods, ["initialized", "model/list"]);
        talk
    };
    let (events, asked) = look().hear([answer(2, json!({ "data": [{ "id": "one", "displayName": "One" }] }))]);
    let [Event::Models(models)] = &events[..] else { panic!("{events:?}") };
    assert_eq!((models.len(), &*models[0].name, asked), (1, "One", vec![]));
    assert_eq!(look().hear([answer(2, json!({ "data": [] }))]).0, [Event::Models(vec![])], "it has none to list");
    let (events, _) = look().hear([refusal(&json!(2), "sign in first")]);
    let [Event::Done(Outcome::Failed { message, .. })] = &events[..] else { panic!("{events:?}") };
    assert_eq!(message, "sign in first");
}

#[test]
fn a_prompt_waits_for_the_last_list_of_skills() {
    let list = |name: &str| {
        let path = format!("/{name}.md");
        json!({ "data": [{ "skills": [{ "name": name, "enabled": true, "path": path }] }] })
    };
    let mut talk = Talk::open(Session::default());
    let changed = || notice("skills/changed", json!({}));
    let (_, asked) = talk.hear([changed(), changed()]);
    let [older, newer] = &asked[..] else { panic!("{asked:?}") };
    assert_eq!(talk.tell(prompt("/new go")), (vec![], vec![]));
    let answer = |to: &Value, name: &str| json!({ "id": to["id"], "result": list(name) });
    let (events, asked) = talk.hear([answer(newer, "new"), answer(older, "old")]);
    let names = |event: &Event| match event {
        Event::Commands(menu) => menu.iter().map(|command| command.name.clone()).collect::<Vec<_>>(),
        event => panic!("{event:?}"),
    };
    assert_eq!(events.iter().map(names).collect::<Vec<_>>(), [["new"]]);
    let named = json!({ "type": "skill", "name": "new", "path": "/new.md" });
    assert_eq!(asked[0]["params"]["input"][1], named);
    talk.hear([notice("turn/started", json!({ "turn": { "id": "u" } })), over("completed", Value::Null)]);
    let (_, asked) = talk.hear([changed()]);
    talk.tell(prompt("/new again"));
    let (events, asked) = talk.hear([refusal(&asked[0]["id"], "not now")]);
    assert_eq!((events, &asked[0]["params"]["input"][1]), (vec![], &named), "it could not read them again");
}

#[test]
fn a_prompt_goes_without_a_list_of_skills_that_never_comes() {
    let mut talk = Talk::open(Session::default());
    talk.hear([notice("skills/changed", json!({}))]);
    assert!(talk.0.unanswered().is_none(), "no prompt waits for it");
    assert_eq!(talk.tell(prompt("/new go")), (vec![], vec![]));
    assert_eq!(talk.0.unanswered().map(|(_, limit)| limit), Some(LISTS));
    let mut out = Out::default();
    assert!(talk.0.late(&mut out) && talk.0.unanswered().is_none());
    let (_, asked) = said(out);
    assert_eq!(
        (&asked[0]["method"], &asked[0]["params"]["input"][0]["text"]),
        (&json!("turn/start"), &json!("/new go"))
    );
}

#[test]
fn a_conversation_codex_put_away_is_found_again() {
    let open = |fault: &str| {
        let session = Session { resume: Some("t".into()), ..Session::default() };
        let mut talk = Talk(Codex::open(&session, &mut Out::default()));
        talk.tell(prompt("go"));
        talk.hear([answer(1, json!({}))]);
        let (_, asked) = talk.hear([answer(2, Value::Null)]);
        assert_eq!((&asked[0]["method"], &asked[0]["params"]["threadId"]), (&json!("thread/resume"), &json!("t")));
        let (events, asked) = talk.hear([refusal(&asked[0]["id"], fault)]);
        (talk, events, asked)
    };
    let (mut talk, events, asked) = open("session t is archived. Run `codex unarchive t` to unarchive it first.");
    assert_eq!((events.len(), &asked[0]["method"]), (0, &json!("thread/unarchive")));
    let (_, asked) = talk.hear([json!({ "id": asked[0]["id"], "result": {} })]);
    assert_eq!(asked[0]["method"], "thread/resume");

    let (_, events, asked) = open("no rollout found for thread id t");
    assert_eq!((failure(&events[0]), asked.len()), (Failure::Lost, 0));

    let (mut talk, events, asked) = open("config is broken");
    assert_eq!((failure(&events[0]), asked.len()), (Failure::Other, 0));
    assert_eq!(talk.tell(prompt("again")).1[0]["method"], "thread/resume", "the next prompt tries again");
}

#[test]
fn a_conversation_goes_back_to_one_of_its_turns() {
    let session = Session { resume: Some("t".into()), resume_at: Some("u".into()), ..Session::default() };
    let mut talk = Talk(Codex::open(&session, &mut Out::default()));
    talk.hear([answer(1, json!({}))]);
    let (_, asked) = talk.hear([answer(2, Value::Null)]);
    let point = json!([asked[0]["method"], asked[0]["params"]["threadId"], asked[0]["params"]["lastTurnId"]]);
    assert_eq!(point, json!(["thread/fork", "t", "u"]));
    let copied = |asked: &[Value]| json!({ "id": asked[0]["id"], "result": { "thread": { "id": "copy" } } });
    let (events, asked) = talk.hear([copied(&asked)]);
    assert_eq!((events, &asked[0]["method"]), (vec![], &json!("thread/turns/list")));
    let (events, _) = talk.hear([json!({ "id": asked[0]["id"], "result": { "data": [{ "id": "u" }] } })]);
    assert_eq!(events, [Event::Session { id: "copy".into(), resume_at: None }]);

    // An older Codex copies what comes after it too, and another one does not know of this turn.
    let whole = |asked: &[Value]| json!({ "id": asked[0]["id"], "result": { "data": [{ "id": "later" }] } });
    let unknown = |asked: &[Value]| refusal(&asked[0]["id"], "unknown method");
    for says in [whole as fn(&[Value]) -> Value, unknown] {
        let mut talk = Talk(Codex::open(&session, &mut Out::default()));
        talk.tell(prompt("go"));
        talk.hear([answer(1, json!({}))]);
        let (_, asked) = talk.hear([answer(2, Value::Null)]);
        let (_, asked) = talk.hear([copied(&asked)]);
        let (events, asked) = talk.hear([says(&asked)]);
        assert_eq!((events.len(), failure(&events[0])), (1, Failure::Lost), "it is told again");
        let left = json!([asked[0]["method"], asked[0]["params"]["threadId"]]);
        assert_eq!(left, json!(["thread/archive", "copy"]));
    }
    let mut talk = Talk(Codex::open(&session, &mut Out::default()));
    talk.hear([answer(1, json!({}))]);
    let (_, asked) = talk.hear([answer(2, Value::Null)]);
    let (events, _) = talk.hear([refusal(&asked[0]["id"], "lastTurnId 'u' was not found")]);
    assert_eq!(failure(&events[0]), Failure::Lost);
}

#[test]
fn a_person_is_asked_and_no_agent_in_their_place() {
    let opened = |resume: Option<&str>, resume_at: Option<&str>| {
        let (resume, resume_at) = (resume.map(String::from), resume_at.map(String::from));
        let session = Session { resume, resume_at, ..Session::default() };
        let mut talk = Talk(Codex::open(&session, &mut Out::default()));
        talk.hear([answer(1, json!({}))]);
        let (_, asked) = talk.hear([answer(2, Value::Null)]);
        json!([asked[0]["method"], asked[0]["params"]["approvalPolicy"], asked[0]["params"]["approvalsReviewer"]])
    };
    assert_eq!(opened(None, None), json!(["thread/start", "on-request", "user"]));
    assert_eq!(opened(Some("t"), None), json!(["thread/resume", "on-request", "user"]));
    assert_eq!(opened(Some("t"), Some("u")), json!(["thread/fork", "on-request", "user"]));
}

#[test]
fn a_conversation_opens_with_the_settings_its_codex_takes() {
    let (plain, bare) = (Session::default(), Session { bare: true, ..Session::default() });
    for (agent, has_key) in [
        ("boite/0.144.6 (Linux)", false),
        ("boite/0.145.0 (Linux)", true),
        ("boite/0.0.0 (Linux)", true),
        ("boite/1.2.0 (Linux)", true),
        ("", true),
    ] {
        let config = Talk::settings(&plain, agent);
        assert_eq!((config["features.multi_agent"] == false, config["agents.enabled"] == false), (true, has_key));
        assert_eq!((&config["features.hooks"], &config["mcp_servers"]), (&Value::Null, &Value::Null), "the person's");
        assert_eq!(config["features.step_model_switching"], json!(true), "the effort of a turn that runs can change");
    }
    let mochi = Talk::settings(&Session { mochi: true, ..plain.clone() }, "boite/0.179.0 (Linux)");
    assert_eq!((&mochi["features.hooks"], &mochi["project_doc_max_bytes"]), (&json!(false), &json!(0)));
    let server = Server { name: "boite-managed-notes".into(), url: "http://127.0.0.1:9/mcp/notes".into(), edition: 1 };
    let served = Talk::settings(&Session { servers: vec![server.clone()], ..plain.clone() }, "boite/0.179.0 (Linux)");
    let entry = json!({ "url": server.url, "bearer_token_env_var": api::agent::env::TOKEN, "enabled": true });
    assert_eq!(served["mcp_servers"], json!({ server.name: entry }), "the token is in no setting");
    let config = Talk::settings(&bare, "boite/0.179.0 (Linux)");
    assert_eq!((&config["features.shell_tool"], &config["features.hooks"]), (&json!(false), &json!(false)));
    let off = json!({ "own": { "enabled": false } });
    assert_eq!((&config["mcp_servers"], &config["web_search"]), (&off, &json!("disabled")), "only what is on");
}

#[test]
fn a_conversation_goes_without_what_the_person_left_out() {
    let light = |part: &str| {
        let mode = json!({ "label": "x", "guides": true, "mcp": part != "mcp", "instructions": part != "instructions",
            "hooks": part != "hooks", "tools": if part == "tools" { json!([]) } else { Value::Null } });
        Session { context: Some(serde_json::from_value(mode).unwrap()), ..Session::default() }
    };
    let args = |session: &Session| launch(session).args.join(" ");
    assert_eq!(args(&light("hooks")), "");
    assert_eq!(args(&light("mcp")), settings::PLUGINS.join(" "));
    assert_eq!(args(&light("instructions")), settings::OWN_SKILLS.join(" "));
    // Codex applies every `--enable` after every `--config`.
    let own = ["--enable", "plugins", "--enable=apps", "--enable", "goals"].map(String::from).to_vec();
    let given = Session { args: own.clone(), ..light("mcp") };
    let all = [own.join(" "), settings::PLUGINS.join(" "), "--disable apps --disable plugins".into()].join(" ");
    assert_eq!(args(&given), all);

    let set = |session: Session| Talk::settings(&session, "boite/0.179.0 (Linux)");
    let off =
        [("hooks", "features.hooks"), ("instructions", "skills.include_instructions"), ("tools", "features.memories")];
    for (part, key) in off {
        assert_eq!(set(light(part))[key], json!(false), "{part}");
        assert_eq!(set(light("mcp"))[key], Value::Null, "{key} is only for its own part");
    }
    let server = |name: &str| Server { name: name.into(), url: "http://127.0.0.1:1/mcp".into(), edition: 1 };
    let ours = |name: &str| {
        let session = Session { servers: vec![server(name)], ..light("mcp") };
        set(session)["mcp_servers"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, on)| (name.clone(), on["enabled"] == true))
            .collect::<BTreeMap<_, _>>()
    };
    let on = |servers: [(&str, bool); 2]| BTreeMap::from(servers.map(|(name, on)| (name.to_string(), on)));
    assert_eq!(ours("boite"), on([("boite", true), ("own", false)]));
    assert_eq!(ours("own"), on([("own", false), ("own-2", true)]), "a name that is taken");
}

#[test]
fn a_conversation_is_summed_up_when_the_person_says() {
    let rules = |starts_at: Option<u8>| {
        Some(Compaction { tokens: Some(9000), background: starts_at.is_some(), starts_at, summary: None })
    };
    let set =
        |starts_at, agent: &str| Talk::settings(&Session { compaction: rules(starts_at), ..Session::default() }, agent);
    let percent = "features.async_compaction.model_async_compact_threshold_percent";
    let now = set(Some(80), "boite/0.179.0 (Linux)");
    assert_eq!((&now["model_auto_compact_token_limit"], &now[percent]), (&json!(9000), &json!(80)));
    assert_eq!(now["features.async_compaction.enabled"], json!(true));
    for older in [set(None, "boite/0.179.0 (Linux)"), set(Some(80), "boite/0.162.0 (Linux)")] {
        assert_eq!((&older["model_auto_compact_token_limit"], &older[percent]), (&json!(9000), &Value::Null));
    }
}

#[test]
fn a_hook_is_told_and_shown_when_it_ends_the_turn() {
    let mut talk = Talk::running(Session::default());
    let hook = |status: &str, event: &str| {
        let said = json!([{ "kind": "context", "text": "for the agent" }, { "kind": "stop", "text": " not now " }]);
        let run = json!({ "eventName": event, "sourcePath": "/h.json", "status": status, "entries": said });
        notice("hook/completed", json!({ "threadId": "t", "turnId": "u", "run": run }))
    };
    let ran = |outcome, event: &str, message: Option<&str>| {
        let message = message.map(String::from);
        Event::Hook(Ran { event: event.into(), name: "/h.json".into(), outcome, message })
    };
    let (events, _) = talk.hear([hook("running", "stop"), hook("completed", "stop"), hook("blocked", "preToolUse")]);
    let told = [ran(Came::Ok, "stop", None), ran(Came::Blocked, "preToolUse", Some("not now"))];
    assert_eq!(events, told, "a call that was refused shows it itself");
    let (events, _) = talk.hear([hook("blocked", "userPromptSubmit")]);
    let line = crate::hooks::ended("userPromptSubmit", Came::Blocked, "not now");
    assert_eq!(events, [line, ran(Came::Blocked, "userPromptSubmit", Some("not now"))]);

    let hook = |trust: &str, enabled: bool| json!({ "eventName": "stop", "sourcePath": "/h.json", "enabled": enabled, "trustStatus": trust });
    let hooks = [hook("trusted", true), hook("untrusted", false), hook("modified", true)];
    let (events, _) = talk.hear([answer(5, json!({ "data": [{ "hooks": hooks }] }))]);
    let [Event::Hook(skipped)] = &events[..] else { panic!("{events:?}") };
    assert_eq!((skipped.outcome, &*skipped.event), (Came::Skipped, "stop"));
    assert!(skipped.message.as_ref().unwrap().starts_with("changed since it was reviewed"), "{skipped:?}");
}

#[test]
fn a_conversation_opens_without_settings_that_never_come() {
    let mut talk = Talk(Codex::open(&Session::default(), &mut Out::default()));
    talk.tell(prompt("go"));
    assert!(talk.0.unanswered().is_none(), "it may take its time to start");
    talk.hear([answer(1, json!({}))]);
    assert_eq!(talk.0.unanswered(), Some(("Codex did not read its settings".into(), READS)));
    let mut out = Out::default();
    assert!(talk.0.late(&mut out) && talk.0.unanswered().is_none());
    let (_, asked) = said(out);
    let grace = &asked[0]["params"]["config"]["mcp_optional_startup_grace_ms"];
    assert!(asked[0]["method"] == "thread/start" && grace.is_u64(), "{asked:?}");
    // They come after all.
    assert_eq!(talk.hear([answer(2, json!({ "config": {} }))]), (vec![], vec![]));
    let (_, asked) = talk.hear([answer(4, json!({ "data": [] })), answer(6, json!({ "thread": { "id": "t" } }))]);
    assert_eq!(asked[0]["method"], "turn/start");
}

#[test]
fn a_codex_that_refuses_to_start_is_given_the_time_to_end() {
    let mut talk = Talk(Codex::open(&Session::default(), &mut Out::default()));
    talk.tell(prompt("go"));
    let (events, _) = talk.hear([refusal(&json!(1), "no state")]);
    assert_eq!((events, talk.0.unanswered()), (vec![], Some(("no state".into(), ENDS))));
    let mut out = Out::default();
    assert!(talk.0.late(&mut out) && talk.0.unanswered().is_none());
    let [Event::Done(Outcome::Failed { message, .. })] = &out.events[..] else { panic!("{:?}", out.events) };
    assert!(message.contains("no state") && talk.0.is_spent(), "another process has the next prompt: {message}");
}

#[test]
fn a_bare_question_is_not_asked_without_the_names_of_the_servers() {
    let bare = || Session { bare: true, ..Session::default() };
    let ask = || {
        let mut talk = Talk(Codex::open(&bare(), &mut Out::default()));
        talk.tell(prompt("a title?"));
        talk.hear([answer(1, json!({}))]);
        talk
    };
    let mut talk = ask();
    assert_eq!(talk.hear([refusal(&json!(2), "bad config")]), (vec![], vec![]));
    for mut talk in [talk, ask()] {
        let mut out = Out::default();
        assert!(talk.0.late(&mut out) && out.stdin.is_empty(), "their servers would start: {}", out.stdin);
        assert!(matches!(&out.events[..], [Event::Done(Outcome::Failed { .. })]), "{:?}", out.events);
    }
}
