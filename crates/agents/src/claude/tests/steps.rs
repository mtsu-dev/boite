//! Where a turn waits between two requests, and how full its window is there.

use super::*;

const LIMIT: u64 = 200_000;
const LINE: &str = "src/build/step.ts: compiled in 12 ms, no warnings\n";

/// It works, and copies of its conversation are compacted beside it.
fn working() -> Talk {
    let rules = Compaction { background: true, ..limited(LIMIT).compaction.unwrap() };
    let mut talk = Talk::new(&Session { compaction: Some(rules), ..Session::default() });
    let prompt = talk.prompt("one");
    talk.reads([state(&prompt, "started"), init()]);
    talk
}

fn named(id: Option<&str>, more: Value) -> Value {
    let mut message = json!({ "role": "assistant" });
    let fields = message.as_object_mut().unwrap();
    fields.extend(id.map(|id| ("id".to_string(), id.into())));
    fields.extend(more.as_object().unwrap().clone());
    message
}

fn opens(id: Option<&str>, usage: Value) -> Value {
    stream(json!({ "type": "message_start", "message": named(id, json!({ "usage": usage })) }))
}

fn tool(id: &str) -> Value {
    json!({ "type": "tool_use", "id": id, "name": "Read", "input": { "file_path": format!("{id}.txt") } })
}

