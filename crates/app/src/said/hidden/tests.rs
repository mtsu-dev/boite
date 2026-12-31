use super::*;
use crate::{
    runs::Fold,
    said::talk::{AGENT, MOCHI, Talk, call, compaction, framed, shapes, shown, text},
};
use serde_json::{Value, json};

const MINE: Option<&str> = None;

fn live() -> Value {
    json!({ "status": "running", "finishedAt": null })
}

fn quiet_in(operation: Option<&str>, more: &Value, said: &[(&str, &[Value])], reads: Reads) -> Option<String> {
    let talk = said
        .iter()
        .fold(Talk::default().turn("r", operation, more), |talk, (role, parts)| talk.says("r", role, 1, parts));
    read(&talk.turns[0], &talk.messages.iter().collect::<Vec<_>>(), reads).quiet
}

fn quiet_of(operation: Option<&str>, more: &Value, said: &[(&str, &[Value])]) -> Option<String> {
    quiet_in(operation, more, said, MOCHI)
}

fn answers(operation: Option<&str>, more: &Value, said: &str) -> Option<String> {
    quiet_of(operation, more, &[("assistant", &[call("x"), text(said)])])
}

fn talk(more: &Value, said: &[(&str, &[Value])], reads: Reads) -> Vec<Vec<String>> {
    let talk = Talk::default().turn("w", MINE, more);
    let open = said.iter().fold(talk, |talk, (role, parts)| talk.says("w", role, 1, parts)).open();
    shown(&open, &shapes(&open, reads, &[]))
}

/// Turns that were recorded before the core said which are quiet have no word of it.
#[test]
fn the_last_words_of_a_turn_that_a_mochi_began_say_whether_it_is_quiet() {
    let wrote = |before: &[Value]| [before, &[call("x"), text("[quiet] sent")]].concat();
    for known in [json!({ "quiet": true }), json!({})] {
        let reason = |said: &str| answers(Some("routine"), &known, said);
        for (said, wanted) in [
            ("[quiet] 4 issues, nothing new", "4 issues, nothing new"),
            (&*format!("[quiet]{}CI green", "\t".repeat(300)), "CI green"),
            ("[quiet]", ""),
            ("**[quiet]** inbox empty", "inbox empty"),
        ] {
            assert_eq!(reason(said).as_deref(), Some(wanted), "{said}");
        }
        for said in [
            "Done.",
            "[quiet] inbox empty\nRelease blocked.",
            "[quiet] 2 inboxes:\n- mail, empty\n- chat, one offer",
            &format!("[quiet] {}", "The release is out. ".repeat(20)),
            "The release is out, its notes need your eye.\n\n[quiet] release done",
            "[quiet] [spotted] a cheaper disk",
        ] {
            assert_eq!(reason(said), None, "{said}");
        }
        let failed =
            json!({ "type": "tool", "toolId": "x", "name": "Bash", "input": {}, "output": "", "status": "error" });
        let past = [text("Reading the issues."), failed, text("[quiet] nothing new")];
        assert_eq!(quiet_of(Some("routine"), &known, &[("assistant", &past)]).as_deref(), Some("nothing new"));
        for sent in ["The three clips are ready:\n\n![First](first.mp4)", &"x".repeat(400)] {
            assert_eq!(quiet_of(Some("routine"), &known, &[("assistant", &wrote(&[text(sent)]))]), None);
        }
        let early = [text("[quiet] early"), call("x"), text("Here is what needs you.")];
        assert_eq!(quiet_of(Some("routine"), &known, &[("assistant", &early)]), None);
    }
}

