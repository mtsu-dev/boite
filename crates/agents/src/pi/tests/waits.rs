//! What pi is waited for, and for how long.

use super::*;

/// What is waited for now, and what comes of it once that time is over.
fn late(talk: &mut Talk) -> (String, bool, Said) {
    let (what, _) = talk.pi.unanswered().unwrap();
    let mut out = Out::default();
    let goes_on = talk.pi.late(&mut out);
    (what, goes_on, talk.said(out))
}

#[test]
fn a_pi_that_does_not_answer_before_a_prompt_is_ended() {
    let mut talk = Talk::new(&on("a/b", None));
    talk.does("get_commands", json!({ "commands": [] }));
    let (start, _) = talk.pi.unanswered().unwrap();
    assert_eq!(start, "pi did not answer get_state");
    talk.does("get_state", state("b", false));
    assert_eq!(late(&mut talk), ("pi did not answer get_available_models".into(), false, (vec![], vec![])));
    talk.does("get_available_models", json!({ "models": [model("b"), model("c")] }));
    assert_eq!(talk.pi.unanswered(), None, "at rest");
}

#[test]
fn a_turn_ends_without_its_count() {
    let mut talk = Talk::running(&session());
    assert_eq!(talk.pi.unanswered(), None, "a run takes its time");
    assert!(talk.pi.steers());
    talk.hear(settled());
    assert!(!talk.pi.steers(), "the run is over");
    let (_, goes_on, (events, _)) = late(&mut talk);
    assert_eq!((goes_on, events), (true, vec![Event::Done(Outcome::Done)]));
    // The count comes after all.
    assert_eq!(talk.does("get_session_stats", json!({ "sessionFile": "f" })).0, []);

    let mut talk = Talk::running(&session());
    talk.hear(settled());
    assert_eq!(talk.tell(Command::Interrupt).0, [Event::Done(Outcome::Stopped)], "stopped while it counts");
}

#[test]
fn a_dialog_that_pi_leaves_goes_away() {
    let mut talk = Talk::running(&session());
    let ask = |id: &str, more: Value| {
        let told = json!({ "type": "extension_ui_request", "id": id, "method": "input", "title": "T" });
        let mut told = told.as_object().unwrap().clone();
        told.extend(more.as_object().unwrap().clone());
        Value::Object(told)
    };
    talk.hear(ask("1", json!({})));
    assert_eq!(talk.pi.unanswered(), None, "this one waits for its person");
    talk.hear(ask("2", json!({ "timeout": 50 })));
    let (_, goes_on, (events, orders)) = late(&mut talk);
    assert_eq!((goes_on, events, orders), (true, vec![Event::Withdraw("2".into())], vec![]));
    assert_eq!(talk.pi.unanswered(), None);
}
