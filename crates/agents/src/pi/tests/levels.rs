//! How hard pi thinks: what the person asks for, what is its own, and what an extension picks.

use super::*;

/// The levels it was asked for and did not answer yet.
fn levels(talk: &Talk) -> Vec<&Value> {
    talk.asked.iter().filter(|order| order["type"] == "set_thinking_level").map(|order| &order["level"]).collect()
}

fn changed(level: &str) -> Value {
    json!({ "type": "thinking_level_changed", "level": level })
}

/// The extension of Boite tells that another one had pi run a model.
fn picked(id: &str, level: &str) -> Value {
    let told = json!({ "provider": "a", "id": id, "level": level, "reasoning": true }).to_string();
    json!({ "type": "extension_ui_request", "id": "1", "method": "setStatus",
        "statusKey": "boite:model-thinking-level", "statusText": told })
}

fn retuned(talk: &mut Talk, from: &Session, to: &Session) -> Said {
    let mut out = Out::default();
    talk.pi.retune(from, to, &mut out);
    talk.said(out)
}

#[test]
fn what_is_no_longer_asked_for_is_its_own_again() {
    let (own, high) = (on("a/b", None), on("a/b", Some("high")));
    let mut talk = Talk::open(&high);
    assert_eq!(talk.tell(prompt("go")).1, ["set_thinking_level"]);
    talk.hear(changed("high"));
    assert_eq!(talk.does("set_thinking_level", json!({})).1, ["prompt"]);
    talk.does("prompt", json!({}));
    talk.does("get_state", json!({ "isStreaming": true }));

    // While it runs. An extension that picks another one meanwhile has the last word.
    assert_eq!(retuned(&mut talk, &high, &own).1, ["set_thinking_level"]);
    assert_eq!(levels(&talk), ["medium"]);
    talk.hear(changed("minimal"));
    assert_eq!(talk.does("set_thinking_level", json!({})), (vec![], vec!["set_thinking_level".into()]));
    assert_eq!(levels(&talk), ["minimal"]);
    assert_eq!(talk.does("set_thinking_level", json!({})).0, [Event::Effort(None)]);
    talk.hear(settled());
    talk.does("get_session_stats", json!({}));

    // Between two turns, in the same process.
    assert!(talk.adapts(&own, &high) && talk.adapts(&high, &own));
    assert_eq!(talk.tell(prompt("go")).1, ["prompt"], "it never left it");
}

#[test]
fn before_a_prompt_only_the_last_choice_counts() {
    let (own, high) = (on("a/b", None), on("a/b", Some("high")));
    let mut talk = Talk::new(&high);
    talk.tell(prompt("go"));
    assert_eq!(retuned(&mut talk, &high, &own).0, [Event::Begins(None)], "it did not even say its own yet");
    talk.does("get_commands", json!({}));
    talk.does("get_state", state("b", false));
    assert_eq!(talk.does("get_available_models", json!({ "models": [model("b")] })).1, ["prompt"]);
}

#[test]
fn another_model_does_not_inherit_what_was_asked_of_the_last_one() {
    let (high, next) = (on("a/b", Some("high")), on("a/c", None));
    let mut talk = Talk::open(&high);
    talk.tell(prompt("go"));
    talk.does("set_thinking_level", json!({}));
    talk.does("prompt", json!({ "disposition": "handled" }));
    talk.does("get_session_stats", json!({}));
    // What it can run is asked for again, not saved.
    talk.pi.listed.extend(Pair::guessed("a/c"));
    assert!(talk.adapts(&high, &next));
    assert_eq!(talk.tell(prompt("go")).1, ["set_thinking_level"]);
    assert_eq!(levels(&talk), ["medium"]);
    assert_eq!(talk.does("set_thinking_level", json!({})).1, ["set_model"]);
    talk.does("set_model", model("c"));
    assert_eq!(talk.does("get_state", state("c", false)).1, ["prompt"]);
}

#[test]
fn a_level_is_for_the_model_that_an_extension_picked() {
    let (low, high) = (on("a/plain", Some("low")), on("a/plain", Some("high")));
    let plain = json!({ "provider": "a", "id": "plain", "reasoning": false, "input": ["text", "image"] });
    let mut talk = Talk::new(&low);
    talk.does("get_commands", json!({}));
    talk.does("get_state", json!({ "model": plain, "thinkingLevel": "off", "sessionId": "n" }));
    talk.does("get_available_models", json!({ "models": [plain, model("b")] }));
    assert_eq!(talk.tell(prompt("go")).1, ["prompt"], "this one has no levels");
    talk.does("prompt", json!({}));
    talk.hear(picked("b", "off"));
    let image =
        Attachment::Image { mime_type: "image/png".into(), path: "/i.png".into(), data: "AA==".into(), name: None };
    let more = Command::Steer(Prompt { text: "look".into(), attachments: vec![image], ..Prompt::default() });
    assert_eq!(talk.tell(more).1, [""; 0], "nobody knows yet whether it sees images");
    talk.hear(settled());
    talk.does("get_session_stats", json!({}));
    assert!(talk.adapts(&low, &high));
    assert_eq!(talk.tell(prompt("go")).1, ["set_thinking_level"]);
    assert_eq!(levels(&talk), ["high"]);
}
