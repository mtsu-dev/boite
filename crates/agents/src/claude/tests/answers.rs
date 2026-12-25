//! The answer of the model: cut, refused, taken over, and written in more than one way.

use super::*;

fn begins(id: &str, model: &str) -> Value {
    stream(json!({ "type": "message_start", "message": { "id": id, "model": model } }))
}

fn starts(index: u64, block: Value) -> Value {
    stream(json!({ "type": "content_block_start", "index": index, "content_block": block }))
}

fn grows(kind: &str, field: &str, text: &str) -> Value {
    stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": kind, field: text } }))
}

fn says(text: &str) -> Value {
    grows("text_delta", "text", text)
}

fn stops(why: &str) -> Value {
    stream(json!({ "type": "message_delta", "delta": { "stop_reason": why } }))
}

fn retries(attempt: u32) -> Value {
    json!({ "type": "system", "subtype": "api_retry", "attempt": attempt, "max_retries": 10 })
}

fn whole(id: &str, block: Value) -> Value {
    json!({ "type": "assistant", "message": { "id": id, "model": MODEL, "content": [block] } })
}

/// A talk whose prompt was taken up.
fn text(text: &str) -> Event {
    Event::Text(text.into())
}

fn asked(id: &str) -> Event {
    Event::Request(id.into())
}

#[test]
fn an_answer_that_was_cut_is_taken_back() {
    let retrying = |attempt| Event::Progress { phase: Phase::Retrying, detail: Some(format!("{attempt}/10")) };
    let back = Event::TakeBack("m1".into());
    let mut talk = begun();
    // Before anything came, in the middle of it, then twice in a row.
    let events =
        talk.reads([retries(1), begins("m1", MODEL), says("I be"), retries(2), retries(3), begins("m2", MODEL)]);
    let expected = [retrying(1), asked("m1"), text("I be"), back, retrying(2), retrying(3), asked("m2")];
    assert_eq!(events, expected);
    // What was complete stays.
    let events = talk.reads([says("I begin."), stops("end_turn"), retries(1)]);
    assert_eq!(events, [text("I begin."), retrying(1)]);
}

#[test]
fn half_a_character_takes_no_words_away() {
    let mut talk = begun();
    talk.reads([begins("m1", MODEL)]);
    let line = says("cut HALF").to_string().replace("HALF", r"\ud83d");
    let (events, _) = talk.does(|codec, out| codec.line(&line, out));
    assert_eq!(events, [text("cut \u{FFFD}")]);
}

#[test]
fn another_model_takes_over_what_one_refused() {
    let falls = |scope: &str| {
        json!({ "type": "system", "subtype": "model_refusal_fallback", "scope": scope, "original_model": MODEL,
            "fallback_model": "claude-opus-5-6", "api_refusal_category": "cyber" })
    };
    let mut talk = begun();
    let events = talk.reads([begins("m1", MODEL), says("No"), stops("refusal"), falls("session")]);
    let notice = json!({ "kind": "model_fallback", "from": MODEL, "to": "claude-opus-5-6" });
    let detail = "model_refusal_fallback: claude-sonnet-5-6 to claude-opus-5-6; category cyber".into();
    let notice = Event::part(Part::Notice { notice, detail });
    assert_eq!(events, [asked("m1"), text("No"), notice, Event::TakeBack("m1".into())]);
    // It only says who answers. The next prompt asks for the model of the conversation again.
    let events = talk.reads([begins("m2", "claude-opus-5-6"), says("Yes"), stops("end_turn"), result(json!({}))]);
    assert_eq!(events[0], Event::Model("claude-opus-5-6".into()));
    let sent = talk.command(Command::Prompt(Prompt { text: "two".into(), ..Prompt::default() }));
    assert_eq!(sent[0]["request"], json!({ "subtype": "set_model", "model": MODEL }));
    assert_eq!((sent.len(), talk.command(Command::Prompt(Prompt::default())).len()), (2, 1));

    // One of its own agents fell back: nothing of this conversation did.
    let events = begun().reads([begins("m1", MODEL), says("No"), stops("refusal"), falls("local")]);
    assert_eq!(events, [asked("m1"), text("No")]);
}

#[test]
fn a_thought_before_a_call_can_be_for_the_person() {
    let (thought, spoken) = (Event::Thinking("Hm.".into()), Event::Thinking("I look.".into()));
    let thinks = |text: &str| grows("thinking_delta", "thinking", text);
    let block = || starts(0, json!({ "type": "thinking", "thinking": "" }));
    let call = || starts(1, json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": {} }));
    for (model, aloud) in [("claude-opus-5-1", true), ("claude-sonnet-5-6", true), ("claude-opus-5-20260101", false)] {
        let mut events =
            begun().reads([begins("m1", model), block(), thinks("Hm."), block(), thinks("I look."), call()]);
        events.retain(|event| !matches!(event, Event::Model(_)));
        assert!(matches!(events.pop(), Some(Event::Tool(_))));
        let expected: &[Event] = if aloud {
            &[asked("m1"), Event::Apart, thought.clone(), Event::Apart, spoken.clone(), Event::Aloud]
        } else {
            &[asked("m1"), thought.clone(), spoken.clone()]
        };
        assert_eq!(events, expected, "{model}");
        // Alone, it is what the model thought.
        let events = begun().reads([begins("m1", model), block(), thinks("Hm."), call()]);
        assert!(!events.contains(&Event::Aloud), "{model}");
    }
}

#[test]
fn a_gateway_may_send_the_whole_alone() {
    let mut talk = begun();
    let block = |text: &str| json!({ "type": "text", "text": text });
    let events = talk.reads([whole("m1", block("One.")), whole("m2", block("Two."))]);
    assert_eq!(events, [asked("m1"), text("One."), asked("m2"), text("Two.")]);
    // What the program answers by itself names no model.
    let own =
        json!({ "type": "assistant", "message": { "id": "m3", "model": "<synthetic>", "content": [block("Ok.")] } });
    assert_eq!(talk.reads([own]), [asked("m3"), text("Ok.")]);
}

#[test]
fn the_window_holds_the_last_pass_of_a_request() {
    let mut talk = begun();
    let pass = |kind: &str, input: u64| json!({ "type": kind, "input_tokens": input, "cache_read_input_tokens": 5 });
    let usage =
        json!({ "input_tokens": 90, "iterations": [pass("message", 40), pass("message", 50), pass("advisor", 9)] });
    let end = stream(json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": usage }));
    let context = |tokens, window| Event::Context { tokens, window, breakdown: None };
    assert_eq!(talk.reads([begins("m1", MODEL), end]), [asked("m1"), context(55, None)]);

    // Of several models, the one that answers says how large it is.
    let used = json!({ "claude-haiku-5-5": { "contextWindow": 200_000 }, MODEL: { "contextWindow": 500_000 } });
    let events = talk.reads([result(json!({ "modelUsage": used }))]);
    assert_eq!(events[0], context(55, Some(500_000)));
    assert_eq!(talk.reads([json!({ "type": "conversation_reset" })]), [context(0, Some(500_000))]);
}

#[test]
fn a_batch_of_calls_is_summed_up() {
    let label =
        json!({ "type": "tool_use_summary", "summary": " Read two files ", "preceding_tool_use_ids": ["a", "b"] });
    let expected = Event::Label { tool_ids: vec!["a".into(), "b".into()], text: "Read two files".into() };
    assert_eq!(begun().reads([label]), [expected]);
}
