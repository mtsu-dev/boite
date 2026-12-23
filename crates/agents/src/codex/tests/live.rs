//! What changes while Codex works, and what it says beside the work.

use super::*;
use api::accounts::Window;

fn listed(id: &str, kinds: Value) -> Value {
    json!({ "id": id, "displayName": id, "inputModalities": kinds })
}

#[test]
fn a_running_turn_changes_its_effort_and_speed() {
    let from = Session { effort: Some("low".into()), speed: Some("fast".into()), ..Session::default() };
    let high = Session { effort: Some("high".into()), ..from.clone() };
    let slow = Session { speed: None, ..high.clone() };
    let retune = |talk: &mut Talk, from: &Session, to: &Session| {
        let mut out = Out::default();
        talk.0.retune(from, to, &mut out);
        said(out)
    };
    let done = vec![Event::Effort(Some("high".into())), Event::Speed(None)];

    // Codex has not heard of the turn: it starts with them.
    let mut talk = Talk(Codex::open(&from, &mut Out::default()));
    talk.tell(prompt("go"));
    assert_eq!(retune(&mut talk, &from, &slow), (done.clone(), vec![]));

    // The turn has no name yet: both wait for it, in one request.
    let mut talk = Talk::open(from.clone());
    talk.tell(prompt("go"));
    assert_eq!(retune(&mut talk, &from, &high), (vec![], vec![]));
    assert_eq!(retune(&mut talk, &high, &slow), (vec![], vec![]));
    let (_, asked) = talk.hear([notice("turn/started", json!({ "turn": { "id": "u" } }))]);
    let told = json!({ "threadId": "t", "turnId": "u", "effort": "high", "serviceTier": null });
    assert_eq!((&asked[0]["method"], &asked[0]["params"]), (&json!("turn/settings/update"), &told));
    let applied = json!({ "id": asked[0]["id"], "result": { "status": "applied" } });
    assert_eq!(talk.hear([applied]).0, done);

    // A Codex that cannot is asked once.
    let (_, asked) = retune(&mut talk, &slow, &from);
    assert_eq!(talk.hear([refusal(&asked[0]["id"], "unknown method")]).0, []);
    assert_eq!(retune(&mut talk, &from, &high), (vec![], vec![]));
}

#[test]
fn the_mode_of_a_turn_is_settled_as_it_begins() {
    let mut talk = Talk(Codex::open(&Session::default(), &mut Out::default()));
    talk.tell(prompt("go"));
    assert!(talk.0.allow(PermissionMode::Yolo, &mut Out::default()), "it has not begun");
    let (_, sent) = talk.hear([answer(1, json!({})), answer(2, json!({ "config": {} }))]);
    let start = sent.iter().find(|sent| sent["method"] == "thread/start").unwrap_or_else(|| panic!("{sent:?}"));
    assert_eq!(start["params"]["approvalPolicy"], "never");
    talk.hear([answer(5, json!({ "thread": { "id": "t" } })), answer(6, json!({ "thread": { "id": "t" } }))]);
    assert!(!talk.0.allow(PermissionMode::Plan, &mut Out::default()));
}

#[test]
fn models_come_in_pages_and_some_listen() {
    let mut talk = Talk(Codex::open(&Session::default(), &mut Out::default()));
    talk.hear([answer(1, json!({}))]);
    let page = json!({ "data": [listed("ear", json!(["text", "audio"]))], "nextCursor": "more" });
    let (events, asked) = talk.hear([answer(3, page)]);
    assert_eq!((events.len(), &asked[0]["params"]["cursor"]), (0, &json!("more")));
    let last = json!({ "id": asked[0]["id"], "result": { "data": [listed("deaf", json!(["text"]))] } });
    let (events, _) = talk.hear([last]);
    let [Event::Models(models)] = &events[..] else { panic!("{events:?}") };
    let shown: Vec<_> = models.iter().map(|model| (&*model.id, &*model.media)).collect();
    assert_eq!(shown, [("ear", &["audio".to_string()][..]), ("deaf", &[])]);

    let sound = |name: &str| crate::Attachment::File {
        mime_type: "audio/mpeg".into(),
        path: format!("/f/{name}"),
        name: Some(name.into()),
        bytes: 3,
    };
    let sent = |talk: &mut Talk, model: &str| {
        talk.0.session.model = Some(model.into());
        let (attachments, text) = (vec![sound("a.mp3"), sound("b.mid")], "What was said before:\n".into());
        let prompt = Prompt { text, attachments, wordless: true, ..Prompt::default() };
        let (_, sent) = talk.tell(Command::Prompt(prompt));
        talk.hear([notice("turn/started", json!({ "turn": { "id": "u" } })), over("completed", Value::Null)]);
        let [Value::Object(told), files @ ..] = &sent[0]["params"]["input"].as_array().unwrap()[..] else { panic!() };
        let is_request =
            told["text"].as_str().unwrap().contains("before:\nThe user's message is the attached voice note");
        assert_eq!(is_request, model == "ear");
        files.to_vec()
    };
    talk.hear([answer(2, json!({ "config": {} })), answer(4, json!({ "data": [] }))]);
    talk.hear([answer(6, json!({ "thread": { "id": "t" } })), answer(7, json!({ "thread": { "id": "t" } }))]);
    assert_eq!(sent(&mut talk, "ear"), [json!({ "type": "localAudio", "path": "/f/a.mp3" })]);
    assert_eq!(sent(&mut talk, "deaf"), [Value::Null; 0]);
}