fn text(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

/// It writes a call in pieces.
fn writes(index: u64, id: &str) -> Value {
    stream(json!({ "type": "content_block_start", "index": index, "content_block": tool(id) }))
}

fn ends(usage: Value) -> [Value; 2] {
    let delta = json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": usage });
    [stream(delta), stream(json!({ "type": "message_stop" }))]
}

fn whole(uuid: &str, id: Option<&str>, usage: Value, content: Value) -> Value {
    let message = named(id, json!({ "usage": usage, "content": content }));
    json!({ "type": "assistant", "uuid": uuid, "message": message })
}

fn gives(uuid: &str, call: &str, said: &str) -> Value {
    let said = json!([{ "type": "tool_result", "tool_use_id": call, "content": said }]);
    json!({ "type": "user", "uuid": uuid, "message": { "content": said } })
}

fn pass(input: u64, output: u64) -> Value {
    json!({ "type": "message", "input_tokens": input, "output_tokens": output })
}

/// It runs a hook of ours. What it is answered at once, if it is.
fn runs(talk: &mut Talk, event: &str, input: Value) -> (Vec<Event>, Option<Value>) {
    let request = json!({ "subtype": "hook_callback", "callback_id": event, "input": input });
    let line = json!({ "type": "control_request", "request_id": "h1", "request": request });
    let (events, told) = talk.does(|codec, out| codec.line(&line.to_string(), out));
    (events, answered(&told))
}

fn answered(told: &[Value]) -> Option<Value> {
    let answer = told.iter().find(|told| told["type"] == "control_response")?;
    assert_eq!(answer["response"]["request_id"], "h1");
    Some(answer["response"]["response"].clone())
}

fn interrupts(told: &[Value]) -> bool {
    told.iter().any(|told| told["request"] == json!({ "subtype": "interrupt", "cancel_queued": true }))
}

/// These calls ended.
fn batch(talk: &mut Talk, calls: &[&str]) -> Option<Value> {
    let calls = calls.iter().map(|call| json!({ "tool_use_id": call })).collect::<Vec<_>>();
    runs(talk, "PostToolBatch", json!({ "hook_event_name": "PostToolBatch", "tool_calls": calls })).1
}

fn sums_up(talk: &mut Talk, trigger: &str) -> (Vec<Event>, Option<Value>) {
    runs(talk, "PreCompact", json!({ "hook_event_name": "PreCompact", "trigger": trigger }))
}

/// Where it waits, and how full its window is there.
fn stands(talk: &Talk) -> Option<(String, u64)> {
    talk.0.stands().map(|stand| (stand.entry, stand.tokens))
}

/// The same once these calls ended.
fn after(talk: &mut Talk, calls: &[&str]) -> Option<(String, u64)> {
    assert_eq!(batch(talk, calls), None, "it waits");
    stands(talk)
}

fn at(entry: &str, tokens: u64) -> Option<(String, u64)> {
    Some((entry.into(), tokens))
}

/// How full the window was for the last request, as far as these say.
fn shown(events: &[Event]) -> Option<u64> {
    let tokens = |event: &Event| if let Event::Context { tokens, .. } = event { Some(*tokens) } else { None };
    events.iter().rev().find_map(tokens)
}

/// It wrote these calls in pieces, in an answer without a name.
fn unnamed(calls: &[&str]) -> Vec<Value> {
    let mut lines = vec![opens(None, Value::Null)];
    lines.extend((0..).zip(calls).map(|(index, call)| writes(index, call)));
    lines.extend(ends(json!({ "iterations": [pass(199_000, 100)] })));
    lines
}

fn late(uuid: &str, content: Value) -> Value {
    whole(uuid, Some("msg_named"), json!({ "input_tokens": 190_000 }), content)
}

/// One call ended, and it waits.
fn waiting() -> Talk {
    let mut talk = working();
    let usage = json!({ "input_tokens": 175_000, "output_tokens": 10 });
    talk.reads([whole("call", Some("m1"), usage, json!([tool("t1")])), gives("entry", "t1", "1")]);
    assert!(after(&mut talk, &["t1"]).is_some());
    talk
}

#[test]
fn what_a_server_gave_back_is_in_what_its_last_pass_read() {
    let advice = "Run the migration before the backfill, then check the index again. ".repeat(300);
    let advice = json!({ "type": "advisor_result", "text": advice, "stop_reason": "end_turn" });
    let content = json!([
        text("Checking the plan with the advisor."),
        { "type": "server_tool_use", "id": "s1", "name": "advisor", "input": {} },
        { "type": "advisor_tool_result", "tool_use_id": "s1", "content": advice },
        text("The advisor agrees, running it."),
        tool("t2"),
    ]);
    let advised = json!({ "type": "advisor_message", "input_tokens": 190_300, "output_tokens": 5_000 });
    let all = json!({ "input_tokens": 576_000, "output_tokens": 5_450,
        "iterations": [pass(190_000, 300), advised, pass(195_700, 150)] });
    let (id, first) = (Some("m2"), json!({ "input_tokens": 190_000, "output_tokens": 10 }));
    let snapshot = whole("call", id, first.clone(), content.clone());
    let [delta, stop] = ends(all.clone());
    let ways = [
        vec![opens(id, first.clone()), snapshot.clone(), delta.clone(), stop.clone()],
        vec![opens(id, first), delta, stop, snapshot],
        vec![whole("call", None, all, content)],
    ];
    for way in ways {
        let mut talk = working();
        talk.reads(way);
        talk.reads([gives("entry", "t2", "2")]);
        assert_eq!(after(&mut talk, &["t2"]), at("entry", 195_851));
    }
}

#[test]
fn a_result_that_comes_while_it_still_writes_counts() {
    let id = Some("m2");
    let start = [opens(id, pass(190_000, 10)), writes(0, "t2"), writes(1, "late")];
    let snapshot = whole("call", id, pass(190_000, 10), json!([tool("t2"), tool("late")]));
    let result = gives("entry", "t2", &LINE.repeat(480));
    let [delta, stop] = ends(json!({ "input_tokens": 386_300, "output_tokens": 450,
        "iterations": [pass(190_000, 300), pass(196_300, 150)] }));
    for way in [[snapshot.clone(), result.clone()], [result, snapshot]] {
        let mut talk = working();
        talk.reads(start.clone());
        let events = talk.reads(way);
        let is_done = |event: &&Event| matches!(event, Event::Tool(tool) if tool.status == ToolStatus::Done);
        let Some(Event::Tool(done)) = events.iter().rfind(is_done) else { panic!("{events:?}") };
        assert_eq!((done.tool_id.as_str(), &done.output), ("t2", &Some(LINE.repeat(480))));
        talk.reads([delta.clone(), stop.clone()]);
        assert_eq!(after(&mut talk, &["t2", "late"]), None, "one still runs");
        talk.reads([gives("entry-late", "late", "late")]);
        assert_eq!(stands(&talk), at("entry-late", 196_300 + 150 + 6_001));
    }
}

#[test]
fn what_nobody_counted_after_a_server_is_guessed_from_its_letters() {
    let advice = "Run the migration before the backfill, then check the index again. ".repeat(300);
    let advice = json!({ "type": "advisor_tool_result", "tool_use_id": "s1", "content": { "text": advice } });
    let last = json!({ "type": "message", "input_tokens": 196_300 });
    let [delta, stop] = ends(json!({ "input_tokens": 576_600, "output_tokens": 5_300,
        "iterations": [pass(190_000, 300), last] }));
    let full = |said: &str| {
        let mut talk = working();
        talk.reads([opens(Some("m2"), pass(190_000, 10))]);
        let block = |block: Value| whole("call", Some("m2"), Value::Null, json!([block]));
        talk.reads([block(advice.clone()), block(text(said)), block(tool("t2"))]);
        talk.reads([gives("entry", "t2", &LINE.repeat(240)), delta.clone(), stop.clone()]);
        after(&mut talk, &["t2"]).unwrap().1
    };
    assert!(full("The advisor agrees, running it.") < LIMIT);
    assert!(full(&"Migrate the orders table, then backfill the totals column. ".repeat(140)) >= LIMIT);
}

#[test]
fn answers_without_a_name_are_each_their_own() {
    let mut talk = working();
    let usage = |input: u64| json!({ "input_tokens": input, "output_tokens": 10 });
    talk.reads([whole("one", None, usage(180_000), json!([tool("t1")])), gives("e1", "t1", &LINE.repeat(960))]);
    assert!(after(&mut talk, &["t1"]).unwrap().1 >= 192_000);
    talk.does(|codec, out| codec.goes_on(false, out));
    talk.reads([whole("two", None, usage(192_100), json!([tool("t2")])), gives("e2", "t2", "2")]);
    let (entry, tokens) = after(&mut talk, &["t2"]).unwrap();
    assert!(entry == "e2" && tokens < 192_200, "{tokens}: the second read what the first gave back");
}

#[test]
fn an_answer_that_comes_whole_too_late_moves_nothing() {
    for says_first in [false, true] {
        let mut talk = working();
        let mut events = talk.reads(unnamed(&["a"]));
        events.extend(talk.reads([gives("entry", "a", &"a".repeat(16_000))]));
        let there = at("entry", 199_000 + 100 + 4_000);
        assert_eq!(after(&mut talk, &["a"]), there);
        if says_first {
            events.extend(talk.reads([late("text", json!([text("Read the fixture")]))]));
        }
        events.extend(talk.reads([late("whole", json!([tool("a")]))]));
        assert_eq!((stands(&talk), shown(&events)), (there, Some(199_000)));
        // And another process can go back there.
        talk.does(|codec, out| codec.goes_on(true, out));
        let session = Event::Session { id: "s1".into(), resume_at: Some("entry".into()) };
        assert!(talk.reads([result(json!({}))]).contains(&session));
    }
}

#[test]
fn it_waits_for_the_results_of_every_call() {
    let mut talk = working();
    let mut events = talk.reads(unnamed(&["a", "b"]));
    let calls = json!([tool("a"), tool("b")]);
    let lines = [
        gives("entry-a", "a", &"a".repeat(16_000)),
        late("text", json!([text("Read both fixtures")])),
        late("whole", calls),
    ];
    events.extend(talk.reads(lines));
    assert_eq!(after(&mut talk, &["a"]), None);
    assert_eq!(after(&mut talk, &["a", "b"]), None);
    events.extend(talk.reads([gives("entry-b", "b", &"b".repeat(4_000))]));
    assert_eq!((stands(&talk), shown(&events)), (at("entry-b", 199_000 + 100 + 5_000), Some(199_000)));
}

#[test]
fn a_result_between_two_late_parts_of_an_answer_is_of_that_answer() {
    let mut talk = working();
    let mut events = talk.reads(unnamed(&["a", "b"]));
    events.extend(talk.reads([
        gives("entry-a", "a", &"a".repeat(16_000)),
        late("text", json!([text("Read both fixtures")])),
        gives("entry-b", "b", &"b".repeat(4_000)),
        late("whole", json!([tool("b")])),
    ]));
    let there = at("entry-b", 199_000 + 100 + 5_000);
    assert_eq!((after(&mut talk, &["a", "b"]), shown(&events)), (there, Some(199_000)));
}

#[test]
fn a_late_answer_after_which_something_came_is_another_one() {
    let compacted = json!({ "type": "system", "subtype": "compact_boundary", "uuid": "compact",
        "compact_metadata": { "trigger": "auto", "pre_tokens": 199_000 } });
    for between in [gives("entry-x", "x", &"x".repeat(4_000)), opens(None, Value::Null), compacted] {
        let mut talk = working();
        talk.reads(unnamed(&["a"]));
        talk.reads([gives("entry-a", "a", &"a".repeat(16_000))]);
        let events = talk.reads([late("text", json!([text("Read it")])), between, late("whole", json!([tool("a")]))]);
        batch(&mut talk, &["a"]);
        assert_ne!(stands(&talk).map(|(entry, _)| entry).as_deref(), Some("entry-a"));
        assert_eq!(shown(&events), Some(190_000));
    }
}

#[test]
fn a_call_that_comes_whole_names_its_answer() {
    let mut talk = working();
    talk.reads(unnamed(&["a"]));
    talk.reads([gives("entry", "a", &"a".repeat(16_000)), late("whole", json!([tool("a")]))]);
    talk.reads([late("text", json!([text("Read the fixture")]))]);
    assert_eq!(after(&mut talk, &["a"]), at("entry", 199_000 + 100 + 4_000));
    let other = whole("other", Some("msg_other"), json!({ "input_tokens": 190_000 }), json!([text("Something else")]));
    let events = talk.reads([other]);
    assert_eq!((stands(&talk), shown(&events)), (None, Some(190_000)));
}

#[test]
fn a_copy_that_nobody_counted_is_as_full_as_its_first_request_says() {
    let mut talk = Talk::new(&Session { resume: Some("copy".into()), ..Session::default() });
    let prompt = talk.prompt("go on");
    talk.reads([state(&prompt, "started"), init()]);
    let last = json!({ "type": "message", "input_tokens": 29_000, "cache_read_input_tokens": 1_000,
        "output_tokens": 5 });
    let usage = json!({ "input_tokens": 50_000, "output_tokens": 25, "iterations": [pass(20_000, 20), last] });
    let events = talk.reads([whole("a", Some("m1"), usage, json!([text("On it.")]))]);
    assert_eq!(shown(&events), Some(30_000));
}

#[test]
fn it_goes_on_when_the_results_do_not_come() {
    let mut talk = working();
    talk.reads([whole("call", Some("m1"), pass(175_000, 10), json!([tool("t1")]))]);
    assert_eq!((talk.0.waits(), after(&mut talk, &["t1"])), (None, None));
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(1)));
    let (_, told) = talk.does(|codec, out| codec.woken(out));
    assert_eq!((answered(&told), talk.0.waits()), (Some(json!({})), None));
    // It is let go only once.
    assert!(talk.does(|codec, out| codec.goes_on(true, out)).1.is_empty());

    // What stands there waits for the core, however long that takes.
    let mut talk = waiting();
    assert_eq!(talk.0.waits(), None);
    assert!(talk.does(|codec, out| codec.woken(out)).1.is_empty() && stands(&talk).is_some());
}

