//! The questions of its model, asked with its own tool.

use super::*;
use crate::{About, command::LATER};

fn questions() -> Value {
    let one = |text: &str| json!({ "question": text, "options": [{ "label": "Red" }, { "label": "Blue" }] });
    json!({ "questions": [one("Which one?"), one("And then?")] })
}

/// What it asks, and whether it has to have the answer itself.
fn asked(events: &[Event]) -> (String, String, bool) {
    let [Event::Ask(ask)] = events else { panic!("{events:?}") };
    let About::Question { text, waits, .. } = &ask.about else { panic!("{ask:?}") };
    (ask.id.clone(), text.clone(), *waits)
}

#[test]
fn a_question_of_its_model_is_answered_at_once() {
    let mut talk = Talk::new(&Session::default());
    talk.prompt("go");
    let mut ask = asked(&talk.asks("AskUserQuestion", json!({ "input": questions() })).0);
    assert_eq!((&*ask.1, ask.2), ("Which one?", false));
    let later = |ask: String| Command::Answer { ask, reply: Reply::Later };
    let (events, sent) = talk.does(|codec, out| codec.command(later(ask.0.clone()), out));
    assert_eq!(sent, [Value::Null; 0], "the next question comes first");
    ask = asked(&events);
    assert_eq!((&*ask.1, ask.2), ("And then?", false));
    let sent = talk.command(later(ask.0));
    let decision = &sent[0]["response"]["response"];
    assert_eq!(decision["behavior"], "allow", "a call that is refused reads as a failure");
    assert_eq!(decision["updatedInput"]["answers"], json!({ "Which one?": LATER, "And then?": LATER }));
}

#[test]
fn a_subagent_waits_for_what_no_message_tells_it() {
    let mut talk = Talk::new(&Session::default());
    talk.prompt("go");
    let about = json!({ "input": questions(), "agent_id": "a1" });
    let (id, _, waits) = asked(&talk.asks("AskUserQuestion", about).0);
    assert!(waits);
    let reply = Reply::Answered(QuestionAnswer { option_ids: vec!["2".into()], ..QuestionAnswer::default() });
    let (events, _) = talk.does(|codec, out| codec.command(Command::Answer { ask: id, reply }, out));
    assert!(asked(&events).2, "the next one too");
}
