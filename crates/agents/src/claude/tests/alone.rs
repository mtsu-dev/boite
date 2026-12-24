//! What it does when nobody asked, and what it asks through the hooks of ours.

use super::*;

/// It runs a hook of ours, and gets this answer.
fn hook(talk: &mut Talk, event: &str, input: Value) -> (Vec<Event>, Value) {
    let request = json!({ "subtype": "hook_callback", "callback_id": event, "input": input });
    let line = json!({ "type": "control_request", "request_id": "h1", "request": request });
    let (events, told) = talk.does(|codec, out| codec.line(&line.to_string(), out));
    assert_eq!(told[0]["response"]["request_id"], "h1");
    (events, told[0]["response"]["response"].clone())
}

#[test]
fn a_summary_keeps_what_the_person_wants() {
    let rules = Compaction { summary: Some("Keep the names.".into()), ..Compaction::default() };
    let session = Session { compaction: Some(rules), ..Session::default() };
    let mut talk = Talk::new(&session);
    let asked =
        |said: Value| json!({ "hook_event_name": "PreCompact", "trigger": "auto", "custom_instructions": said });
    let focus = json!({ "systemMessage": "Keep the names." });
    assert_eq!(hook(&mut talk, "PreCompact", asked(Value::Null)).1, focus);
    assert_eq!(hook(&mut talk, "PreCompact", asked(json!(" "))).1, focus);
    assert_eq!(hook(&mut talk, "PreCompact", asked(json!("Only the dates."))).1, json!({}));
    let other = Session { compaction: None, ..session.clone() };
    talk.does(|codec, out| assert!(codec.adapt(&session, &other, out)));
    assert_eq!(hook(&mut talk, "PreCompact", asked(Value::Null)).1, json!({}));
}

#[test]
fn it_has_ninety_seconds_to_begin_unless_it_sums_up_first() {
    let mut talk = Talk::new(&Session::default());
    talk.does(|codec, out| codec.command(Command::Prompt(Prompt::default()), out));
    let late = Some(("Claude Code did not start".to_string(), Duration::from_secs(90)));
    assert_eq!(talk.0.unanswered(), late);
    let status = |status: &str| json!({ "type": "system", "subtype": "status", "status": status });
    talk.reads([status("compacting")]);
    assert_eq!(talk.0.unanswered(), None);
    talk.reads([status("")]);
    assert_eq!(talk.0.unanswered(), late);
    talk.reads([json!({ "type": "system", "subtype": "init", "session_id": "s1", "model": "m" })]);
    assert_eq!(talk.0.unanswered(), None);
}

#[test]
fn it_tells_what_it_will_start_by_itself() {
    let mut talk = begun();
    let long = "Look at the build. ".repeat(80);
    let input = json!({ "delaySeconds": 60, "prompt": long, "reason": "" });
    let block = json!({ "type": "tool_use", "id": "t1", "name": "ScheduleWakeup", "input": input });
    let call = json!({ "type": "assistant", "message": { "id": "m1", "content": [block] } });
    let done = json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "Scheduled." }]);
    talk.reads([call, json!({ "type": "user", "message": { "content": done } })]);
    let cut = format!("{}\u{2026} [+{} chars]", &long[..1000], long.len() - 1000);
    let job = |prompt: &str, recurring| json!({ "id": "j", "schedule": "5 4 * * *", "recurring": recurring, "prompt": prompt });
    // The core has a timer for its wake, and for no other.
    let jobs = json!({ "hook_event_name": "Stop", "session_crons": [job(&cut, false), job("Look again.", true)] });
    let (events, answer) = hook(&mut talk, "Stop", jobs);
    assert_eq!((events, answer), (vec![Event::Jobs(vec!["Look again.".into()])], json!({})));
    let (events, _) = hook(&mut talk, "Stop", json!({ "hook_event_name": "Stop" }));
    assert_eq!(events, [Event::Jobs(vec![])]);
    // Its wake came by then: a job with the same words is another one.
    let jobs = json!({ "hook_event_name": "Stop", "session_crons": [job(&cut, false)] });
    assert_eq!(hook(&mut talk, "Stop", jobs).0, [Event::Jobs(vec![cut.clone()])]);
}

