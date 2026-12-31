use super::*;
use crate::{
    said::{
        checked::Times,
        talk::{AGENT, MOCHI, Talk, call, compaction, shapes, shown, text},
    },
    store::Store,
};
use api::{ThreadId, mochis::PassStatus};
use serde_json::{Value, json};

const ROUTINE: Option<&str> = Some("routine");

/// Times that a mochi woke for nothing, one after the other, each with what it says.
fn wakes(talk: Talk, said: &[(&str, &str, i64)]) -> Talk {
    said.iter().fold(talk, |talk, (name, why, at)| {
        let answer = [call(name), text(&format!("[quiet] {why}"))];
        let talk = talk.turn(name, ROUTINE, &json!({ "quiet": true, "finishedAt": 180_000.max(at + 2) }));
        talk.says(name, "system", *at, &[text("Check.")]).says(name, "assistant", at + 1, &answer)
    })
}

fn all(shapes: &Shapes, count: usize) -> Vec<Shape> {
    (0..count).map(|item| shapes.shape(item)).collect()
}

const LINE: Shape = Shape::Quiet { open: false };

#[test]
fn attempts_that_fail_in_a_row_are_one_card() {
    let fails = |talk: Talk, name: &str, why: &str| {
        let talk =
            talk.turn(name, Some("resume"), &json!({ "status": "error" })).says(name, "system", 0, &[text("Go on")]);
        talk.says(name, "assistant", 0, &[json!({ "type": "error", "message": why })])
    };
    let open = fails(fails(Talk::default(), "a", "Down"), "b", "Still down").turn("c", Some("resume"), &json!({}));
    let open = open.says("c", "system", 0, &[text("Go on")]).says("c", "assistant", 0, &[text("Done")]);
    let open = fails(open, "d", "Down").open();
    let folded = shapes(&open, AGENT, &[]);
    assert_eq!(all(&folded, 4), [Shape::Gone, Shape::Gone, Shape::Gone, Shape::Failed(0)]);
    assert_eq!(all(&folded, 8)[4..], [Shape::Whole; 4], "one alone stays as it is");
    let told: Vec<_> = folded.attempts(&open, 0..4).into_iter().map(|(_, why)| why).collect();
    assert_eq!(told, ["Down", "Still down"]);

    // One that only kept the cache warm failed as well: it is its own line, and hides none of them.
    let warm = |talk: Talk| {
        let talk = talk.turn("warm", Some("keepalive"), &json!({ "status": "error" }));
        talk.says("warm", "assistant", 0, &[json!({ "type": "error", "message": "Down" })])
    };
    let open = warm(fails(fails(Talk::default(), "a", "Down"), "b", "Still down")).open();
    let folded = all(&shapes(&open, AGENT, &[]), 5);
    assert_eq!(folded, [Shape::Gone, Shape::Gone, Shape::Gone, Shape::Failed(0), Shape::Warm(1)]);
}

#[test]
fn an_attempt_that_did_something_first_joins_the_others() {
    let error = |why: &str| json!({ "type": "error", "message": why });
    let fails = |talk: Talk, name: &str, parts: &[Value]| {
        talk.turn(name, Some("resume"), &json!({ "status": "error" })).says(name, "assistant", 0, parts)
    };
    let talk = fails(Talk::default(), "a", &[error("Down")]);
    // Its step and its end are of one message, or of two.
    let talk = fails(talk, "b", &[call("c1"), error("Still down")]);
    let talk = fails(talk, "c", &[call("c2")]).says("c", "assistant", 0, &[error("Down again")]);
    let turn = talk.id("b");
    let open = talk.open();
    let closed = shapes(&open, MOCHI, &[]);
    assert_eq!(all(&closed, 4), [Shape::Gone, Shape::Gone, Shape::Gone, Shape::Failed(0)]);
    let told: Vec<_> = closed.attempts(&open, 0..4).into_iter().map(|(_, why)| why).collect();
    assert_eq!(told, ["Down", "Still down", "Down again"]);
    // Whose steps are open is on its own.
    assert_eq!(all(&shapes(&open, MOCHI, &[Fold::Steps(turn)]), 2), [Shape::Whole; 2]);
}

