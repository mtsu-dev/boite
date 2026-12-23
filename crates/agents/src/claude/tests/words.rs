//! What it says of itself, and why it gave up.

use super::*;

fn fails(before: impl IntoIterator<Item = Value>, end: Value) -> (Failure, String) {
    let mut talk = Talk::new(&Session::default());
    let prompt = talk.prompt("one");
    talk.reads([state(&prompt, "started"), init()]);
    talk.reads(before);
    match talk.reads([result(end)]).pop() {
        Some(Event::Done(Outcome::Failed { why, message })) => (why, message),
        other => panic!("{other:?}"),
    }
}

fn limit(name: &str, status: &str, at: Value) -> Value {
    let limit = json!({ "rateLimitType": name, "status": status, "resetsAt": at });
    json!({ "type": "rate_limit_event", "rate_limit_info": limit })
}

fn refused(error: &str, said: &str) -> Value {
    json!({ "type": "assistant", "error": error, "message": { "content": [{ "type": "text", "text": said }] } })
}

#[test]
fn what_it_lost_is_a_line_of_the_conversation() {
    let system = |more: Value| {
        let mut line = json!({ "type": "system" });
        line.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        line
    };
    let mut talk = Talk::new(&Session::default());
    for (line, notice, detail) in [
        (
            json!({ "subtype": "session_writes_lost", "error_code": "ENOSPC", "lost": ["transcript"],
                "transcript_session_ids": ["s1"] }),
            json!({ "kind": "writes_lost", "cause": "disk_full", "transcript": true }),
            "session_writes_lost: ENOSPC; lost transcript; sessions s1",
        ),
        (
            json!({ "subtype": "session_writes_lost", "lost": ["global_config"] }),
            json!({ "kind": "writes_lost", "cause": "other", "transcript": false }),
            "session_writes_lost: unknown error; lost global_config",
        ),
        (
            json!({ "subtype": "file_attachments_missing", "message_uuid": "u1", "sent_count": 3,
                "missing": [{ "file_uuid": "f1", "reason": "gone" }] }),
            json!({ "kind": "attachments_missing", "missing": 1, "sent": 3 }),
            "file_attachments_missing: message u1; f1 (gone)",
        ),
        (
            json!({ "subtype": "instruction_size_warning", "total_chars": 90, "total_limit_chars": 40, "file_count": 2,
                "largest_chars": 60 }),
            json!({ "kind": "instructions_large", "chars": 90, "limit": 40, "files": 2 }),
            "instruction_size_warning: 90 chars in 2 files, limit 40; largest 60",
        ),
        (
            json!({ "subtype": "mirror_error", "error": "no", "key": { "projectKey": "p", "sessionId": "s" } }),
            json!({ "kind": "mirror_failed" }),
            "mirror_error: no; project p, session s",
        ),
    ] {
        let expected = Event::part(Part::Notice { notice, detail: detail.into() });
        assert_eq!(talk.reads([system(line)]), [expected], "with no turn either");
    }
}

#[test]
fn a_limit_of_the_plan_is_known_by_any_of_its_signs() {
    let spent = json!({ "is_error": true, "result": "stopped" });
    let resets = |at: Option<i64>| Failure::Limit { resets_at: at };
    // The last of those that hold, in seconds or in milliseconds.
    let both = [limit("five_hour", "rejected", json!(5)), limit("weekly", "rejected", json!(1_800_000_000_000_i64))];
    assert_eq!(fails(both.clone(), spent.clone()).0, resets(Some(1_800_000_000_000)));
    let [short, long] = both;
    let over = [short.clone(), long, limit("weekly", "allowed", Value::Null)];
    assert_eq!(fails(over, spent.clone()).0, resets(Some(5000)));
    // Room again: it failed for another reason.
    let none = [short.clone(), limit("five_hour", "allowed", Value::Null)];
    assert_eq!(fails(none, spent).0, Failure::Other);

    for said in
        ["You\u{2019}ve hit your weekly limit", "5-hour limit reached", "No available subscription for this model"]
    {
        assert_eq!(fails([], json!({ "is_error": true, "result": said })).0, resets(None), "{said}");
    }
    let (why, said) = fails([refused("rate_limit", "Slow down")], json!({ "is_error": true }));
    assert_eq!((why, &*said), (resets(None), "This Claude account has hit its rate limit. Slow down"));
}