#[test]
fn whoever_woke_a_mochi_it_can_be_quiet_but_never_with_who_asked() {
    for operation in ["routine", "event", "coordination", "delegation", "pull-request", "background"] {
        assert_eq!(answers(Some(operation), &json!({}), "[quiet] seen").as_deref(), Some("seen"), "{operation}");
    }
    for operation in [None, Some("resume")] {
        assert_eq!(answers(operation, &json!({}), "[quiet] seen"), None);
    }
    let said: [(&str, &[Value]); 1] = [("assistant", &[text("[quiet] seen")])];
    assert_eq!(quiet_in(Some("routine"), &json!({}), &said, AGENT), None, "elsewhere it is a word like any other");
    for more in [
        json!({ "quiet": false }),
        json!({ "execution": { "checkFailed": true } }),
        json!({ "status": "stopped" }),
        json!({ "status": "error" }),
    ] {
        assert_eq!(answers(Some("routine"), &more, "[quiet] no changes"), None, "{more}");
    }
    let quiet = [text("[quiet] no changes")];
    let made = [json!({ "type": "artifact", "id": "a", "name": "shot.png", "mimeType": "image/png", "createdAt": 0 })];
    for said in [
        vec![("assistant", &quiet[..]), ("assistant", &made)],
        vec![("user", &[text("Check.")]), ("user", &[text("And the mail?")]), ("assistant", &quiet)],
    ] {
        assert_eq!(quiet_of(Some("routine"), &json!({}), &said), None);
    }
}

#[test]
fn a_finished_turn_keeps_its_answer() {
    let thought = |said: &str| json!({ "type": "thinking", "text": said });
    let error = json!({ "type": "error", "message": "one warning" });
    let work = [thought("plan"), text("Reading first."), call("c1"), call("c2"), text("Fixed."), error];
    let open = Talk::default().turn("w", MINE, &json!({}));
    let open = open.says("w", "user", 1, &[text("Fix it")]).says("w", "assistant", 2, &work);
    let steps = Fold::Steps(open.id("w"));
    let open = open.open();
    let closed = shapes(&open, AGENT, &[]);
    assert_eq!(shown(&open, &closed), [vec!["Fix it"], vec!["Fixed.", "error"]]);
    assert_eq!(closed.over(&open, 1, Some(0)), [steps], "what is searched for is behind them");
    assert!(closed.over(&open, 1, Some(4)).is_empty());
    let opened = shapes(&open, AGENT, &[steps]);
    assert_eq!(shown(&open, &opened)[1].len(), 6);

    let said = |parts: &[Value]| {
        let open = Talk::default().turn("w", MINE, &json!({})).says("w", "assistant", 1, parts);
        let turn = open.id("w");
        let open = open.open();
        let shapes = shapes(&open, AGENT, &[]);
        (shapes.is_closed(turn), shown(&open, &shapes))
    };
    assert!(!said(&[thought(""), text("Hello.")]).0, "nobody opens a line on nothing");
    assert_eq!(said(&[thought("Hm."), text("Hello.")]), (true, vec![vec!["Hello.".into()]]));
}

#[test]
fn what_is_laid_out_on_the_way_stays_between_the_steps() {
    let table = "| Disk | Price |\n| --- | --- |\n| A | 40 |";
    let (long, find) = ("Because ".repeat(60), "[spotted] a cheaper disk");
    let plan = json!({ "type": "tool", "toolId": "plan", "name": "ExitPlanMode", "input": { "plan": "# Plan" },
        "output": "", "status": "done" });
    let said = [
        text("Looking."),
        call("c1"),
        text(table),
        call("c2"),
        text(&long),
        plan,
        call("c3"),
        text(find),
        call("c4"),
        text("Done."),
    ];
    assert_eq!(talk(&json!({}), &[("assistant", &said)], AGENT), [[table, &*long, "plan", find, "Done."]]);
}