#[test]
fn a_wake_for_nothing_is_a_line_that_opens_it() {
    let talk = wakes(Talk::default(), &[("r", "4 issues", 1)]).turn("n", None, &json!({}));
    let turn = talk.id("r");
    let open = talk.says("n", "user", 3, &[text("Thanks")]).open();
    let closed = shapes(&open, MOCHI, &[]);
    assert_eq!(all(&closed, 3), [LINE, Shape::Gone, Shape::Whole]);
    assert_eq!((&*closed.rows(0)[0].reason, closed.rows(0)[0].times), ("4 issues", Times::Once));
    assert_eq!(closed.over(&open, 1, Some(0)), [Fold::Quiet(turn)]);
    let opened = shapes(&open, MOCHI, &closed.over(&open, 1, None));
    assert_eq!(all(&opened, 3), [Shape::Quiet { open: true }, Shape::Whole, Shape::Whole]);
    assert_eq!(shown(&open, &opened)[1], ["r", "[quiet] 4 issues"]);
}

/// What was recorded before the core said which turns are quiet has no word of it.
#[test]
fn the_history_of_a_mochi_folds_as_what_comes_now_does() {
    let kinds = ["routine", "event", "coordination", "delegation", "pull-request", "background"];
    let talk = kinds.iter().fold(Talk::default(), |talk, kind| {
        let talk = talk.turn(kind, Some(kind), &json!({})).says(kind, "system", 0, &[text("Woken up")]);
        talk.says(kind, "assistant", 0, &[text("[quiet] seen")])
    });
    let open = talk.open();
    let folded = shapes(&open, MOCHI, &[]);
    assert_eq!(folded.count(0), 1);
    assert_eq!(folded.rows(0)[0].times, Times::Same(6));
    assert_eq!(shapes(&open, AGENT, &[]).count(0), 12, "elsewhere it is a word like any other");
}

#[test]
fn quiet_wakes_in_a_row_share_a_line_that_opens_on_each() {
    let said = [("a", "inbox empty", 10), ("b", "inbox empty", 20), ("c", "inbox empty", 30)];
    let talk = wakes(Talk::default(), &said);
    let ids = ["a", "b", "c"].map(|name| talk.id(name));
    let open = talk.open();
    let folded = shapes(&open, MOCHI, &[]);
    assert_eq!(all(&folded, 6), [LINE, Shape::Gone, Shape::Gone, Shape::Gone, Shape::Gone, Shape::Gone]);
    let row = &folded.rows(0)[0];
    assert_eq!((row.fold, row.times, row.at), (Fold::Series(ids[0]), Times::Same(3), 30));
    assert_eq!(folded.members(ids[1]), ids);

    // Opened, it stands over a line for each, and each opens.
    let opened = shapes(&open, MOCHI, &[Fold::Series(ids[1]), Fold::Quiet(ids[1])]);
    assert_eq!(
        opened.rows(0).iter().map(|row| row.fold).collect::<Vec<_>>(),
        [Fold::Series(ids[0]), Fold::Quiet(ids[0])]
    );
    let whole = Shape::Quiet { open: true };
    assert_eq!(all(&opened, 6), [LINE, Shape::Gone, whole, Shape::Whole, LINE, Shape::Gone]);
    let folds = folded.over(&open, 3, None);
    assert!(folds.contains(&Fold::Series(ids[1])) && folds.contains(&Fold::Quiet(ids[1])));

    let open =
        wakes(Talk::default(), &[("a", "inbox empty", 10), ("b", "CI green", 20), ("c", "1 letter read", 30)]).open();
    let row = &shapes(&open, MOCHI, &[]).rows(0)[0].clone();
    assert_eq!((&*row.reason, row.times), ("1 letter read", Times::Last(3)));
}

#[test]
fn anything_between_two_wakes_parts_them() {
    let (one, two) = (("a", "same", 10), ("b", "same", 20));
    let talk = wakes(Talk::default(), &[one]).turn("u", None, &json!({})).says("u", "user", 15, &[text("Anything?")]);
    let open = wakes(talk, &[two]).open();
    assert_eq!(all(&shapes(&open, MOCHI, &[]), 5), [LINE, Shape::Gone, Shape::Whole, LINE, Shape::Gone]);

    // So does one whose silence the core refused.
    let talk = wakes(Talk::default(), &[one]).turn("r", ROUTINE, &json!({ "quiet": false }));
    let open = wakes(talk.says("r", "assistant", 15, &[text("[quiet] same")]), &[two]).open();
    assert_eq!(all(&shapes(&open, MOCHI, &[]), 5), [LINE, Shape::Gone, Shape::Whole, LINE, Shape::Gone]);
}

