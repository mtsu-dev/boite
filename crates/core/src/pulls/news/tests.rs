use super::*;
use crate::pulls::remarks::RemarkKind;
use RunState::{Failed, Passed, Running};
use api::pulls::{LinkedPullRequest, PullState::Open, Queue};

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
        at: format!("2026-12-0{at}T10:00:00Z"),
        edited: None,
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
        earlier: None,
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
    let deploy = |state| Run { workflow: Some("cd".into()), ..must("cd / deploy", state, "3") };
    let begun = |state| Reading {
        runs: vec![must("ci / test", Passed, "2"), deploy(state), run("docs", Passed, "1")],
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
            Remark { kind: RemarkKind::Review, ..bot("z", "**Actionable comments posted: 0**") },
        ]),
        with(vec![
            Remark {
                body: "@ada Thanks for the fix!".into(),
                ..Remark { bot: true, path: inline.path.clone(), kind: inline.kind, ..remark("t", "Grace", "7") }
            },
            Remark {
                body: "@ada Thanks, but it still fails.".into(),
                ..Remark { bot: true, path: inline.path.clone(), kind: inline.kind, ..remark("u", "Grace", "7") }
            },
        ]),
    ]);
    assert_eq!(said[0], ["- 1 new comment or review:", "  - Alan: \"what Alan says\""]);
    assert_eq!(
        said[1],
        ["- 2 new comments or reviews:", "  - Grace: changes requested", "  - Grace on a.rs: \"what Grace says\""]
    );
    assert_eq!(said[2], NONE);
    assert_eq!(said[3], ["- 1 new comment or review:", "  - Grace[bot] on a.rs: \"@ada Thanks, but it still fails.\""]);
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
    let (text, label) = message(&[(7, "https://x/7".into(), waiting)], None, false);
    assert_eq!(label, "Pull request update, #7: checks passed");
    assert!(text.starts_with(
        "Boite is watching this pull request for you and it changed.\nPull request #7 (https://x/7):\n\
         - All 1 check passed on bbbbbbb.\n\nLook into each item"
    ));
}

#[test]
fn a_status_is_told_once_and_waits_only_when_it_is_alone() {
    let status = |state, at| Run { workflow: None, ..run("deploy", state, at) };
    let said = told([
        reading(vec![run("test", Passed, "2"), status(Running, "")]),
        // It is only written again.
        reading(vec![run("test", Passed, "2"), status(Failed, "3")]),
        reading(vec![run("test", Passed, "2"), status(Failed, "4")]),
    ]);
    assert_eq!((&*said[0], said[1].len()), (&["- Checks failed on aaaaaaa:".into(), "  - deploy".into()][..], 0));
    // One that never ends holds nothing up, but where nothing else runs.
    let ends = |other: Vec<Run>| told([reading(vec![]), reading(other)]).remove(0);
    assert_eq!(ends(vec![run("test", Failed, "2"), run("lint", Failed, "3"), status(Running, "")]).len(), 3);
    assert_eq!(ends(vec![status(Running, "")]), NONE);
}

#[test]
fn what_a_bot_writes_anew_is_told_when_it_counts_findings() {
    let with = |remarks: Vec<Remark>| Reading { remarks: Some(remarks), ..reading(vec![]) };
    let bot = |body: &str, edited: Option<&str>| Remark {
        body: body.into(),
        edited: edited.map(|at| format!("2026-12-0{at}T10:00:00Z")),
        ..remark("n", "rabbit[bot]", "2")
    };
    let person = |body: &str| Remark { body: body.into(), ..remark("p", "Grace", "3") };
    let summary = "<!-- This is an auto-generated comment: summarize by coderabbit.ai -->";
    let said = told([
        with(vec![bot("Reading it.", None)]),
        with(vec![bot("Read it.", Some("4")), person("Look at this.")]),
        with(vec![bot("Read it. **Actionable comments posted: 2**", Some("5")), person("Look at that.")]),
        with(vec![bot("Read  it. **Actionable comments posted: 2**<!-- 2 -->", Some("6"))]),
        with(vec![Remark { id: "s".into(), ..bot(&format!("{summary}All of it."), Some("7")) }]),
    ]);
    assert_eq!(said[0].len(), 2, "only what the person wrote: {said:?}");
    assert_eq!(said[1].len(), 2, "what a person corrects is no news: {said:?}");
    assert!(said[1][1].starts_with("  - rabbit[bot]: \"Read it."), "{said:?}");
    assert_eq!((said[2].len(), said[3].len()), (0, 0), "{said:?}");
}