#[test]
fn only_what_is_faster_is_a_speed_to_choose() {
    let mut talk = Talk(Codex::open(&Session::default(), &mut Out::default()));
    talk.hear([answer(1, json!({}))]);
    let row = |id: &str, tiers: Value| json!({ "id": id, "serviceTiers": tiers, "additionalSpeedTiers": ["fast"] });
    let rows = [
        row("new", json!([{ "id": "default" }, { "id": "fast" }, { "id": "priority", "name": "Fast" }])),
        row("old", json!([{ "id": "default" }])),
        json!({ "id": "slow", "serviceTiers": [{ "id": "standard" }] }),
    ];
    let (events, _) = talk.hear([answer(3, json!({ "data": rows }))]);
    let [Event::Models(models)] = &events[..] else { panic!("{events:?}") };
    let speeds = |at: usize| models[at].speeds.iter().map(|speed| (&*speed.id, &*speed.label)).collect::<Vec<_>>();
    assert_eq!((speeds(0), speeds(1), speeds(2)), (vec![("priority", "Fast")], vec![("fast", "Fast")], vec![]));
}

#[test]
fn a_question_it_does_not_wait_for_is_a_card() {
    let mut talk = Talk::running(Session::default());
    let item = json!({ "type": "agentMessage", "id": "q", "delivery": "async", "text": "Which?",
        "questions": [{ "title": " Which one? ", "options": ["Red", "Blue"] }, { "title": " " }] });
    let item = |method: &str| notice(method, json!({ "threadId": "t", "turnId": "u", "item": item }));
    let delta = notice("item/agentMessage/delta", json!({ "itemId": "q", "delta": "Which?" }));
    let (events, _) = talk.hear([item("item/started"), delta, item("item/completed")]);
    let [Event::Question { text, options }] = &events[..] else { panic!("{events:?}") };
    let labels = options.iter().map(|option| &*option.label).collect::<Vec<_>>();
    assert_eq!((&**text, labels), ("Which one?", vec!["Red", "Blue"]));
}

#[test]
fn what_the_person_might_say_next_is_asked_after_a_turn() {
    let after = |session: Session, status: &str| {
        let mut talk = Talk::running(session);
        let (_, asked) = talk.hear([over(status, Value::Null)]);
        (talk, asked)
    };
    let wants = || Session { suggests: true, ..Session::default() };
    assert_eq!(after(Session::default(), "completed").1, [Value::Null; 0]);
    assert_eq!(after(wants(), "interrupted").1, [Value::Null; 0]);
    let (mut talk, asked) = after(wants(), "completed");
    let about = json!({ "threadId": "t", "sourceTurnId": "u" });
    assert_eq!((&asked[0]["method"], &asked[0]["params"]), (&json!("thread/prediction/request"), &about));
    let told = |turn: &str, text: &str| {
        let result = json!({ "type": "completed", "text": text });
        notice("thread/prediction/updated", json!({ "threadId": "t", "sourceTurnId": turn, "result": result }))
    };
    assert_eq!(talk.hear([told("other", "Run it.")]).0, []);
    assert_eq!(talk.hear([told("u", "Run it."), told("u", "Run it.")]).0, [Event::Suggestion("Run it.".into())]);

    // A Codex that cannot is asked once.
    let (mut talk, asked) = after(wants(), "completed");
    talk.hear([refusal(&asked[0]["id"], "unknown method")]);
    talk.tell(prompt("again"));
    let next = [notice("turn/started", json!({ "turn": { "id": "u" } })), over("completed", Value::Null)];
    assert_eq!(talk.hear(next).1, [Value::Null; 0]);
}

#[test]
fn a_model_waits_for_its_own_limit() {
    let spent = |id: &str, resets: u64| {
        let window = json!({ "usedPercent": 100, "resetsAt": resets });
        notice("account/rateLimits/updated", json!({ "rateLimits": { "limitId": id, "primary": window } }))
    };
    let waits = |model: Option<&str>| {
        let mut talk = Talk::running(Session { model: model.map(String::from), ..Session::default() });
        let (events, _) = talk.hear([spent("codex", 9), spent("codex_bengalfox", 99)]);
        let [Event::Limits(plan)] = &events[..] else { panic!("only the plan's are shown: {events:?}") };
        assert_eq!(plan.windows.iter().map(|window: &Window| window.resets_at.unwrap().0).collect::<Vec<_>>(), [9000]);
        failure(&talk.hear([over("failed", json!({ "codexErrorInfo": "usageLimitExceeded" }))]).0[0])
    };
    assert_eq!(waits(Some("gpt-6-codex")), Failure::Limit { resets_at: Some(9000) });
    assert_eq!(waits(Some("gpt-6-codex-spark")), Failure::Limit { resets_at: Some(99_000) });
    assert_eq!(waits(None), Failure::Limit { resets_at: Some(99_000) }, "it is not known which answers");
}

#[test]
fn codex_is_told_the_time() {
    let mut talk = Talk::running(Session::default());
    let (_, said) = talk.hear([json!({ "id": 9, "method": "currentTime/read", "params": {} })]);
    let time = said[0]["result"]["currentTimeAt"].as_i64().unwrap();
    assert!((api::Time::now().0 / 1000 - time).abs() < 60, "{said:?}");
}
