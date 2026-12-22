//! The list of conversations in pages, for a client that shows the first ones while it reads the rest.

use super::shown;
use crate::{
    error::{Result, refuse},
    store::View,
};
use api::{
    Json,
    threads::{Changes, ChangesKind, Cursor},
};

/// The longest page, in bytes and in rows.
pub const LONGEST: usize = 1 << 20;
const ROWS: usize = 1024;

/// The first page of the list as it is after the change `last`.
pub fn first(view: &View, last: i64) -> Result<Changes> {
    after(view, &format!("{last}/{0}/{0}", i64::MAX))
}

/// The page after a place in the list: the change the first page was read at, then the moment and the number of the
/// last row before. What moves while a client reads is told to it, as at any other time.
pub fn after(view: &View, place: &str) -> Result<Changes> {
    let place: Vec<i64> = place.split('/').filter_map(|number| number.parse().ok()).collect();
    let [last, updated, number] = place[..] else {
        refuse!("There is no such page of the conversations. Ask for the first one.")
    };
    let sql = "SELECT id, data, updated, rowid FROM threads WHERE NOT archived AND (updated, rowid) < (?1, ?2)
        ORDER BY updated DESC, rowid DESC LIMIT ?3";
    let mut found = view.all(sql, (updated, number, ROWS as i64), |row| {
        let text = shown(row.get_ref(1)?.as_str()?, view.live.get(row.get(0)?));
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
    let is_last = read <= fit && read < ROWS;
    let next = found.last().filter(|_| !is_last).map(|(_, updated, number)| format!("{last}/{updated}/{number}"));
    let cursor = Cursor { run: view.document("journal")?, seq: last as u64 };
    let threads = Json::list(found.iter().map(|(text, ..)| text));
    Ok(Changes { kind: ChangesKind::Full, cursor, threads, removed: None, next })
}