#[test]
fn a_line_filed_under_a_wake_that_is_over_stays_in_sight() {
    let of = |at: i64, part: Value| {
        let talk = wakes(Talk::default(), &[("a", "same", 10)]).says("a", "system", at, &[part]);
        let open = wakes(talk, &[("b", "same", 200_000)]).open();
        let shapes = shapes(&open, MOCHI, &[]);
        // No line of a turn stands under it while the wake is folded.
        assert!(shapes.under.values().all(|under| under.at != Some(open.messages[2].head.id)));
        shapes.shape(2)
    };
    assert_eq!(of(180_000, text("Skipped: today's turns cost $5.")), Shape::Whole);
    assert_eq!(of(11, text("Skipped: today's turns cost $5.")), Shape::Gone, "it came while the wake went on");
    let anew = json!({ "type": "text", "text": "New", "newConversation": { "by": "mochi" } });
    assert_eq!(of(180_000, anew), Shape::Gone, "that is no news");
}

#[test]
fn a_series_over_midnight_is_of_the_day_of_its_last() {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap().and_hms_opt(0, 0, 0).unwrap();
    let midnight = day.and_local_timezone(chrono::Local).unwrap().timestamp_millis();
    let talk = wakes(Talk::default(), &[("a", "CI", midnight - 1000), ("b", "CI", midnight + 1000)]);
    let turn = talk.id("a");
    let open = talk.open();
    let folded = shapes(&open, MOCHI, &[]);
    assert_eq!((folded.time(&open, 0).0, folded.rows(0)[0].is_dated), (midnight + 1000, true));
    let opened = shapes(&open, MOCHI, &[Fold::Series(turn)]);
    assert_eq!((opened.time(&open, 0).0, opened.rows(0)[0].is_dated), (midnight - 1000, false));
    assert_eq!((opened.time(&open, 2).0, opened.before(2).map(|at| at.0)), (midnight + 1000, Some(midnight - 1000)));
}

#[test]
fn an_open_series_stays_open_as_older_wakes_come_and_the_first_go() {
    let said = ["a", "b", "c", "d"].map(|name| (name, "CI", 0));
    let talk = wakes(Talk::default(), &said);
    let ids = ["b", "c", "d"].map(|name| Fold::Series(talk.id(name)));
    let mut open = talk.open();
    assert_eq!(shapes(&open, MOCHI, &ids).count(0), 4);
    open.messages.drain(..4);
    assert_eq!(shapes(&open, MOCHI, &ids).count(0), 2);
}

#[test]
fn a_summary_made_between_two_turns_is_on_the_line_of_the_first() {
    let part = |pre, post| serde_json::from_value(compaction(pre, post)).ok().as_ref().and_then(summary).unwrap();
    let auto = json!({ "execution": { "automatic": true } });
    let failed = json!({ "status": "error", "execution": { "automatic": true } });
    let error = json!({ "type": "error", "message": "failed" });
    let counted = compaction(Some(76_000), Some(9_700));
    let sums = |talk: Talk, name: &str, more: &Value, part: Option<&Value>| {
        let talk = talk.turn(name, Some("compact"), more).says(name, "system", 0, &[text("/compact")]);
        part.into_iter().fold(talk, |talk, part| talk.says(name, "assistant", 0, std::slice::from_ref(part)))
    };
    let talk = Talk::default().turn("a", None, &json!({})).says("a", "assistant", 0, &[text("one")]);
    let turn = talk.id("a");
    let talk = sums(sums(talk, "k", &auto, Some(&counted)), "n", &auto, None);
    let talk = sums(sums(talk, "f", &failed, Some(&error)), "m", &json!({}), Some(&counted));
    let mut open = talk.open();
    let folded = shapes(&open, AGENT, &[]);
    // What came of the one that failed and of the one that the person asked for stays in view.
    let said = [vec![Shape::Whole], vec![Shape::Gone; 4], vec![Shape::Whole, Shape::Gone, Shape::Whole]];
    assert_eq!(all(&folded, 8), said.concat());
    let summaries = &folded.under(turn).unwrap().summaries;
    assert_eq!(*summaries, [part(Some(76_000), Some(9_700)), part(None, None)]);
    open.messages.remove(0);
    assert!(shapes(&open, AGENT, &[]).shows(1), "with nothing before it, it stays where it is");
}