#[test]
fn it_waits_only_where_a_copy_could_take_over() {
    let usage = || pass(175_000, 10);
    let lines = || [whole("call", Some("m1"), usage(), json!([tool("t1")])), gives("entry", "t1", "1")];
    let mut talk = begun();
    talk.reads(lines());
    assert_eq!((after(&mut talk, &["t1"]), talk.0.is_between()), (None, true), "only for what is added");
    assert_eq!(answered(&talk.does(|codec, out| codec.goes_on(false, out)).1), Some(json!({})));
    assert!(!talk.0.is_between());
    let mut talk = working();
    assert_eq!(after(&mut talk, &["t1"]), None, "nothing was counted");
    talk.reads(lines());
    let helper = json!({ "agent_id": "a1", "tool_calls": [{ "tool_use_id": "t1" }] });
    assert_eq!(runs(&mut talk, "PostToolBatch", helper).1, Some(json!({})), "one of its own agents");
    talk.command(Command::Interrupt);
    assert_eq!(batch(&mut talk, &["t1"]), Some(json!({})), "it was stopped");
}

#[test]
fn what_is_added_between_two_requests_is_taken_when_it_says_so() {
    let mut talk = begun();
    talk.reads([whole("call", Some("m1"), pass(100, 10), json!([tool("t1")])), gives("entry", "t1", "1")]);
    assert_eq!(batch(&mut talk, &["t1"]), None, "it waits for what is added");
    let more = Prompt { text: "Also this.".into(), added: Some(-7), ..Prompt::default() };
    let (events, told) = talk.does(|codec, out| {
        codec.command(Command::Steer(more), out);
        codec.goes_on(false, out);
    });
    let added = told.iter().position(|told| told["type"] == "user").unwrap();
    let goes = told.iter().position(|told| told["type"] == "control_response").unwrap();
    assert!(events.is_empty() && added < goes, "it goes on once it has it: {told:?}");
    let id = told[added]["uuid"].as_str().unwrap();
    assert_eq!(talk.reads([state(id, "queued")]), [], "it only lies there");
    assert_eq!(talk.reads([state(id, "started")]), [Event::Taken(-7)]);
}