#[test]
fn what_it_schedules_is_known_before_it_lists_it() {
    let mut talk = begun();
    let calls = |id: &str, name: &str, input: Value| {
        let block = json!({ "type": "tool_use", "id": id, "name": name, "input": input });
        json!({ "type": "assistant", "message": { "id": format!("m-{id}"), "content": [block] } })
    };
    let ends = |id: &str, is_error: bool, output: Value| {
        let block = json!({ "type": "tool_result", "tool_use_id": id, "content": "Said.", "is_error": is_error });
        json!({ "type": "user", "tool_use_result": output, "message": { "content": [block] } })
    };
    let creates = |id: &str, durable: Value| {
        calls(id, "CronCreate", json!({ "cron": "5 4 * * *", "prompt": format!("do {id}"), "durable": durable }))
    };
    let created =
        |id: &str, durable: Value| ends(id, false, json!({ "id": id, "recurring": true, "durable": durable }));
    let told = |events: Vec<Event>| {
        events.into_iter().rev().find_map(|event| if let Event::Jobs(jobs) = event { Some(jobs) } else { None })
    };
    assert!(!talk.0.may_wake());
    assert_eq!(told(talk.reads([creates("one", false.into())])), None);
    assert!(talk.0.may_wake(), "it may have it by now");
    let lines = [
        created("one", false.into()),
        creates("two", Value::Null),
        created("two", Value::Null),
        // These outlive its process: it was asked for that, or it did that by itself.
        creates("three", true.into()),
        created("three", Value::Null),
        creates("four", Value::Null),
        created("four", true.into()),
        creates("five", Value::Null),
        ends("five", true, json!({ "id": "five", "recurring": true })),
        creates("six", Value::Null),
    ];
    assert_eq!(told(talk.reads(lines)), Some(vec!["do one".into(), "do two".into()]));
    let gone = [calls("seven", "CronDelete", json!({ "id": "one" })), ends("seven", false, json!({ "id": "one" }))];
    assert_eq!(told(talk.reads(gone.clone())), Some(vec!["do two".into()]));

    // One that it ran and took out by itself, after its answer, does not come back.
    let stop = |jobs: Value| json!({ "hook_event_name": "Stop", "session_crons": jobs });
    let job = json!([{ "id": "one", "schedule": "5 4 * * *", "recurring": true, "prompt": "do one" }]);
    assert_eq!(told(hook(&mut talk, "Stop", stop(job)).0), Some(vec!["do one".into()]));
    assert!(!talk.0.may_wake(), "it said all that it has");
    talk.reads([result(json!({}))]);
    assert_eq!(told(talk.reads(gone)), Some(vec![]));
    assert_eq!((told(hook(&mut talk, "Stop", stop(json!([]))).0), talk.0.may_wake()), (Some(vec![]), false));
}

#[test]
fn its_own_timer_begins_a_turn_that_can_be_dropped() {
    let mut talk = Talk::new(&Session::default());
    talk.reads([init()]);
    talk.does(|codec, out| codec.command(Command::Interrupt, out));
    talk.reads([result(json!({}))]);
    let wakes = json!({ "type": "command_lifecycle", "command_uuid": "u9", "state": "started",
        "wakeup_source": "loop_wakeup", "scheduled_for": 1 });
    let why = || "Scheduled wake".to_string();
    let begin = Event::Begin { text: why(), label: Some(why()), is_wake: true };
    assert_eq!(talk.reads([wakes, init()]), std::slice::from_ref(&begin));
    // One that comes in the middle of a turn is told as well, and leaves that open.
    let mut busy = Talk::new(&Session::default());
    let prompt = busy.prompt("one");
    let wakes = json!({ "type": "command_lifecycle", "command_uuid": "u9", "state": "started",
        "wakeup_source": "loop_wakeup", "scheduled_for": 1 });
    let told = busy.reads([wakes, init(), result(json!({}))]);
    assert!(told.contains(&begin) && !told.iter().any(|event| matches!(event, Event::Done(_))), "{told:?}");
    let told = busy.reads([state(&prompt, "started"), init(), result(json!({}))]);
    assert_eq!(told.last(), Some(&Event::Done(Outcome::Done)));
    // A prompt that came as it was dropped is answered as any other.
    talk.does(|codec, out| codec.command(Command::Interrupt, out));
    let prompt = talk.prompt("one");
    let rest = [result(json!({})), state(&prompt, "started"), init(), result(json!({}))];
    assert_eq!(talk.reads(rest).pop(), Some(Event::Done(Outcome::Done)));
}

#[test]
fn an_answer_with_a_picture_that_nobody_would_see_is_held_back_once() {
    let session = Session { attaches: true, cwd: "/work".into(), ..Session::default() };
    let ends = |talk: &mut Talk, more: Value| {
        let mut stop = json!({ "hook_event_name": "Stop", "last_assistant_message": "![Done](/tmp/done.png)" });
        stop.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        hook(talk, "Stop", stop).1["decision"] == "block"
    };
    let mut talk = Talk::new(&session);
    talk.prompt("one");
    assert!(!ends(&mut talk, json!({ "stop_hook_active": true })), "another hook held it back");
    assert!(ends(&mut talk, json!({})) && !ends(&mut talk, json!({})));
    let plan = Session { permission_mode: PermissionMode::Plan, ..session.clone() };
    for session in [plan, Session { attaches: false, ..session }] {
        let mut talk = Talk::new(&session);
        talk.prompt("one");
        assert!(!ends(&mut talk, json!({})));
    }
}