#[test]
fn nobody_reads_what_the_core_wrote_for_a_summary() {
    let of = |more: &Value, wave: bool| {
        let talk = Talk::default().turn("a", None, &json!({})).says("a", "assistant", 0, &[text("one")]);
        let talk = talk.turn("k", Some("compact"), more).says("k", "system", 0, &[text("/compact")]);
        let open = talk.open();
        let how = How { reads: AGENT, folds: &HashSet::new(), pass: None, wave };
        let shapes = Shapes::of(&open, &how, Shapes::default());
        assert!(!shapes.draws(&open, 1, 0) || shapes.shape(1) == Shape::Summed, "it shows with {more}");
        assert_eq!(shapes.ends(&open.messages[1]), shapes.shape(1) == Shape::Whole, "only a failed one has a foot");
        assert_eq!(
            compacts::waits(&open),
            more["status"] == "queued",
            "the end of the conversation says that it waits"
        );
        shapes.shape(1)
    };
    for wave in [false, true] {
        assert_eq!(of(&json!({ "status": "running", "finishedAt": null }), wave), Shape::Gone, "its line goes on");
        assert_eq!(of(&json!({ "status": "queued", "startedAt": null, "finishedAt": null }), wave), Shape::Gone);
        assert_eq!(of(&json!({}), wave), Shape::Summed, "its agent says nothing of it");
        assert_eq!(of(&json!({ "status": "stopped" }), wave), Shape::Summed);
        assert_eq!(of(&json!({ "status": "error", "error": "No room" }), wave), Shape::Whole, "it says why");
    }
    // Its agent says so in words alone, or the core had it done by itself and the turn before has no line but its wave.
    let of = |more: &Value, said: &Value| {
        let talk = Talk::default().turn("a", None, &json!({})).says("a", "assistant", 0, &[text("one")]);
        let talk = talk.turn("k", Some("compact"), more).says("k", "system", 0, &[text("/compact")]);
        let open = talk.says("k", "assistant", 0, std::slice::from_ref(said)).open();
        let how = How { reads: AGENT, folds: &HashSet::new(), pass: None, wave: true };
        all(&Shapes::of(&open, &how, Shapes::default()), 3)
    };
    assert_eq!(of(&json!({}), &text("Compacted.")), [Shape::Whole, Shape::Summed, Shape::Whole]);
    let auto = json!({ "execution": { "automatic": true } });
    assert_eq!(of(&auto, &compaction(Some(9), Some(3))), [Shape::Whole, Shape::Gone, Shape::Whole]);
}

#[test]
fn a_command_of_the_person_comes_after_a_turn_and_a_summary_does_not() {
    let newest = |then: &dyn Fn(Talk) -> Talk, name: &str| {
        let talk = then(Talk::default().turn("a", None, &json!({})).says("a", "assistant", 0, &[text("one")]));
        let id = talk.id(name);
        shapes(&talk.open(), AGENT, &[]).newest() == Some(id)
    };
    let made = [compaction(Some(9), Some(3))];
    let sums = |talk: Talk| talk.turn("k", Some("compact"), &json!({})).says("k", "assistant", 0, &made);
    assert!(newest(&sums, "a"));
    let mut ran = call("c");
    ran["userRun"] = json!({});
    let runs = |talk: Talk| talk.turn("r", None, &json!({})).says("r", "user", 0, std::slice::from_ref(&ran));
    assert!(newest(&runs, "r"));
}

#[test]
fn a_summary_goes_on_until_what_came_of_it_stands_there() {
    let goes_on = |said: &[Value]| {
        let running = json!({ "status": "running", "startedAt": 5, "finishedAt": null });
        let talk = Talk::default().turn("k", Some("compact"), &running).says("k", "system", 0, &[text("/compact")]);
        let open = talk.says("k", "assistant", 0, said).open();
        compacts::since(&Store::default(), &open, &open.turns[0]).is_some()
    };
    let notice = json!({ "type": "notice", "notice": "info", "detail": "It begins" });
    assert!(goes_on(&[]) && goes_on(&[text("One moment.")]) && goes_on(&[notice]));
    assert!(!goes_on(&[compaction(Some(9), Some(3))]), "both lines are there until its turn ends");
}

