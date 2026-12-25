//! What the row of a parent says of its children on other machines.

use super::Away;
use crate::{error::Result, store::Db, team::is_at_work};
use api::{
    ThreadId,
    pulls::PullRequestWatch,
    team::Need,
    threads::{Asking, BackgroundWait, Thread, ThreadStatus, Working},
};

/// What the row of a parent says of its children elsewhere, which no client can see for itself: those that work, and
/// those that ask something.
pub fn summed(db: &Db, root: ThreadId) -> Result<(Option<Working>, Vec<Asking>)> {
    let mut sum = Working::default();
    let mut asking = vec![];
    for away in db.rows::<Away>("WHERE parent = ?1 AND child IS NOT NULL ORDER BY rowid", [root])? {
        let Some(thread) = away.thread().transpose()?.filter(|thread| !thread.archived) else { continue };
        let needs = away.state.as_ref().map(|state| &*state.needs_input).unwrap_or_default();
        if needs.iter().any(|need| matches!(need, Need::Question { .. })) {
            asking.push(Asking { thread_id: thread.id, title: thread.title.clone(), machine: Some(away.at()) });
        }
        if away.work.is_some() {
            continue;
        }
        sum.asking += u32::from(!needs.is_empty());
        add(&mut sum, &thread);
    }
    Ok(((sum.count + sum.asking > 0).then_some(sum), asking))
}

/// The first child elsewhere that works for it. One that is to stop counts no more: its machine may be off for days.
pub fn at_work(db: &Db, root: ThreadId) -> Result<Option<Thread>> {
    for away in db.rows::<Away>("WHERE parent = ?1 AND child IS NOT NULL ORDER BY rowid", [root])? {
        let thread = away.thread().transpose()?.filter(|thread| !thread.archived && is_at_work(thread));
        if thread.is_some() && away.stop.is_none() {
            return Ok(thread);
        }
    }
    Ok(None)
}

/// A child whose turn is over is still at work while it waits for the checks of a pull request.
fn add(sum: &mut Working, child: &Thread) {
    let is_idle = child.status == ThreadStatus::Idle;
    let is_cut = matches!(child.background_wait, Some(BackgroundWait::Interrupted { .. }));
    let is_busy = is_at_work(child);
    let watches = !is_busy && is_idle && !is_cut && child.pull_request_watches.iter().any(PullRequestWatch::waits);
    if !is_busy && !watches {
        return;
    }
    sum.count += 1;
    sum.blocked += u32::from(child.status == ThreadStatus::Waiting);
    sum.watching += u32::from(watches);
    let waits = match child.background_wait {
        Some(BackgroundWait::Waiting { since, .. }) => Some(since),
        _ => child.request_since.filter(|_| is_idle),
    };
    if let Some(since) = child.running_since.or(waits) {
        sum.timed += 1;
        sum.start_sum += since.0;
        sum.since = Some(sum.since.map_or(since, |first| first.min(since)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threads::blank;
    use api::{
        AccountId, Time,
        accounts::{Account, AccountStatus},
        threads::Interruption,
    };
    use serde_json::json;

    #[test]
    fn a_child_elsewhere_counts_as_one_here_does() {
        let account = Account {
            id: AccountId::new(),
            provider_id: "echo".into(),
            label: "Echo".into(),
            isolation_dir: None,
            status: AccountStatus::Ok,
            identity: None,
            created_at: Time(0),
            login_revision: None,
        };
        let idle = blank(Time(0), &account, "/".into());
        let checked = PullRequestWatch {
            url: "https://example.com/pull/1".into(),
            repository: "example/example".into(),
            number: 1,
            since: Time(1),
            seen: None,
            paused: None,
        };
        let watching = Thread { request_since: Some(Time(30)), pull_request_watches: vec![checked], ..idle.clone() };
        let cut = BackgroundWait::Interrupted { r#for: "tests".into(), reason: Interruption::Cancelled, at: Time(1) };
        let left = BackgroundWait::Waiting { r#for: "tests".into(), since: Time(50), until: None };
        let mut sum = Working::default();
        for child in [
            Thread { status: ThreadStatus::Running, running_since: Some(Time(20)), ..idle.clone() },
            Thread { status: ThreadStatus::Waiting, running_since: Some(Time(40)), ..idle.clone() },
            Thread { status: ThreadStatus::Queued, ..idle.clone() },
            Thread { background_wait: Some(left), ..idle.clone() },
            watching.clone(),
            Thread { background_wait: Some(cut), ..watching },
            idle,
        ] {
            add(&mut sum, &child);
        }
        let said =
            Working { count: 5, since: Some(Time(20)), asking: 0, blocked: 1, watching: 1, timed: 4, start_sum: 140 };
        assert_eq!(sum, said);
    }

    #[test]
    fn only_a_watch_whose_end_will_be_heard_is_seen() {
        let account = Account {
            id: AccountId::new(),
            provider_id: "echo".into(),
            label: "Echo".into(),
            isolation_dir: None,
            status: AccountStatus::Ok,
            identity: None,
            created_at: Time(0),
            login_revision: None,
        };
        let mut row = serde_json::to_value(blank(Time(0), &account, "/".into())).unwrap();
        row["pullRequestWatches"] = json!([{ "url": "https://example.com/pull/1", "repository": "example/example",
                                             "number": 1, "since": 1 }]);
        let known = |reports: bool, retire: Option<bool>| {
            let stop = retire.map(|retire| json!({ "seq": 1, "silent": true, "retire": retire }));
            let state = json!({ "thread": row, "lastTurn": null, "result": null, "reportsWatchChanges": reports });
            let away = json!({ "id": "1", "parent": ThreadId::new(), "request": "1", "print": "", "machine": "there",
                               "name": "There", "child": row["id"], "task": "", "title": "", "profile": "",
                               "state": state, "at": 1, "made": 1, "seq": 1, "stop": stop });
            let shown = serde_json::from_value::<Away>(away).unwrap().shown().unwrap();
            shown.thread.read().unwrap().pull_request_watches.len()
        };
        assert_eq!([known(true, None), known(true, Some(false))], [1, 1]);
        assert_eq!([known(false, None), known(true, Some(true))], [0, 0]);
    }
}
