//! The pull requests of the conversations on a desk, and of those that they started: a merge and checks that fail are news,
//! once, for each mochi. One that it sees for the first time is only noted.

use super::{
    ARCHIVED,
    news::{Follower, followers},
};
use crate::{
    error::Result,
    mochis::facts::{self, BATCH, Fact},
    pulls,
    store::{Db, Tx},
    threads,
};
use api::{
    MochiId, ThreadId,
    mochis::{Checks, PullState, WatchedPull},
    pulls::{LinkedPullRequest, PullState as State, Seen},
    threads::Thread,
};
use serde_json::json;
use std::collections::BTreeMap;

/// What a mochi was last told of each pull request of a place on its desk, by address: `merged`, `failing`, or nothing.
type Known = BTreeMap<String, String>;

fn seen(thread: &Thread, link: LinkedPullRequest) -> WatchedPull {
    let state = match link.state {
        State::Merged => PullState::Merged,
        State::Closed => PullState::Closed,
        State::Open if link.draft => PullState::Draft,
        State::Open => PullState::Open,
    };
    let is_over = matches!(state, PullState::Merged | PullState::Closed);
    let watched = thread.pull_request_watches.iter().find(|watch| watch.url == link.url && !is_over);
    let checks =
        watched.and_then(|watch| watch.seen.as_ref()).map(|seen| &seen.checks).filter(|checks| checks.total > 0);
    let checks = checks.map(|checks| match (checks.failed, checks.running) {
        (1.., _) => Checks::Failing,
        (0, 1..) => Checks::Pending,
        (0, 0) => Checks::Passing,
    });
    WatchedPull { number: link.number, url: link.url, state, checks }
}

/// The one a conversation is known by, or else the last of those that it started.
pub fn of(db: &Db, thread: &Thread) -> Result<Option<WatchedPull>> {
    for id in std::iter::once(thread.id).chain(threads::family(db, thread.id)?.into_iter().skip(1).rev()) {
        if let Some(link) = pulls::shown(db, id)? {
            return Ok(Some(seen(&db.get(id)?, link)));
        }
    }
    Ok(None)
}

fn word(pull: &WatchedPull) -> &'static str {
    match pull {
        WatchedPull { state: PullState::Merged, .. } => "merged",
        WatchedPull { checks: Some(Checks::Failing), .. } => "failing",
        _ => "",
    }
}

fn all(db: &Db, thread: &Thread) -> Result<Vec<WatchedPull>> {
    Ok(pulls::links(db, thread.id)?.into_iter().map(|link| seen(thread, link)).collect())
}

/// Those there are as a conversation comes on a desk: what becomes of them is news from here on.
pub fn known(db: &Db, thread: ThreadId) -> Result<String> {
    let mut known = Known::new();
    for id in threads::family(db, thread)? {
        known.extend(all(db, &db.get(id)?)?.iter().map(|pull| (pull.url.clone(), word(pull).to_string())));
    }
    Ok(serde_json::to_string(&known)?)
}

/// The same of those that a mochi was told of elsewhere.
pub fn told_of(pulls: &[WatchedPull]) -> Result<String> {
    Ok(serde_json::to_string(&words(pulls))?)
}

fn words(pulls: &[WatchedPull]) -> Known {
    pulls.iter().map(|pull| (pull.url.clone(), word(pull).to_string())).collect()
}

/// It was told of these elsewhere since.
pub fn told_too(tx: &mut Tx, mochi: MochiId, place: ThreadId, pulls: &[WatchedPull]) -> Result<()> {
    let sql = "SELECT pull FROM desk WHERE mochi = ?1 AND thread = ?2";
    let Some(before) = tx.one::<Option<String>>(sql, (mochi, place))? else { return Ok(()) };
    let mut known = before.and_then(|before| serde_json::from_str::<Known>(&before).ok()).unwrap_or_default();
    known.extend(words(pulls));
    let known = serde_json::to_string(&known)?;
    tx.execute("UPDATE desk SET pull = ?3 WHERE mochi = ?1 AND thread = ?2", (mochi, place, known)).map(drop)
}

