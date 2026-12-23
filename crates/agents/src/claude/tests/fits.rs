//! What it confirms before a prompt goes to it: the limit it was started with, and the fast mode.

use super::*;

/// One of its own for each test, for what is learned of a version outlives a process.
fn limited(program: &str, tokens: u64) -> Session {
    Session { program: program.into(), ..super::limited(tokens) }
}

/// A process that starts: the window it is told, what it is asked about it, and what the log says.
fn starts(session: &Session) -> (Talk, Option<u64>, Option<String>, Vec<Event>) {
    let mut out = Out::default();
    let talk = Talk(Protocol::Claude.open(session, &mut out));
    let asked = out.stdin.lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
    let asked = asked.filter(|asked| asked["request"]["subtype"] == "get_context_usage").collect::<Vec<_>>();
    let args = launch(session).args;
    let settings = &args[args.iter().position(|arg| arg == "--settings").unwrap() + 1];
    let window = serde_json::from_str::<Value>(settings).unwrap()["autoCompactWindow"].as_u64();
    (talk, window, asked.first().map(|asked| asked["request_id"].as_str().unwrap().into()), out.events)
}

/// It sums up at that many tokens, if it says so at all.
fn answer(id: &str, threshold: Option<u64>) -> Value {
    let said = json!({ "autoCompactThreshold": threshold, "isAutoCompactEnabled": true, "rawMaxTokens": 1_000_000 });
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": said } })
}

/// A program that keeps so much free: what it is started with, and whether it is fit then.
fn tries(session: &Session, free: u64) -> (Option<u64>, Option<bool>) {
    let (mut talk, window, asked, _) = starts(session);
    let Some(asked) = asked else { return (window, talk.0.is_fit()) };
    assert_eq!(talk.0.is_fit(), None, "it has not said so yet");
    talk.reads([answer("another", Some(1)), answer(&asked, window.map(|window| window - free))]);
    (window, talk.0.is_fit())
}

#[test]
fn what_it_keeps_free_is_learned_once() {
    let session = limited("keeps less", 200_000);
    assert_eq!(tries(&session, 20_000), (Some(233_000), Some(false)));
    assert_eq!(tries(&session, 20_000), (Some(220_000), Some(true)));
    assert_eq!(tries(&limited("keeps less", 300_000), 20_000), (Some(320_000), Some(true)), "for every limit");
    assert_eq!(tries(&limited("keeps as much", 200_000), 33_000), (Some(233_000), Some(true)));
    // The next version keeps something else.
    assert_eq!(tries(&limited("keeps less", 300_000), 25_000), (Some(320_000), Some(false)));
    assert_eq!(tries(&limited("keeps less", 300_000), 25_000), (Some(325_000), Some(true)));
}

#[test]
fn a_limit_that_it_cannot_have_is_left_to_it() {
    let session = limited("stands still", 200_000);
    for window in [233_000, 266_000] {
        let (mut talk, told, asked, _) = starts(&session);
        talk.reads([answer(&asked.unwrap(), Some(167_000))]);
        assert_eq!((told, talk.0.is_fit()), (Some(window), Some(false)));
    }
    let (talk, window, asked, events) = starts(&session);
    assert_eq!((window, asked, talk.0.is_fit()), (None, None, Some(true)));
    let why = "claude: native compaction cannot use the exact 200000-token threshold (the CLI reports 167000 tokens \
        instead of 200000); keeping the native policy and between-turn fallback";
    assert_eq!(events, [Event::Warning(why.into())]);

    let session = limited("says nothing", 200_000);
    let (mut talk, _, asked, _) = starts(&session);
    talk.reads([answer(&asked.unwrap(), None)]);
    assert_eq!(talk.0.is_fit(), Some(false));
    let warns = |session: &Session, why: &str| {
        let (_, window, _, events) = starts(session);
        assert!(matches!(&events[..], [Event::Warning(said)] if window.is_none() && said.contains(why)), "{events:?}");
    };
    warns(&session, "(the CLI did not report a usable native threshold and window)");
    warns(&limited("any", 990_000), "(the required native window 1023000 is outside 100000..1000000)");
}