#[test]
fn a_turn_at_work_shows_all_that_it_does() {
    let work = [text("Reading first."), call("c1"), text("Running the tests."), call("c2"), call("c3")];
    let on = |more: &Value, reads| talk(more, &[("assistant", &work)], reads).concat();
    assert_eq!(on(&live(), AGENT), ["Reading first.", "c1", "Running the tests.", "c2", "c3"]);
    assert_eq!(on(&live(), MOCHI), ["Running the tests."]);
    assert_eq!(
        on(&json!({ "status": "stopped" }), AGENT),
        ["Running the tests.", "c2", "c3"],
        "it stays where it stood"
    );
    assert_eq!(on(&json!({}), AGENT), ["Running the tests."]);
    let opens_past = |parts: &[Value], after: Option<Value>, reads| {
        let open = Talk::default().turn("w", MINE, &live()).says("w", "assistant", 1, parts);
        let open = after.into_iter().fold(open, |open, wrote| open.says("w", "user", 2, &[wrote]));
        let turn = open.id("w");
        shapes(&open.open(), reads, &[]).is_closed(turn)
    };
    let opens = |parts: &[Value], reads| opens_past(parts, None, reads);
    assert!(opens(&work, AGENT) && opens(&work, MOCHI));
    assert!(opens(&[call("c1"), call("c2")], AGENT) && !opens(&[text("Hm."), call("c1")], AGENT), "one shows already");
    // A thought alone shows until the agent says something else, and nothing counts it then.
    let thought = json!({ "type": "thinking", "text": "It is the disk.", "startedAt": 0, "finishedAt": 5000 });
    assert!(!opens(&[text("Hm."), thought.clone()], AGENT));
    assert!(!opens_past(std::slice::from_ref(&thought), Some(text("And?")), AGENT), "it still shows");
    for said in ["", "It is"] {
        assert!(opens(&[thought.clone(), text(said)], AGENT), "{said:?}");
    }
}

#[test]
fn nothing_of_a_wake_shows_before_it_ends_unless_someone_waits_for_it() {
    let of = |said: &[(&str, i64, &[Value])]| {
        let talk = Talk::default().turn("r", Some("routine"), &live());
        let open = said.iter().fold(talk, |talk, (role, at, parts)| talk.says("r", role, *at, parts)).open();
        shown(&open, &shapes(&open, MOCHI, &[]))
    };
    let (woke, said) = ([text("Check.")], [text("Reading."), call("c1"), text("[quiet] noth")]);
    assert_eq!(of(&[("system", 0, &woke), ("assistant", 0, &said)]), [["Check."]]);
    let more = [text("Two new ones.")];
    let wrote =
        of(&[("system", 0, &woke), ("assistant", 0, &said), ("user", 5, &[text("And?")]), ("assistant", 6, &more)]);
    assert_eq!(wrote, [["Check."], ["[quiet] noth"], ["And?"], ["Two new ones."]]);
    // A page can begin on what they wrote.
    assert_eq!(of(&[("user", 20, &[text("And?")]), ("assistant", 30, &more)]), [["And?"], ["Two new ones."]]);
    let asks = json!({ "type": "permission", "requestId": api::RequestId::new(), "toolName": "Bash", "input": {},
        "decision": null });
    let waits = [call("c1"), text("Now the push."), call("c2"), asks];
    assert_eq!(of(&[("assistant", 0, &waits)]), [["c2", "permission"]]);
}

#[test]
fn what_a_person_writes_cuts_a_turn_in_two() {
    let two = |first: &[Value]| {
        let after = [text("Adding it."), call("c2"), text("Added.")];
        let said: [(&str, &[Value]); 4] = [
            ("user", &[text("Fix it")]),
            ("assistant", first),
            ("user", &[text("And the test?")]),
            ("assistant", &after),
        ];
        talk(&json!({}), &said, AGENT).concat()
    };
    let answered = [text("Looking."), call("c1"), text("Fixed.")];
    assert_eq!(two(&answered), ["Fix it", "Fixed.", "And the test?", "Added."]);
    assert_eq!(two(&answered[..2]), ["Fix it", "And the test?", "Added."], "it had not answered yet");

    // While it works, what it is on stays until it goes on.
    let work = [text("Reading."), call("x"), text("Running the tests."), call("y")];
    let steer = [text("Check the phone too")];
    for after in [vec![], vec![("assistant", &[][..])]] {
        let said = [vec![("assistant", &work[..]), ("user", &steer)], after].concat();
        assert_eq!(talk(&live(), &said, AGENT)[0], ["Reading.", "x", "Running the tests.", "y"]);
        assert_eq!(talk(&live(), &said, MOCHI)[0], ["Running the tests."]);
    }
}

