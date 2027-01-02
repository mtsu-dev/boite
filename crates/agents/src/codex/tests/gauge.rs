//! What the window of a conversation holds, around the summaries that Codex does not count.

use super::*;
use api::threads::Context;

/// A count: what the conversation used, and what its last request did. Without a request it is an estimate.
fn count(turn: &str, total: u64, last: u64, is_request: bool) -> Value {
    let input = |tokens: u64| if is_request { json!({ "inputTokens": tokens }) } else { json!({}) };
    let mut said = input(last);
    said["totalTokens"] = last.into();
    let usage = json!({ "total": { "inputTokens": total }, "last": said, "modelContextWindow": 200 });
    notice("thread/tokenUsage/updated", json!({ "threadId": "t", "turnId": turn, "tokenUsage": usage }))
}

fn item(method: &str) -> Value {
    notice(method, json!({ "item": { "type": "contextCompaction", "id": "c" } }))
}

fn begins(turn: &str) -> Value {
    notice("turn/started", json!({ "turn": { "id": turn } }))
}

/// How full the window is said to be, one after the other.
fn sizes(events: &[Event]) -> Vec<u64> {
    let size = |event: &Event| if let Event::Context { tokens, .. } = event { Some(*tokens) } else { None };
    events.iter().filter_map(size).collect()
}

/// A conversation that used 95 tokens, and that was then summed up with what comes `inside`.
fn summed(inside: impl IntoIterator<Item = Value>) -> (Talk, Vec<Event>) {
    let mut talk = Talk::running(Session::default());
    assert_eq!(sizes(&talk.hear([count("u", 95, 95, true)]).0), [95]);
    talk.hear([item("item/started")]);
    talk.hear(inside);
    let (events, _) = talk.hear([item("item/completed")]);
    (talk, events)
}

/// Another process, which knows what the conversation keeps.
fn next(billed: Option<u64>) -> Talk {
    let measured = Context { window: Some(200), pending: Some(true), before: Some(95), billed, ..Context::default() };
    Talk::running(Session { measured: Some(measured), ..Session::default() })
}

fn part(events: &[Event]) -> (Option<u64>, Option<u64>) {
    let shown = |event: &Event| match event {
        Event::Part(part) => match part.0 {
            Part::Compaction { pre_tokens, post_tokens, .. } => Some((pre_tokens, post_tokens)),
            _ => None,
        },
        _ => None,
    };
    events.iter().find_map(shown).unwrap()
}

#[test]
fn a_summary_nobody_counted_leaves_the_size_open() {
    // Codex says nothing, bills the request of the summary, or bills it in what looks like an estimate.
    for (inside, sum) in [(vec![], 95), (vec![count("u", 175, 80, true)], 175), (vec![count("u", 175, 80, false)], 175)]
    {
        let (mut talk, events) = summed(inside.clone());
        assert_eq!(part(&events), (Some(95), None), "{inside:?}");
        assert_eq!(events[1..], [Event::Billed(sum)], "{inside:?}");
        // What came before comes again, in this process and in the next one.
        let again = || inside.iter().cloned().chain([count("u", sum, 95, true)]);
        assert!(sizes(&talk.hear(again()).0).is_empty(), "{inside:?}");
        let mut next = next(Some(sum));
        assert!(sizes(&next.hear([count("u", sum, 95, true)]).0).is_empty(), "{inside:?}");
        // A request does tell, however large it is.
        for talk in [&mut talk, &mut next] {
            assert_eq!(sizes(&talk.hear([count("u", sum + 110, 110, true)]).0), [110], "{inside:?}");
            assert!(sizes(&talk.hear([count("u", sum, 95, true)]).0).is_empty(), "sent again: {inside:?}");
        }
    }
}

#[test]
fn an_estimate_counts_the_summary() {
    let (mut talk, events) = summed([count("u", 175, 80, true), count("u", 175, 40, false)]);
    assert_eq!((part(&events), events.len()), ((Some(95), Some(40)), 1), "{events:?}");
    assert_eq!(sizes(&talk.hear([count("u", 225, 50, true)]).0), [50]);
    // The last one is the size.
    let (_, events) = summed([count("u", 95, 40, false), count("u", 95, 30, false)]);
    assert_eq!(part(&events), (Some(95), Some(30)));
}

#[test]
fn a_late_count_is_of_what_was_summed_up() {
    let (mut talk, _) = summed([]);
    talk.hear([over("completed", Value::Null)]);
    talk.tell(prompt("more"));
    talk.hear([begins("v")]);
    assert!(sizes(&talk.hear([count("old", 195, 100, true)]).0).is_empty());
    assert_eq!(sizes(&talk.hear([count("v", 295, 100, true)]).0), [100]);
}

#[test]
fn a_second_summary_names_no_size_from_before_the_first() {
    let (mut talk, _) = summed([]);
    let (events, _) = talk.hear([item("item/started"), item("item/completed")]);
    assert_eq!(part(&events), (None, None));
    // The count that Codex sends again is still known by the size before both.
    assert!(sizes(&next(None).hear([count("u", 95, 95, true)]).0).is_empty());
    assert_eq!(sizes(&next(None).hear([count("u", 145, 50, true)]).0), [50]);
}

#[test]
fn what_is_counted_after_the_end_is_of_that_turn() {
    let mut talk = Talk::running(Session::default());
    talk.hear([count("u", 95, 95, true), over("completed", Value::Null)]);
    let (events, _) = talk.hear([count("u", 155, 60, true), count("u", 155, 60, true)]);
    let late = |tokens: u64| Event::Late(Usage { input_tokens: tokens, ..Usage::default() });
    assert_eq!(events.iter().filter(|event| matches!(event, Event::Late(_))).collect::<Vec<_>>(), [&late(60)]);
    assert_eq!(sizes(&events), [60, 60]);
    talk.tell(prompt("more"));
    talk.hear([begins("v")]);
    assert_eq!(talk.hear([count("u", 160, 5, true)]).0[0], late(5));
    // Nor does it always say the sum.
    let last = json!({ "inputTokens": 8, "cachedInputTokens": 2, "outputTokens": 1 });
    let usage = json!({ "threadId": "t", "turnId": "v", "tokenUsage": { "last": last } });
    assert_eq!(sizes(&talk.hear([notice("thread/tokenUsage/updated", usage)]).0), [9]);
}

/// Codex says it again as it goes on with a conversation, and not always of which turn it was.
#[test]
fn a_count_that_names_no_turn_is_of_none() {
    let counts = |input: u64| json!({ "inputTokens": input, "cachedInputTokens": 0, "outputTokens": 0 });
    let used = |turn: Value, total: u64, last: u64| {
        let usage = json!({ "total": counts(total), "last": counts(last) });
        notice("thread/tokenUsage/updated", json!({ "threadId": "t", "turnId": turn, "tokenUsage": usage }))
    };
    let mut talk = Talk::running(Session::default());
    let (events, _) = talk.hear([used(Value::Null, 900, 900), used(json!("u"), 980, 80)]);
    let usage = |event: &Event| if let Event::Usage(usage) = event { Some(usage.input_tokens) } else { None };
    assert_eq!(events.iter().filter_map(usage).collect::<Vec<_>>(), [80]);
}
