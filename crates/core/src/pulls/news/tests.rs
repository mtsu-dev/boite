use super::*;
use crate::pulls::remarks::RemarkKind;
use RunState::{Failed, Passed, Running};
use api::{Time, pulls::PullState::Open};

fn run(name: &str, state: RunState, finished: &str) -> Run {
    Run {
        name: name.into(),
        workflow: Some("ci".into()),
        state,
        conclusion: if state == Failed { "FAILURE" } else { "SUCCESS" }.into(),
        url: String::new(),
        started: "1".into(),
        finished: finished.into(),
        required: false,
    }
}

fn remark(id: &str, author: &str, at: &str) -> Remark {
    Remark {
        id: id.into(),
        author: author.into(),
        bot: author.ends_with("[bot]"),
        body: format!("<!-- hidden --> what\n{author} says"),
        url: String::new(),
        at: at.into(),
        path: None,
        line: None,
        state: None,
        kind: RemarkKind::Comment,
    }
}

fn reading(runs: Vec<Run>) -> Reading {
    Reading {
        link: LinkedPullRequest {
            url: "https://github.com/o/r/pull/7".into(),
            repository: "o/r".into(),
            number: 7,
            title: "Seven".into(),
            state: Open,
            draft: false,
            head: "work".into(),
            base: "main".into(),
            head_repository: "o/r".into(),
            checked_at: Time(1),
            error: None,
        },
        head: "aaaaaaaaaa".into(),
        runs,
        required: vec![],
        base: None,
        base_head: String::new(),
        asked: vec![],
        refused: vec![],
        conflicting: Some(false),
        behind: Some(false),
        queue: None,
        closed_by: None,
        closed_at: None,
        stamp: String::new(),
        remarks: Some(vec![]),
        more: false,
        body: String::new(),
        viewer: "Ada".into(),
    }
}

/// The lines an agent is told after each of these readings, the first of which it saw itself.
fn told(readings: impl IntoIterator<Item = Reading>) -> Vec<Vec<String>> {
    let mut readings = readings.into_iter();
    let mut memory = Memory::of(&readings.next().unwrap());
    let told = readings.map(|reading| {
        let (new, next) = news(&memory, &reading);
        memory = next;
        new.iter().flat_map(Change::lines).collect()
    });
    told.collect()
}

const NONE: [&str; 0] = [];

#[test]
fn the_first_check_that_fails_is_told_at_once_and_the_others_together() {
    let said = told([
        reading(vec![run("lint", Running, ""), run("test", Running, ""), run("e2e", Running, "")]),
        reading(vec![run("lint", Failed, "2"), run("test", Running, ""), run("e2e", Running, "")]),
        reading(vec![run("lint", Failed, "2"), run("test", Failed, "3"), run("e2e", Running, "")]),
        reading(vec![run("lint", Failed, "2"), run("test", Failed, "3"), run("e2e", Passed, "4")]),
        reading(vec![run("lint", Failed, "2"), run("test", Failed, "3"), run("e2e", Passed, "4")]),
        // One runs again between two readings, and fails again.
        reading(vec![run("lint", Failed, "2"), run("test", Failed, "9"), run("e2e", Passed, "4")]),
        reading(vec![run("lint", Passed, "10"), run("test", Passed, "10"), run("e2e", Passed, "4")]),
    ]);
    assert_eq!(said[0], ["- Checks failed on aaaaaaa:", "  - lint"]);
    assert_eq!(said[1], NONE);
    assert_eq!(said[2], ["- Checks failed on aaaaaaa:", "  - test"]);
    assert_eq!(said[3], NONE);
    assert_eq!(said[4], ["- Checks failed on aaaaaaa:", "  - test"]);
    assert_eq!(said[5], ["- All 3 checks passed on aaaaaaa."]);
}

#[test]
fn a_check_that_sums_up_the_others_is_not_told() {
    let gate = Run { required: true, started: "3".into(), ..run("all", Failed, "4") };
    let said = told([
        reading(vec![run("test", Running, "")]),
        reading(vec![run("test", Failed, "2")]),
        reading(vec![run("test", Failed, "2"), gate]),
    ]);
    assert_eq!((said[0].len(), said[1].len()), (2, 0));
}

#[test]
fn all_passed_when_all_that_is_required_did() {
    let must = |name, state, finished| Run { required: true, ..run(name, state, finished) };
    let waits = Reading { required: vec!["deploy".into()], ..reading(vec![must("ci / test", Passed, "2")]) };
    let begun = |state| Reading {
        runs: vec![must("ci / test", Passed, "2"), must("cd / deploy", state, "3"), run("docs", Passed, "1")],
        ..waits.clone()
    };
    let pushed = Reading { head: "bbbbbbbbbb".into(), ..begun(Passed) };
    let said = told([reading(vec![]), waits.clone(), begun(Running), begun(Passed), begun(Passed), pushed]);
    assert_eq!((said[0].len(), said[1].len(), said[3].len()), (0, 0, 0));
    assert_eq!(said[2], ["- All 2 required checks passed on aaaaaaa."]);
    assert_eq!(said[4], ["- All 2 required checks passed on bbbbbbb."]);
}