/// The answer to what was asked first is one, whether the core filed what a person wrote meanwhile where the agent read it
/// or, as it once did, where they wrote it.
#[test]
fn an_answer_has_its_bubble_whatever_a_person_wrote_meanwhile() {
    let answer = "The notes go out now, and the sale needs no post of its own. ".repeat(8);
    let answer = answer.trim_end();
    let (reads, looks) = ([text("Reading the notes."), call("c1")], [text("Looking at the branch."), call("c2")]);
    let last = text("Nothing uses it: you can.");
    let cases = [
        ([&reads[..], &[text(answer)]].concat(), looks.to_vec()),
        (reads.to_vec(), [&[text(answer)][..], &looks[..]].concat()),
    ];
    let asks = [vec!["And that branch?"], vec!["And that branch?", "The old one"]];
    for ((before, after), meanwhile, reads, is_over, is_open) in cases.iter().flat_map(|case| {
        let all = asks.iter().flat_map(move |asks| [AGENT, MOCHI].map(|reads| (case, asks, reads)));
        all.flat_map(|(case, asks, reads)| {
            [(true, false), (true, true), (false, false), (false, true)]
                .map(|(over, open)| (case, asks, reads, over, open))
        })
    }) {
        let more = if is_over { json!({}) } else { live() };
        let talk = Talk::default().turn("w", MINE, &more).says("w", "user", 1, &[text("Which day?")]);
        let talk = talk.says("w", "assistant", 2, before);
        let talk = meanwhile.iter().fold(talk, |talk, said| talk.says("w", "user", 3, &[text(said)]));
        let after = [&after[..], if is_over { std::slice::from_ref(&last) } else { &[] }].concat();
        let mut talk = talk.says("w", "assistant", 4, &after);
        if !is_over {
            talk.messages.last_mut().unwrap().head.state = MessageState::Streaming;
        }
        let lines = if is_open { vec![Fold::Steps(talk.id("w"))] } else { vec![] };
        let wanted = [vec![answer], if is_over { vec!["Nothing uses it: you can."] } else { vec![] }].concat();
        let how = format!("{meanwhile:?} {reads:?} over {is_over} open {is_open} {before:?}");
        assert_eq!(framed(&talk.open(), reads, &lines), wanted, "{how}");
    }

    // A word on its next step is no answer, and neither is what a turn begins with.
    let said = |first: &str, is_first: bool| {
        let talk = Talk::default().turn("w", MINE, &live());
        let talk = if is_first { talk } else { talk.says("w", "assistant", 1, &[call("c0")]) };
        let talk = talk.says("w", "user", 2, &[text("Which day?")]);
        framed(&talk.says("w", "assistant", 3, &[text(first), call("c1")]).open(), AGENT, &[])
    };
    assert!(said("Looking.", false).is_empty() && said(answer, true).is_empty());
}

#[test]
fn a_turn_in_several_answers_keeps_what_follows_its_last_call() {
    let (first, second) = ([text("Looking."), call("c1")], [call("c2"), text("All three pass.")]);
    let said: [(&str, &[Value]); 3] = [("user", &[text("Check")]), ("assistant", &first), ("assistant", &second)];
    assert_eq!(talk(&json!({}), &said, AGENT), [["Check"], ["All three pass."]]);
}

#[test]
fn what_a_command_made_and_each_change_have_a_line_of_their_own() {
    let edit = json!({ "type": "tool", "toolId": "edit", "name": "Edit", "input": { "file_path": "a.rs" },
        "output": "", "status": "done", "deed": "edit" });
    let said = [text("Looking."), call("c1"), edit, call("c2"), text("Done.")];
    let each = Reads { mochi: false, grouped: false };
    assert_eq!(talk(&json!({}), &[("assistant", &said)], each), [["edit", "Done."]]);
    assert_eq!(talk(&json!({}), &[("assistant", &said)], AGENT), [["Done."]]);
    assert_eq!(talk(&json!({}), &[("assistant", &said)], Reads { mochi: true, ..each }), [["Done."]]);
}

#[test]
fn a_summary_among_the_steps_goes_with_them() {
    let said = [text("Reading."), call("c1"), compaction(Some(180_000), Some(12_000)), call("c2"), text("Pushed.")];
    assert_eq!(talk(&json!({}), &[("assistant", &said)], AGENT), [["Pushed."]]);
}
