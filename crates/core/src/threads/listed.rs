//! The list of conversations for a client that may have some of it: what changed since, or all of it, in pages when it
//! shows the first ones while it reads the rest.

use super::{rows, shown};
use crate::{
    error::{Result, refuse},
    store::View,
};
use api::{
    Json,
    rules::SomeId,
    threads::{Changes, ChangesKind, ChangesParams, Cursor, ListPage},
};
use serde_json::json;

/// What the sidebar shows, the last to move first.
const LISTED: &str = "WHERE NOT archived ORDER BY updated DESC, rowid DESC";
/// The longest page, in bytes and in rows.
const LONGEST: usize = 1 << 20;
const ROWS: usize = 1024;
/// The rows of the first one. All else that a client asks as it starts waits behind it, on a phone for as long as it
/// takes to arrive.
const FIRST: usize = 256;

pub(super) fn changes(view: &View, asked: ChangesParams) -> Result<Changes> {
    if let Some(ListPage::Next(next)) = &asked.page {
        return after(view, next, ROWS);
    }
    let last = view.one::<i64>("SELECT coalesce(max(seq), 0) FROM changes", [])?.unwrap_or_default();
    let cursor = Cursor { run: SomeId(view.document("journal")?), seq: last as u64 };
    let Some(since) = asked.since.filter(|since| since.run == cursor.run && since.seq <= cursor.seq) else {
        if asked.page.is_some() {
            return first(view, last);
        }
        let threads = rows(view, LISTED, [])?;
        return Ok(Changes { kind: ChangesKind::Full, cursor, threads, removed: None, next: None });
    };
    let sql =
        "SELECT changes.thread FROM changes LEFT JOIN threads ON id = thread WHERE seq > ?1 AND coalesce(archived, 1)";
    let mut removed = view.all(sql, [since.seq as i64], |row| row.get(0))?;
    removed.retain(|id| !view.hides(*id));
    // One at work moves without its row changing.
    let at_work = json!(view.live.threads().collect::<Vec<_>>()).to_string();
    let filter = "WHERE NOT archived AND (id IN (SELECT thread FROM changes WHERE seq > ?1) OR id IN (SELECT value FROM json_each(?2)))";
    let threads = rows(view, filter, (since.seq as i64, at_work))?;
    if asked.page.is_some() && threads.text().len() > LONGEST {
        return first(view, last);
    }
    Ok(Changes { kind: ChangesKind::Changes, cursor, threads, removed: Some(removed), next: None })
}

/// The first page of the list as it is after the change `last`.
fn first(view: &View, last: i64) -> Result<Changes> {
    after(view, &format!("{last}/{0}/{0}", i64::MAX), FIRST)
}

/// The page after a place in the list: the change the first page was read at, then the moment and the number of the
/// last row before. What moves while a client reads is told to it, as at any other time.
fn after(view: &View, place: &str, most: usize) -> Result<Changes> {
    let place: Vec<i64> = place.split('/').filter_map(|number| number.parse().ok()).collect();
    let [last, updated, number] = place[..] else { refuse!("page: expected true, or the next cursor of an answer") };
    let sql = "SELECT id, data, updated, rowid FROM threads WHERE NOT archived AND (updated, rowid) < (?1, ?2)
        ORDER BY updated DESC, rowid DESC LIMIT ?3";
    let mut found = view.all(sql, (updated, number, most as i64), |row| {
        let id = row.get(0)?;
        let text = if view.hides(id) { String::new() } else { shown(row.get_ref(1)?.as_str()?, view.live.get(id)) };
        Ok((text, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?))
    })?;
    let (read, mut bytes) = (found.len(), 0);
    let fit = found.iter().take_while(|(text, ..)| {
        bytes += text.len();
        bytes <= LONGEST
    });
    // A row that is too long by itself is a page.
    let fit = fit.count().max(1);
    found.truncate(fit);
    let is_last = read <= fit && read < most;
    let next = found.last().filter(|_| !is_last).map(|(_, updated, number)| format!("{last}/{updated}/{number}"));
    let cursor = Cursor { run: SomeId(view.document("journal")?), seq: last as u64 };
    // One that is hidden keeps its place among the pages, and no more.
    let threads = Json::list(found.iter().map(|(text, ..)| text).filter(|text| !text.is_empty()));
    Ok(Changes { kind: ChangesKind::Full, cursor, threads, removed: None, next })
}