#[test]
fn a_limit_is_checked_again_with_another_model() {
    let one = Session { model: Some("claude-sonnet-5-6".into()), ..limited("depends on it", 200_000) };
    let other = Session { model: Some("claude-haiku-5-5".into()), ..one.clone() };
    let (mut talk, _, asked, _) = starts(&one);
    talk.reads([answer(&asked.unwrap(), Some(200_000))]);
    let (_, sent) = talk.does(|codec, out| assert!(codec.adapt(&one, &other, out)));
    let subtypes = sent.iter().map(|sent| sent["request"]["subtype"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!((subtypes, talk.0.is_fit()), (vec!["set_model", "get_context_usage"], None));
    talk.reads([answer(sent[1]["request_id"].as_str().unwrap(), Some(190_000))]);
    assert_eq!(talk.0.is_fit(), Some(false));
    assert_eq!(starts(&other).1, Some(243_000), "the next one is for that model");
    assert_eq!(starts(&one).1, Some(233_000));

    // One that no window has may be had with another model.
    let (mut talk, ..) = starts(&Session { compaction: super::limited(990_000).compaction, ..one.clone() });
    let (from, to) = (Session { model: None, ..one.clone() }, one);
    talk.does(|codec, out| assert!(!codec.adapt(&from, &to, out)));
}

#[test]
fn a_new_limit_waits_for_what_runs_beside() {
    let (slow, limited) = (Session::default(), super::limited(200_000));
    let mut talk = Talk::new(&slow);
    talk.does(|codec, out| assert!(!codec.adapt(&slow, &limited, out) && !codec.adapt(&limited, &slow, out)));
    talk.reads([beside()]);
    let (events, _) = talk.does(|codec, out| assert!(codec.adapt(&slow, &limited, out)));
    assert!(matches!(&events[..], [Event::Warning(why)] if why.contains("wait for active and background work")));
    assert_eq!(talk.0.is_fit(), Some(false), "for the prompt that finds nothing running beside");
}

fn beside() -> Value {
    json!({ "type": "system", "subtype": "background_tasks_changed",
        "tasks": [{ "task_id": "b1", "task_type": "local_bash", "description": "the build" }] })
}

#[test]
fn another_process_is_fast_only_when_this_one_refuses() {
    let slow = Session::default();
    let fast = Session { speed: Some("fast".into()), ..slow.clone() };
    let goes = |talk: &mut Talk, from: &Session, to: &Session| {
        let (_, sent) = talk.does(|codec, out| assert!(codec.adapt(from, to, out)));
        let asked = sent.iter().find(|sent| sent["request"]["subtype"] == "apply_flag_settings").unwrap();
        assert_eq!(asked["request"]["settings"]["fastMode"], to.speed.is_some());
        asked["request_id"].as_str().unwrap().to_string()
    };
    let says = |talk: &mut Talk, id: &str, subtype: &str| {
        let response = json!({ "subtype": subtype, "request_id": id, "error": "no" });
        talk.reads([json!({ "type": "control_response", "response": response })]);
        talk.0.is_fit()
    };
    let mut talk = Talk::new(&slow);
    let id = goes(&mut talk, &slow, &fast);
    assert_eq!(talk.0.is_fit(), None);
    assert_eq!(says(&mut talk, &id, "success"), Some(true));
    // Its next model may have dropped it.
    goes(&mut talk, &fast, &Session { model: Some("claude-fable-5-2".into()), ..fast.clone() });
    assert_eq!(talk.0.is_fit(), None);

    let mut talk = Talk::new(&slow);
    let id = goes(&mut talk, &slow, &fast);
    assert_eq!(says(&mut talk, &id, "error"), Some(false));
    goes(&mut Talk::new(&fast), &fast, &slow);

    // What it left running would go with it.
    let mut talk = Talk::new(&slow);
    talk.reads([beside()]);
    let id = goes(&mut talk, &slow, &fast);
    assert_eq!(says(&mut talk, &id, "error"), Some(true));
}
