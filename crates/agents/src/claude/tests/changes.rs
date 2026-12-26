//! What it takes on the way, and what it does not.

use super::*;

fn on(effort: &str, speed: Option<&str>, permission_mode: PermissionMode) -> Session {
    Session { effort: Some(effort.into()), speed: speed.map(Into::into), permission_mode, ..Session::default() }
}

/// What it is asked, and by which names.
fn asked(sent: &[Value]) -> (Vec<Value>, Vec<String>) {
    let name = |sent: &Value| sent["request_id"].as_str().unwrap().into();
    (sent.iter().map(|sent| sent["request"].clone()).collect(), sent.iter().map(name).collect())
}

fn takes(id: &str) -> Value {
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id } })
}

fn refuses(id: &str) -> Value {
    let response = json!({ "subtype": "error", "request_id": id, "error": "not that" });
    json!({ "type": "control_response", "response": response })
}

/// One that works on a prompt, and says so.
fn at_work(session: &Session) -> Talk {
    let mut talk = Talk::new(session);
    let prompt = talk.prompt("one");
    talk.reads([init(), state(&prompt, "started")]);
    talk
}

#[test]
fn a_turn_is_on_what_it_said_that_it_took() {
    let low = on("low", None, PermissionMode::Default);
    let wanted = on("high", Some("fast"), PermissionMode::BypassPermissions);
    let mut talk = at_work(&low);
    let (now, sent) = talk.does(|codec, out| {
        codec.retune(&low, &wanted, out);
        assert!(codec.allow(wanted.permission_mode, out) && codec.considers());
        assert!(codec.allow(wanted.permission_mode, out), "it is asked once");
    });
    assert_eq!(now, [], "it has not said so yet");
    let (asked, ids) = asked(&sent);
    let mode = json!({ "subtype": "set_permission_mode", "mode": "bypassPermissions" });
    assert_eq!(asked, [mode], "how hard and how fast it works is for the next turn");
    assert_eq!(talk.reads([takes(&ids[0])]), [Event::Mode(Some(PermissionMode::BypassPermissions))]);
    assert!(!talk.0.considers() && talk.0.unanswered().is_none());

    // It can only be slower on the way.
    let (_, sent) = talk.does(|codec, out| codec.retune(&wanted, &Session { speed: None, ..wanted.clone() }, out));
    assert_eq!(talk.reads([takes(sent[0]["request_id"].as_str().unwrap())]), [Event::Speed(None)]);
}

#[test]
fn what_it_refuses_in_a_turn_is_not_what_the_turn_is_on() {
    let fast = on("low", Some("fast"), PermissionMode::Default);
    let mut talk = at_work(&fast);
    let slow = Session { speed: None, ..fast.clone() };
    let (_, sent) = talk.does(|codec, out| codec.retune(&fast, &slow, out));
    assert_eq!(talk.reads([refuses(&asked(&sent).1[0])]), []);
    assert_eq!((talk.0.is_fit(), talk.0.is_spent()), (Some(true), false), "it is asked again before the next one");

    let mode = |talk: &mut Talk, mode| {
        let (_, sent) = talk.does(|codec, out| assert!(codec.allow(mode, out)));
        asked(&sent).1.remove(0)
    };
    // Its person thought better of the first one.
    let edits = mode(&mut talk, PermissionMode::AcceptEdits);
    let plan = mode(&mut talk, PermissionMode::Plan);
    assert_eq!(talk.reads([refuses(&edits), takes(&plan)]), [Event::Mode(Some(PermissionMode::Plan))]);
    let edits = mode(&mut talk, PermissionMode::AcceptEdits);
    assert_eq!(talk.reads([refuses(&edits)]), [Event::Mode(None)]);
    assert!(talk.0.is_spent(), "another process has the turn");
}

#[test]
fn a_mode_that_it_says_nothing_of_is_waited_for_three_seconds() {
    let mut talk = at_work(&Session::default());
    talk.does(|codec, out| assert!(codec.allow(PermissionMode::Plan, out)));
    let waited = ("Claude Code did not change to plan".into(), Duration::from_secs(3));
    assert_eq!(talk.0.unanswered(), Some(waited));
    let (events, _) = talk.does(|codec, out| assert!(codec.late(out), "the turn goes on elsewhere"));
    assert_eq!((events, talk.0.unanswered(), talk.0.is_spent()), (vec![Event::Mode(None)], None, true));

    // The turn is over before the answer.
    let mut talk = at_work(&Session::default());
    talk.does(|codec, out| assert!(codec.allow(PermissionMode::Plan, out)));
    talk.reads([result(json!({}))]);
    assert!(talk.0.is_spent());

    // While it starts, that is what it is waited for.
    let mut talk = Talk::new(&Session::default());
    talk.prompt("one");
    talk.does(|codec, out| assert!(codec.allow(PermissionMode::Plan, out)));
    assert_eq!(talk.0.unanswered(), Some(("Claude Code did not start".into(), BEGINS)));
    talk.does(|codec, out| assert!(!codec.late(out)));
}

#[test]
fn a_prompt_waits_for_what_it_is_asked_between_two_turns() {
    let from = on("low", None, PermissionMode::Default);
    let to = Session { model: Some("claude-opus-5-6".into()), ..on("high", None, PermissionMode::Plan) };
    let moved = || {
        let mut talk = Talk::new(&from);
        let (_, sent) = talk.does(|codec, out| assert!(codec.adapt(&from, &to, out)));
        assert_eq!(talk.0.is_fit(), None);
        (talk, asked(&sent).1)
    };
    let (mut talk, ids) = moved();
    assert_eq!((ids.len(), talk.reads(ids.iter().map(|id| takes(id)))), (3, vec![]));
    assert_eq!((talk.0.is_fit(), talk.0.is_spent()), (Some(true), false));
    for refused in 0..3 {
        let (mut talk, ids) = moved();
        let why = "claude: the warm session refused the new setup (not that); starting a new one";
        assert_eq!(talk.reads([refuses(&ids[refused])]), [Event::Warning(why.into())]);
        assert_eq!((talk.0.is_fit(), talk.0.is_spent()), (Some(false), true));
    }
}

#[test]
fn a_mode_that_it_went_to_by_itself_ends_with_the_turn() {
    let mut talk = at_work(&Session::default());
    talk.reads([json!({ "type": "system", "subtype": "status", "permissionMode": "plan" }), result(json!({}))]);
    let next = |talk: &mut Talk| talk.command(Command::Prompt(Prompt::default()));
    let (sent, ids) = asked(&next(&mut talk)[..1]);
    assert_eq!(sent, [json!({ "subtype": "set_permission_mode", "mode": "default" })]);
    talk.reads([takes(&ids[0]), init(), result(json!({}))]);
    assert_eq!(next(&mut talk).len(), 1, "nothing but the prompt");
}

#[test]
fn what_an_older_core_saved_is_read() {
    let mut talk = at_work(&on("low", None, PermissionMode::Default));
    let mut saved: Value = serde_json::from_str(talk.0.save().get()).unwrap();
    saved["changes"] = json!({ "b9": { "Effort": "high" } });
    talk.0 = Protocol::Claude.resume(&serde_json::value::to_raw_value(&saved).unwrap()).unwrap();
    assert_eq!(talk.reads([takes("b9")]), []);
}
