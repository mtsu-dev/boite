//! How a conversation with Muse opens, and what it starts and tells by itself.

use super::*;

#[test]
fn its_models_are_listed_without_a_session() {
    let look = || {
        let session = Session { look: true, ..in_mode(PermissionMode::Plan) };
        let mut talk = Talk(Muse::open(&session, &mut Out::default()));
        let (_, asked) = talk.hear([answer(1, json!({ "schema": { "version": 1 } }))]);
        assert_eq!(methods(&asked), ["initialized", "model/list"]);
        (talk, asked)
    };
    let (events, asked) = look().0.hear([answer(2, json!({ "models": [{ "modelId": "muse-one" }] }))]);
    let [Event::Models(models)] = &events[..] else { panic!("{events:?}") };
    assert_eq!((models.len(), &*models[0].id, asked), (1, "muse-one", vec![]));
    let (mut talk, asked) = look();
    let (events, _) = talk.hear([refusal(&asked[1], "authenticationRequired")]);
    assert!(matches!(&events[..], [Event::Done(Outcome::Failed { .. })]), "{events:?}");
}

#[test]
fn a_change_that_muse_does_not_take_is_asked_again_for_the_next_turn() {
    let session = Session { model: Some("other".into()), ..in_mode(PermissionMode::Yolo) };
    let mut talk = Talk(Muse::open(&session, &mut Out::default()));
    talk.tell(prompt("go"));
    talk.hear([answer(1, json!({ "schema": { "version": 1 } }))]);
    let opened = json!({ "sessionId": "s", "modelId": "m", "approvalMode": { "mode": "promptUnmatched" } });
    let mut asked = talk.hear([answer(2, json!({ "session": opened }))]).1.split_off(1);
    for _ in 0..2 {
        assert_eq!(methods(&asked), ["session/setApprovalMode"]);
        let kept = json!({ "id": asked[0]["id"], "result": { "effectiveMode": { "mode": "onRequest" } } });
        asked = talk.hear([kept]).1;
        assert_eq!(methods(&asked), ["session/setModel"]);
        asked = talk.hear([json!({ "id": asked[0]["id"], "result": { "status": "rejected" } })]).1;
        assert_eq!(methods(&asked), ["turn/start"], "the turn does not wait for ever");
        let turn = text(&asked[0]["params"]["commandId"]);
        talk.hear([notice("turn/started", json!({ "turnId": turn })), over(&turn, "completed")]);
        asked = talk.tell(prompt("go on")).1;
    }
}

#[test]
fn a_muse_that_never_opens_the_conversation_says_what_it_did_not_answer() {
    let mut talk = Talk(Muse::open(&in_mode(PermissionMode::Default), &mut Out::default()));
    talk.tell(prompt("go"));
    assert_eq!(talk.0.unanswered().unwrap().0, "the muse host did not answer initialize");
    talk.hear([answer(1, json!({ "schema": { "version": 1 } }))]);
    assert_eq!(talk.0.unanswered().unwrap().0, "the muse host did not answer session/start");
    assert!(!talk.0.hears(), "only its end stops it");
    assert_eq!(talk.tell(Command::Interrupt), (vec![], vec![]));
    let (talk, ..) = Talk::open(in_mode(PermissionMode::Default));
    assert!(talk.0.hears() && talk.0.unanswered().is_none());
}

#[test]
fn a_turn_that_muse_starts_by_itself_is_one_of_the_conversation() {
    let (mut talk, ..) = Talk::open(in_mode(PermissionMode::Default));
    let said = json!({ "sessionId": "s", "turnId": "own", "item":
        { "kind": "agentMessage", "itemId": "m", "text": "The build is over." } });
    let (events, _) = talk.hear([notice("turn/started", json!({ "turnId": "own" })), notice("item/completed", said)]);
    let [Event::Begin { .. }, Event::Progress { .. }, Event::Text(text)] = &events[..] else { panic!("{events:?}") };
    assert_eq!(text, "The build is over.");
    assert_eq!(talk.tell(prompt("go")), (vec![], vec![]), "a prompt waits for its end");
    let (events, asked) = talk.hear([over("own", "completed")]);
    let begun = vec![point("own"), Event::phase(Phase::Waiting)];
    assert_eq!((events, methods(&asked)), (begun, vec!["turn/start"]), "the prompt has a turn to end");
}

#[test]
fn what_is_seen_of_the_plan_never_goes_back() {
    let (mut talk, _) = Talk::running(in_mode(PermissionMode::Default));
    let seen = |at: u64, used: u32| {
        let window = json!({ "usedPercent": used, "windowDurationMins": 300, "resetsAtMs": 7 });
        notice("usage/changed", json!({ "observedAtMs": at, "window": window }))
    };
    let (events, _) = talk.hear([seen(0, 1), seen(5, 80), seen(5, 100), seen(4, 0)]);
    let used = |event: &Event| {
        let Event::Limits(limits) = event else { panic!("{event:?}") };
        limits.windows[0].used_percent
    };
    assert_eq!(events.iter().map(used).collect::<Vec<_>>(), [80.0, 100.0]);
}