#[test]
fn a_turn_ends_for_its_copy_without_a_word() {
    let mut talk = waiting();
    let (_, told) = talk.does(|codec, out| codec.goes_on(true, out));
    let answer = answered(&told).unwrap();
    assert!(answer["continue"] == false && answer["stopReason"].is_string() && !interrupts(&told), "{told:?}");
    let blocked = json!({ "type": "system", "subtype": "informational", "prevent_continuation": true,
        "content": "PostToolBatch operation blocked by hook: Boite goes on" });
    let events = talk.reads([blocked, result(json!({ "terminal_reason": "hook_stopped" }))]);
    assert!(!events.iter().any(|event| matches!(event, Event::Part(_))), "{events:?}");
    assert!(events.contains(&Event::Session { id: "s1".into(), resume_at: Some("entry".into()) }));
    assert_eq!(events.last(), Some(&Event::Done(Outcome::Stopped)));
}

#[test]
fn what_was_added_and_not_read_yet_is_told_to_the_copy() {
    let steer = |added| Command::Steer(Prompt { text: "Also this.".into(), added: Some(added), ..Prompt::default() });
    let mut talk = waiting();
    let sent = [5, 6].map(|added| talk.command(steer(added)).pop().unwrap()["uuid"].as_str().unwrap().to_string());
    let (_, told) = talk.does(|codec, out| codec.goes_on(true, out));
    assert!(interrupts(&told) && answered(&told).unwrap()["continue"] == false, "{told:?}");
    // It says so of one, and ends before it says anything of the other.
    assert_eq!(talk.reads([state(&sent[0], "cancelled")]), [Event::Untold(5)]);
    let events = talk.reads([result(json!({}))]);
    assert!(events.contains(&Event::Untold(6)) && events.last() == Some(&Event::Done(Outcome::Stopped)));
}

