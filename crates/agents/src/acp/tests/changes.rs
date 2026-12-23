//! What a person changes while a prompt runs.

use super::{super::changes::PATIENCE, *};

/// The turn is on an effort once the agent took it.
#[test]
fn a_change_reaches_the_prompt_that_runs() {
    let option = |id: &str, category: &str, values: &[&str]| {
        let rows: Vec<_> = values.iter().map(|value| json!({ "value": value })).collect();
        json!({ "id": id, "category": category, "currentValue": values[0], "options": rows })
    };
    let options = json!([option("e", "thought_level", &["low", "high", "max"])]);
    let from = Session { effort: Some("low".into()), ..session("opencode", &["acp"]) };
    let told = json!({ "sessionId": "s", "configOptions": options });
    let (mut talk, _) = Talk::answering(&from, json!({}), told);
    let thinks = |talk: &mut Talk, before: &str, now: &str| {
        let on = |effort: &str| Session { effort: Some(effort.into()), ..from.clone() };
        let mut out = Out::default();
        talk.codec.retune(&on(before), &on(now), &mut out);
        let (events, sent) = talk.turn(out);
        (events, sent.iter().map(|sent| sent["params"]["value"].as_str().unwrap().to_string()).collect::<Vec<_>>())
    };
    let is_on = |effort: &str| vec![Event::Effort(Some(effort.into()))];
    assert_eq!(thinks(&mut talk, "low", "high"), (vec![], vec!["high".into()]));
    assert_eq!(talk.answers(json!({})).0, is_on("high"));
    assert_eq!(thinks(&mut talk, "high", "high"), (vec![], vec![]), "nothing changed");

    // What was chosen meanwhile is asked for once it is known what the agent has.
    assert_eq!(thinks(&mut talk, "high", "low"), (vec![], vec!["low".into()]));
    assert_eq!(thinks(&mut talk, "low", "high"), (vec![], vec![]));
    let (events, sent) = talk.answers(json!({}));
    assert_eq!((events, &only(&sent).1["value"]), (vec![], &json!("high")));
    assert_eq!(talk.answers(json!({})).0, is_on("high"));
    assert_eq!(thinks(&mut talk, "high", "max"), (vec![], vec!["max".into()]));
    assert_eq!(talk.refuses(-32603, "not now"), (vec![], vec![]));
    assert_eq!(talk.logged.last().unwrap(), "Warn acp: the agent refused the thought_level max: not now");
    assert_eq!(thinks(&mut talk, "high", "max"), (vec![], vec![]), "it is not asked twice");
}

/// Two modes one after the other end on the last. One that the agent refuses, or says nothing of, stops the prompt.
#[test]
fn a_prompt_does_not_go_on_under_another_mode_than_was_chosen() {
    let modes = json!({ "currentModeId": "build", "availableModes": [{ "id": "build" }, { "id": "plan" }] });
    let told = json!({ "sessionId": "s", "modes": modes });
    let allows = |talk: &mut Talk, mode| {
        let mut out = Out::default();
        assert!(talk.codec.allow(mode, &mut out));
        let sent = talk.turn(out).1;
        sent.iter().map(|sent| sent["params"]["modeId"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let (mut talk, _) = Talk::answering(&session("opencode", &["acp"]), json!({}), told);
    assert_eq!(allows(&mut talk, PermissionMode::Plan), ["plan"]);
    assert_eq!(talk.codec.waits(), Some(PATIENCE));
    assert_eq!(allows(&mut talk, PermissionMode::Default), [""; 0], "it has not answered yet");
    assert_eq!(only(&talk.answers(json!({})).1).1["modeId"], "build");
    assert_eq!(talk.answers(json!({})), (vec![], vec![]));
    assert_eq!((allows(&mut talk, PermissionMode::Default), talk.codec.waits()), (vec![], None), "it is so");

    let stops = |(events, sent): (Vec<Event>, Vec<Value>)| {
        assert_eq!((&events[..], only(&sent).0), (&[Event::StartsOver][..], "session/cancel"));
    };
    assert_eq!(allows(&mut talk, PermissionMode::Plan), ["plan"]);
    stops(talk.refuses(-32603, "not now"));
    assert_eq!(talk.logged, ["Warn acp: the agent refused the session mode plan: not now"]);

    let told = json!({ "sessionId": "s", "modes": modes });
    let (mut talk, _) = Talk::answering(&session("opencode", &["acp"]), json!({}), told);
    assert_eq!(allows(&mut talk, PermissionMode::Plan), ["plan"]);
    let mut out = Out::default();
    talk.codec.woken(&mut out);
    stops(talk.turn(out));
}

/// A person chooses again before the prompt went: it goes with that.
#[test]
fn a_change_reaches_the_prompt_that_waits() {
    let modes = json!({ "currentModeId": "build", "availableModes": [{ "id": "build" }, { "id": "plan" }] });
    let (mut talk, _) = Talk::open(&session("opencode", &["acp"]));
    talk.command(prompt("hello"));
    talk.answers(json!({}));
    let mut out = Out::default();
    assert!(talk.codec.allow(PermissionMode::Plan, &mut out));
    assert_eq!(talk.turn(out), (vec![], vec![]));
    let (_, sent) = talk.answers(json!({ "sessionId": "s", "modes": modes }));
    assert_eq!(only(&sent), ("session/set_mode", &json!({ "sessionId": "s", "modeId": "plan" })));
    assert_eq!(only(&talk.answers(json!({})).1).0, "session/prompt");
}