/// As `pr-watches:<conversation>` had it.
#[test]
fn what_an_agent_was_told_before_the_change_of_core_is_not_told_again() {
    let build = || Run { url: "https://x/1".into(), ..run("ci / build", Failed, "2026-12-02T10:05:00Z") };
    let status = || Run { workflow: None, url: String::new(), finished: String::new(), ..run("deploy", Failed, "") };
    let base = |at: &str| BaseRun { sha: "b".into(), run: run("ci / test", Failed, at) };
    let now = |at: &str, build: Run, remarks: Vec<Remark>| Reading {
        base: Some(base(at)),
        remarks: Some(remarks),
        ..reading(vec![build, status()])
    };
    let known = json!({
        "head": "aaaaaaaaaa", "failed": ["ci / build", "deploy"], "passed": [], "conflicting": false,
        "failedRuns": {
            "ci / build": json!(["FAILURE", "https://x/1", "1", "2026-12-02T10:05:00Z"]).to_string(),
            "deploy": json!(["FAILURE", ""]).to_string(),
        },
        "baseFailure": json!(["b", "ci / test", "FAILURE"]).to_string(), "baseFailureAt": "2026-12-01T10:00:00Z",
        "remarksThrough": "2026-12-02T10:00:00.000Z", "remarkIds": ["comment:1"],
        "bodies": ["comment:1#0123456789abcdef"],
    });
    let memory = Memory::from(serde_json::from_value::<Known>(known).unwrap());
    let old = || remark("IC_1", "Grace", "2");
    let told = |reading: Reading| -> Vec<String> {
        news(&memory, &reading).0.iter().flat_map(Change::lines).map(|line| line.trim().to_string()).collect()
    };
    assert_eq!(told(now("2026-12-01T10:00:00Z", build(), vec![old()])), NONE);

    let again = Run { finished: "2026-12-02T11:05:00Z".into(), ..build() };
    let new = told(now("2026-12-01T11:00:00Z", again, vec![old(), remark("IC_2", "Grace", "3")]));
    assert_eq!(new.iter().filter(|line| line.contains("ci / build") || line.contains("ci / test")).count(), 2);
    assert_eq!(new.iter().filter(|line| line.contains("Grace says")).count(), 1, "{new:?}");
}

#[test]
fn a_check_that_a_workflow_calls_is_not_the_one_the_rules_name() {
    let waits = |required: &str| {
        let calls = vec![run("ci / caller / job", Passed, "2"), run("ci / lint", Passed, "2")];
        Reading { required: vec![required.into()], ..reading(calls) }.waiting()
    };
    assert_eq!(["job", "caller / job", "lint", "ci / lint"].map(waits), [1, 0, 0, 1]);
}

#[test]
fn an_agent_that_was_shown_nothing_hears_of_what_comes_later() {
    let at = Time::now();
    let memory = Memory::since(at);
    let later = |id: &str, at: Time| Remark { at: format!("{}Z", &at.iso()[..19]), ..remark(id, "Grace", "1") };
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    let remarks = vec![later("old", at - day), later("new", at + day)];
    let (new, next) = news(&memory, &Reading { remarks: Some(remarks), ..reading(vec![run("a", Failed, "2")]) });
    assert_eq!(new.iter().map(|change| change.items.len()).collect::<Vec<_>>(), [1, 1]);
    assert_eq!(new[1].items[0].0, "new");
    assert_eq!(next.bodies.len(), 1);
}

#[test]
fn a_subagent_is_told_where_its_answer_goes() {
    let changes = news(&Memory::of(&reading(vec![])), &reading(vec![run("a", Failed, "2")])).0;
    let updates = [(7, "https://x/7".to_string(), changes)];
    let (text, _) = message(&updates, Some("Is it done?"), true);
    let (before, after) = text.split_once("Is it done?\n").unwrap();
    assert!(before.contains("stops a watch.") && after.starts_with("While you watch a pull request, "), "{text}");
}