/// A pull request of a conversation is no longer what it was. Each mochi hears of it from the nearest one of its desk
/// that the conversation works for.
pub fn moved(tx: &mut Tx, id: ThreadId) -> Result<()> {
    let sql = "WITH RECURSIVE above (id, far) AS (SELECT ?1, 0
                 UNION SELECT parent, far + 1 FROM threads JOIN above ON threads.id = above.id WHERE parent IS NOT NULL)
        SELECT desk.mochi, desk.thread, desk.pull FROM desk JOIN above ON above.id = desk.thread ORDER BY far";
    let on = tx.all(sql, [id], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, Option<String>>(2)?)))?;
    let Some(thread) = tx.find::<Thread>(id)?.filter(|_| !on.is_empty()) else { return Ok(()) };
    let mut told: Vec<MochiId> = vec![];
    for (mochi, place, before) in on {
        if !told.contains(&mochi) {
            told.push(mochi);
            compare(tx, mochi, &thread, place, before)?;
        }
    }
    tx.mochis_changed();
    Ok(())
}

fn compare(tx: &mut Tx, mochi: MochiId, thread: &Thread, place: ThreadId, before: Option<String>) -> Result<()> {
    let known = before.and_then(|before| serde_json::from_str::<Known>(&before).ok());
    // A desk of before this was written down has them all to hear of.
    let is_noted = known.is_some();
    let mut known = known.unwrap_or_default();
    let (mut news, desk) = (vec![], tx.get::<Thread>(place)?);
    for pull in all(tx, thread)? {
        let word = word(&pull);
        let before = known.insert(pull.url.clone(), word.into());
        let is_first = before.is_none() && is_noted;
        if !is_first && before.as_deref() != Some(word) && !word.is_empty() {
            news.push(pull);
        }
    }
    let known = serde_json::to_string(&known)?;
    tx.execute("UPDATE desk SET pull = ?3 WHERE mochi = ?1 AND thread = ?2", (mochi, place, known))?;
    if desk.archived && desk.archived_at.is_none_or(|at| at + ARCHIVED <= tx.now) {
        return Ok(());
    }
    let Some(Follower { waits, .. }) = followers(tx, place)?.into_iter().find(|one| one.mochi == mochi) else {
        return Ok(());
    };
    for pull in news {
        facts::tell(tx, mochi, Fact { waits, ..told(thread, &desk, &pull) })?;
    }
    Ok(())
}

/// How many of its checks fail, and on which commit.
fn failing(thread: &Thread, url: &str) -> String {
    let watch = thread.pull_request_watches.iter().find(|watch| watch.url == url);
    let seen = watch.and_then(|watch| watch.seen.as_ref());
    let said = |seen: &Seen| format!(" ({} of {} failed on {})", seen.checks.failed, seen.checks.total, seen.head);
    seen.map(said).unwrap_or_default()
}

fn told(thread: &Thread, desk: &Thread, pull: &WatchedPull) -> Fact {
    let WatchedPull { number, url, .. } = pull;
    let is_own = thread.id == desk.id;
    let mut of = format!("thread {}, titled {}", thread.id, json!(thread.title));
    if !is_own {
        of += &format!(", delegated from thread {}, titled {}", desk.id, json!(desk.title));
    }
    let is_merged = pull.state == PullState::Merged;
    let text = if is_merged {
        let done = format!("Mark the thread done (boite thread done {}) once nothing is left in it.", desk.id);
        format!("Pull request #{number} of {of}, was merged: {}. {done}", json!(url))
    } else {
        let status = json!(thread.status);
        let status = status.as_str().unwrap_or_default();
        let (whom, whose) = if is_own {
            ("it", format!("Its thread is {status}"))
        } else {
            ("its parent", format!("Thread {} is {status}", thread.id))
        };
        let steer = format!("{whose}; steer {whom} with boite send {} if it is not fixing them.", desk.id);
        format!("Checks fail on pull request #{number} of {of}{}: {}. {steer}", failing(thread, url), json!(url))
    };
    let key = format!("pull:{url}");
    Fact { key, text, thread: Some(desk.id), needs: !is_merged, after: BATCH, ..Fact::default() }
}