#[test]
fn what_fails_on_the_base_is_told_once_for_each_commit_of_it() {
    let on = |sha: &str| {
        let base = BaseRun { sha: format!("{sha}ccccccc"), run: run("ci / test", Failed, "2") };
        Reading { base: Some(base), ..reading(vec![run("ci / test", Failed, "5")]) }
    };
    let said = told([reading(vec![run("ci / test", Failed, "5")]), on("1"), on("1"), on("2")]);
    assert_eq!(said[0], ["- Base main (1cccccc): ci / test failed (failure)"]);
    assert_eq!((said[1].len(), said[2].len()), (0, 1));
    // It failed already when the watch began.
    assert_eq!(told([on("1"), on("1")]), [NONE]);
}

#[test]
fn what_others_write_is_told_once() {
    let with = |remarks: Vec<Remark>| Reading { remarks: Some(remarks), ..reading(vec![]) };
    let old = remark("old", "Grace", "2");
    let review = Remark {
        body: String::new(),
        state: Some("CHANGES_REQUESTED".into()),
        kind: RemarkKind::Review,
        ..remark("r", "Grace", "5")
    };
    let inline =
        Remark { path: Some("a.rs".into()), kind: RemarkKind::Line { reply: true }, ..remark("l", "Grace", "5") };
    let bot = |id, body: &str| Remark { body: body.into(), ..remark(id, "rabbit[bot]", "6") };
    let said = told([
        with(vec![old.clone()]),
        with(vec![old.clone(), remark("own", "ada", "3"), remark("same", "Alan", "2")]),
        with(vec![old.clone(), review.clone(), inline.clone()]),
        with(vec![
            review,
            inline.clone(),
            bot("n", "> ## Review limit reached\nLater."),
            bot("z", "**Actionable comments posted: 0**"),
        ]),
        with(vec![
            Remark {
                body: "@ada Thanks for the fix!".into(),
                ..Remark { id: "t".into(), at: "7".into(), bot: true, ..inline.clone() }
            },
            Remark {
                body: "@ada Thanks, but it still fails.".into(),
                ..Remark { id: "u".into(), at: "7".into(), bot: true, ..inline }
            },
        ]),
    ]);
    assert_eq!(said[0], ["- 1 new comment or review:", "  - Alan: \"what Alan says\""]);
    assert_eq!(
        said[1],
        ["- 2 new comments or reviews:", "  - Grace: changes requested", "  - Grace on a.rs: \"what Grace says\""]
    );
    assert_eq!(said[2], NONE);
    assert_eq!(said[3], ["- 1 new comment or review:", "  - Grace on a.rs: \"@ada Thanks, but it still fails.\""]);
}

#[test]
fn a_conflict_a_base_ahead_and_a_lost_place_are_told_until_they_are_over() {
    let is = |conflicting, behind, queue: Option<u32>| Reading {
        conflicting,
        behind,
        queue: queue.map(|position| Queue { position }),
        ..reading(vec![])
    };
    let said = told([
        is(Some(false), Some(false), None),
        is(Some(true), Some(false), None),
        is(None, None, None),
        is(Some(true), Some(true), None),
        is(Some(false), Some(false), Some(2)),
        is(Some(false), Some(true), Some(1)),
        is(Some(true), Some(false), None),
    ]);
    assert_eq!(said[0], ["- The branch now conflicts with main."]);
    assert_eq!(said[1], NONE);
    assert!(said[2][0].starts_with("- The branch is behind main, "), "{said:?}");
    assert_eq!((said[3].len(), said[4].len(), said[5].len()), (0, 0, 2));
    assert!(said[5][1].starts_with("- It left the merge queue of main "), "{said:?}");
}

#[test]
fn an_end_is_told_unless_the_agent_made_it() {
    let ended = |state, by: &str| {
        let by = Some(by.to_string()).filter(|by| !by.is_empty());
        let link = LinkedPullRequest { state, ..reading(vec![]).link };
        Reading { link, closed_by: by, ..reading(vec![]) }
    };
    let said = |reading: Reading, at_work| reading.end(at_work).map(|end| end.lines().remove(0));
    let merged = Some("- Grace merged the pull request; its watch ended.".to_string());
    assert_eq!(said(ended(PullState::Merged, "Grace"), true), merged);
    assert_eq!(said(ended(PullState::Closed, "ada"), true), None);
    assert_eq!(
        said(ended(PullState::Closed, "ada"), false).unwrap(),
        "- ada closed the pull request; its watch ended."
    );
    assert_eq!(said(ended(PullState::Closed, ""), false), None);
    assert_eq!(said(reading(vec![]), false), None);
}

#[test]
fn what_waits_to_be_told_follows_what_is_so() {
    let mut waiting = vec![];
    let failed = reading(vec![run("a", Failed, "2")]);
    let (new, memory) = news(&Memory::of(&reading(vec![])), &Reading { behind: Some(true), ..failed.clone() });
    gather(&mut waiting, new, &memory);
    assert_eq!(waiting.len(), 2);
    let pushed = Reading { head: "bbbbbbbbbb".into(), ..reading(vec![run("a", Passed, "4")]) };
    let (new, memory) = news(&memory, &pushed);
    gather(&mut waiting, new, &memory);
    let (text, label) = message(&[(7, "https://x/7".into(), waiting)], None);
    assert_eq!(label, "Pull request update, #7: checks passed");
    assert!(text.starts_with(
        "Boite is watching this pull request for you and it changed.\nPull request #7 (https://x/7):\n\
         - All 1 check passed on bbbbbbb.\n\nLook into each item"
    ));
}