#[test]
fn a_person_who_stops_it_there_stops_the_turn() {
    let mut talk = waiting();
    let told = talk.command(Command::Interrupt);
    assert!(interrupts(&told) && answered(&told) == Some(json!({})), "{told:?}");
    assert_eq!(stands(&talk), None);
    assert_eq!(talk.reads([result(json!({}))]).last(), Some(&Event::Done(Outcome::Stopped)));
}

#[test]
fn a_copy_takes_over_when_it_would_sum_up_itself() {
    let full = || {
        let mut talk = working();
        talk.reads([whole("call", Some("m1"), pass(190_000, 10), json!([tool("t1")])), gives("entry", "t1", "1")]);
        assert_eq!(sums_up(&mut talk, "auto"), (vec![], None));
        assert!(talk.0.stands().unwrap().sums_up);
        talk
    };
    let mut talk = full();
    let (_, told) = talk.does(|codec, out| codec.goes_on(true, out));
    assert!(interrupts(&told) && answered(&told) == Some(json!({ "decision": "block" })), "{told:?}");
    assert_eq!(talk.reads([result(json!({}))]).last(), Some(&Event::Done(Outcome::Stopped)));

    let mut talk = full();
    let (_, told) = talk.does(|codec, out| codec.goes_on(false, out));
    assert!(!interrupts(&told) && answered(&told) == Some(json!({})), "{told:?}");
}

#[test]
fn it_may_sum_up_early_by_itself() {
    let filled = |tokens: u64| {
        let mut talk = working();
        talk.reads([whole("call", Some("m1"), pass(tokens, 10), json!([tool("t1")])), gives("entry", "t1", "1")]);
        talk
    };
    let (events, answer) = sums_up(&mut filled(170_000), "auto");
    let [Event::SumsUpEarly(why)] = &events[..] else { panic!("{events:?}") };
    let says = ["trigger auto", "of a 200000 threshold", "no background copy of its own"];
    assert!(says.iter().all(|says| why.contains(says)) && answer == Some(json!({})), "{why}");
    assert!(matches!(&sums_up(&mut filled(190_000), "precompute").0[..], [Event::SumsUpEarly(_)]));
    assert_eq!(sums_up(&mut filled(190_000), "manual"), (vec![], Some(json!({}))));
}