#[test]
fn the_line_of_a_turn_says_what_was_summarized_in_its_steps() {
    let made = compaction(Some(9), Some(3));
    let said = [text("Reading."), call("c1"), made.clone(), call("c2"), text("Pushed.")];
    let talk = Talk::default().turn("w", None, &json!({})).says("w", "assistant", 0, &said);
    let turn = talk.id("w");
    let open = talk.open();
    let told = |folds: &[Fold]| shapes(&open, AGENT, folds).under(turn).unwrap().summaries.len();
    assert_eq!((told(&[]), told(&[Fold::Steps(turn)])), (1, 0));

    let quiet = |talk: Talk, name: &str| {
        let talk = talk.turn(name, ROUTINE, &json!({ "quiet": true }));
        talk.says(name, "assistant", 0, &[made.clone(), text("[quiet] same")])
    };
    let open = quiet(quiet(Talk::default(), "a"), "b").open();
    assert_eq!(shapes(&open, MOCHI, &[]).rows(0)[0].summaries.len(), 2);
}

#[test]
fn a_look_back_marks_the_last_answer_before_it() {
    let ends = |at: i64| json!({ "finishedAt": at });
    let talk = Talk::default().turn("a", None, &ends(100)).turn("b", None, &ends(200));
    let talk = talk.turn("q", ROUTINE, &json!({ "finishedAt": 250, "quiet": true })).turn("c", None, &ends(400));
    let talk =
        ["a", "b", "q", "c"].iter().fold(talk, |talk, name| talk.says(name, "assistant", 0, &[text("[quiet] x")]));
    let wanted = talk.id("b");
    let open = talk.open();
    let marked = |at: i64| {
        let pass = Pass { thread_id: ThreadId::new(), status: PassStatus::Done, summary: None, at: Time(at) };
        let how = How { reads: MOCHI, folds: &HashSet::new(), pass: Some(&pass), wave: false };
        let shapes = Shapes::of(&open, &how, Shapes::default());
        shapes.under.iter().filter(|(_, under)| under.pass.is_some()).map(|(turn, _)| *turn).collect::<Vec<_>>()
    };
    assert_eq!((marked(300), marked(50)), (vec![wanted], vec![]));
}

#[test]
fn a_finished_turn_is_read_once() {
    let talk = Talk::default().turn("w", None, &json!({})).says("w", "assistant", 0, &[call("c"), text("Done.")]);
    let turn = talk.id("w");
    let mut open = talk.open();
    let once = shapes(&open, AGENT, &[]);
    let read = once.read[&turn].1.clone();
    let folds = HashSet::from([Fold::Steps(turn)]);
    let how = How { reads: AGENT, folds: &folds, pass: None, wave: false };
    let again = Shapes::of(&open, &how, once);
    assert!(Rc::ptr_eq(&read, &again.read[&turn].1), "opening it reads nothing");
    let more = Talk::default().says("w", "assistant", 0, &[text("Looking."), call("d")]).messages;
    open.messages.splice(
        0..0,
        more.into_iter().map(|mut message| {
            message.head.turn_id = turn;
            message
        }),
    );
    let whole = Shapes::of(&open, &How { folds: &HashSet::new(), ..how }, again);
    assert_eq!(shown(&open, &whole), [["Done."]], "a page brought more of it");
}

#[test]
fn a_wave_stands_for_the_steps() {
    let talk = Talk::default().turn("w", None, &json!({})).says("w", "assistant", 0, &[call("c"), text("Done.")]);
    let turn = talk.id("w");
    let open = talk.open();
    let how = How { reads: AGENT, folds: &HashSet::new(), pass: None, wave: true };
    let shapes = Shapes::of(&open, &how, Shapes::default());
    assert_eq!(shown(&open, &shapes), [["c", "Done."]]);
    let under = shapes.under(turn).unwrap();
    assert_eq!((under.at, under.steps), (Some(open.messages[0].head.id), None));
}