#[test]
fn a_failure_without_a_code_is_read_from_its_words() {
    let failed = |said: &str| fails([], json!({ "is_error": true, "result": said }));
    assert_eq!(failed("API Error: 529 Overloaded").0, Failure::Busy);
    assert_eq!(failed("API Error: 401 no").0, Failure::SignedOut);
    assert_eq!(failed("OAuth token has expired").0, Failure::SignedOut);
    assert_eq!(failed("It broke."), (Failure::Other, "It broke.".into()));
    assert_eq!(fails([], json!({ "subtype": "error_max_turns" })), (Failure::Other, "error_max_turns".into()));
    // The end calls itself a success, and the answer was an error.
    let (why, said) = fails([refused("max_output_tokens", "")], json!({}));
    assert_eq!((why, &*said), (Failure::Other, "The answer reached the model output limit."));
}

#[test]
fn it_may_die_right_after_it_said_why() {
    let mut talk = Talk::new(&Session::default());
    let prompt = talk.prompt("one");
    talk.reads([state(&prompt, "started"), init()]);
    assert!(talk.does(|codec, out| codec.dies(out)).0.is_empty(), "it said nothing yet");
    talk.reads([refused("billing_error", "Pay first.")]);
    let message = "Claude reported a billing problem on this account. Pay first.".into();
    let failed = Outcome::Failed { why: Failure::Other, message };
    assert_eq!(talk.does(|codec, out| codec.dies(out)).0.pop(), Some(Event::Done(failed)));
}

#[test]
fn a_conversation_that_cannot_go_back_is_lost() {
    let mut talk = Talk::new(&Session { resume_at: Some("u1".into()), ..Session::default() });
    talk.prompt("one");
    let gone = json!({ "subtype": "error_during_execution", "is_error": true, "errors": ["No message u1"] });
    let lost = Outcome::Failed { why: Failure::Lost, message: "No message u1".into() };
    assert_eq!(talk.reads([result(gone)]).pop(), Some(Event::Done(lost)));
}

#[test]
fn a_conversation_is_kept_for_as_long_as_its_end_is() {
    let kept = |mut usage: Value| {
        usage["input_tokens"] = 5.into();
        let start = json!({ "type": "message_start", "message": { "id": "m1", "model": MODEL, "usage": usage } });
        begun().reads([stream(start)]).into_iter().find_map(|event| match event {
            Event::Cached(life) => Some(life.map(|life| life.seconds)),
            _ => None,
        })
    };
    let wrote = |short: u64, long: u64| json!({ "cache_creation": { "ephemeral_5m_input_tokens": short, "ephemeral_1h_input_tokens": long } });
    assert_eq!([kept(wrote(0, 9)), kept(wrote(9, 0)), kept(wrote(4, 9000))], [3600, 300, 300].map(|it| Some(Some(it))));
    assert_eq!(kept(json!({ "cache_read_input_tokens": 9 })), Some(None), "for as long as before");
    // An older version does not say for how long.
    assert_eq!([kept(wrote(0, 0)), kept(json!({ "cache_creation_input_tokens": 9 })), kept(json!({}))], [None; 3]);
}

#[test]
fn what_is_written_for_an_hour_is_counted_apart() {
    let long = |turns: &[(u64, Option<u64>)]| {
        let mut talk = begun();
        let events = turns.iter().flat_map(|(wrote, short)| {
            let split = short.map(|short| json!({ "ephemeral_5m_input_tokens": short }));
            let line = json!({ "model_usage_since_last_result": { MODEL: { "cacheCreationInputTokens": wrote } },
                "usage": { "cache_creation": split } });
            let mut events = talk.reads([result(line)]);
            talk.prompt("more");
            events.retain(|event| matches!(event, Event::Usage(_)));
            events
        });
        let Some(Event::Usage(last)) = events.last() else { panic!("it counts") };
        (last.cache_write_tokens, last.cache_write_hour_tokens)
    };
    assert_eq!(long(&[(300, Some(300))]), (300, None));
    assert_eq!(long(&[(300, Some(100))]), (300, Some(200)));
    assert_eq!(long(&[(300, None)]), (300, Some(300)), "all of it, unless it says otherwise");
    assert_eq!(long(&[(50, Some(80))]), (50, None), "no more than what it wrote");
    assert_eq!(long(&[(0, None)]), (0, None));
}
