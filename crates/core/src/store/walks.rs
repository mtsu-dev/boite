//! No statement walks a large table: a debug build refuses the first one that does, and the tests run a debug build.
//!
//! It says so with the statement and its place in the code. The remedy is an index that has the answer, or a condition
//! that an index of `schema.sql` or `indexes.sql` already has, word for word. A walk along an index may be meant:
//! `usage.rs` reads a year that way. It is refused when the condition asks for something of `data` that the index does
//! not have, for then each row is opened. A condition on a generated column, or after a subquery, is not looked at.

use super::Db;
use crate::error::{Result, log};
use anyhow::anyhow;
use parking_lot::Mutex;
use rusqlite::OptionalExtension;
use std::{collections::HashSet, panic::Location, sync::LazyLock};

/// The tables that grow for as long as somebody uses Boite. The others have a row for each thing that runs, waits or
/// was set up.
const LARGE: &[&str] = &[
    "changes",
    "checkpoints",
    "contact_messages",
    "documents",
    "files",
    "holds",
    "incidents",
    "letters",
    "messages",
    "panel_pages",
    "parts",
    "posts",
    "requests",
    "shared_deeds",
    "shared_receipts",
    "shared_verdicts",
    "shelved",
    "threads",
    "trash",
    "turns",
    "whips",
    "workflows",
];

/// The statements that may, by their file and words that only they have there, and why.
const ALLOWED: &[(&str, &str, &str)] = &[
    ("threads/mod.rs", "FROM threads ORDER BY updated", "`threads.list` answers with all of them"),
    ("worktrees/listed.rs", "NULL AS at FROM threads", "it says of each one, by its folder, how it stands"),
    ("talk/directory.rs", "concat_ws", "a search through all that was put away"),
    ("talk/directory.rs", "'talk/' || threads.id", "from the last to move on, it stops once its list is full"),
    // A person asks these once in a while, and an index would be written with each change of a conversation.
    ("accounts/mod.rs", "'accountId'", "before an account is removed"),
    ("providers/models/hold.rs", "'accountId'", "for a model that its list dropped"),
    ("letters.rs", "'$.from.coreId'", "once a contact goes on as another machine"),
    ("projects/listed.rs", "'cwd'", "for a project that was removed, and whose own words nobody can read"),
];

/// The indexes that have a few rows of a large table, so that all of those can be opened.
const SHORT: &[&str] = &["turns_active", "incidents_open"];

/// The statements that were found to walk nothing in this process. SQLite answers for all connections alike.
static KNOWN: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

impl Db {
    #[track_caller]
    pub(super) fn walks_nothing_large(&self, sql: &str) -> Result<()> {
        if KNOWN.lock().contains(sql) {
            return Ok(());
        }
        if let Some(step) = self.walk(sql)? {
            let place = Location::caller();
            let file = place.file().replace('\\', "/");
            // It is not remembered, since the same words in another file are no exception.
            if ALLOWED.iter().any(|(of, words, _)| file.ends_with(of) && sql.contains(words)) {
                return Ok(());
            }
            log!(Error, "walks a large table: {step}, at {place}: {sql}");
            return Err(anyhow!("{place} walks a large table ({step}): {sql}").into());
        }
        KNOWN.lock().insert(sql.into());
        Ok(())
    }

    /// The step of a statement that reads a large table from end to end, in the words of SQLite.
    fn walk(&self, sql: &str) -> Result<Option<String>> {
        if !LARGE.iter().any(|table| sql.contains(table)) {
            return Ok(None);
        }
        // The first or the last row is at one end of its table. A plan calls that a search too, and says no more.
        let is_end = ["min(seq)", "max(seq)", "min(rowid)", "max(rowid)"].iter().any(|end| sql.contains(end));
        let mut plan = self.0.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        // A trigger begins with a row that has no words.
        let read = |row: &rusqlite::Row| row.get::<_, Option<String>>(3);
        let steps = plan.raw_query().mapped(read).collect::<rusqlite::Result<Vec<_>>>()?;
        for step in steps.into_iter().flatten() {
            if is_walk(&step, sql) && !(is_end && step.starts_with("SEARCH ")) || self.opens_each(&step, sql)? {
                return Ok(Some(step));
            }
        }
        Ok(None)
    }

    /// Whether it goes along an index that has nothing of what the condition asks of `data`, and opens each row for it.
    fn opens_each(&self, step: &str, sql: &str) -> Result<bool> {
        let along = step.strip_prefix("SCAN ").and_then(|step| step.split_once(" USING INDEX "));
        // `LEFT-JOIN` may come after its name.
        let along = along.map(|(name, index)| (name, index.split(' ').next().unwrap_or(index)));
        let Some((name, index)) = along.filter(|(name, index)| is_large(name, sql) && !SHORT.contains(index)) else {
            return Ok(false);
        };
        let made = "SELECT coalesce(sql, '') FROM sqlite_schema WHERE name = ?1";
        let made: Option<String> = self.0.query_row(made, [index], |row| row.get(0)).optional()?;
        let made = made.unwrap_or_default();
        let mut asked = asked(sql, name).peekable();
        Ok(asked.peek().is_some() && !asked.any(|value| made.contains(value)))
    }
}

/// What the conditions of a statement ask of the documents of a table, such as `data ->> 'title'`.
fn asked<'a>(sql: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    let conditions = sql.split("WHERE ").skip(1).map(|rest| {
        let ends = ["SELECT ", "UNION ", "ORDER BY ", "GROUP BY "].iter().filter_map(|word| rest.find(word));
        &rest[..ends.min().unwrap_or(rest.len())]
    });
    conditions.flat_map(move |condition| {
        condition.match_indices("data ->").filter_map(move |(at, _)| {
            let of = condition[..at].strip_suffix('.');
            let is_other = of.is_some_and(|of| !of.ends_with(name));
            let end = condition[at..].match_indices('\'').nth(1)?.0;
            (!is_other).then(|| &condition[at..=at + end])
        })
    })
}

fn is_walk(step: &str, sql: &str) -> bool {
    let Some((how, rest)) = step.split_once(' ') else { return false };
    let (name, by) = rest.split_once(' ').unwrap_or((rest, ""));
    // An index that is made for one statement is made of the whole table, and the least of a column that has none is
    // called a search. A virtual table, such as `json_each`, is none of ours.
    let is_listed = by.contains("USING ") || by.starts_with("VIRTUAL TABLE");
    let is_whole = matches!(how, "SCAN" | "SEARCH") && !is_listed || by.contains("AUTOMATIC");
    is_whole && is_large(name, sql)
}

fn is_large(name: &str, sql: &str) -> bool {
    LARGE.iter().any(|table| *table == name || is_called(table, name, sql))
}

/// Whether a statement calls a table so: `turns AS waiting`, or `turns waiting`. A plan has only that name.
fn is_called(table: &str, name: &str, sql: &str) -> bool {
    let mut words =
        sql.split(|letter: char| !letter.is_alphanumeric() && letter != '_').filter(|word| !word.is_empty());
    while words.any(|word| word == table) {
        let mut next = words.clone().skip_while(|word| word.eq_ignore_ascii_case("AS"));
        if next.next() == Some(name) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(db: &Db, sql: &str) -> Option<String> {
        db.all(sql, [], |_| Ok(())).err().map(|error| format!("{error:?}"))
    }

    #[test]
    fn a_walk_over_a_large_table_is_refused_with_its_place() {
        let db = Db::empty();
        for sql in [
            "SELECT id FROM threads WHERE data ->> 'title' = 'one'",
            "SELECT waiting.id FROM turns AS waiting WHERE data ->> 'error' = 'one'",
            "SELECT waiting.id FROM turns waiting WHERE data ->> 'error' = 'two'",
            "SELECT projects.id FROM projects JOIN threads ON threads.data ->> 'title' = projects.id",
            "DELETE FROM trash WHERE data ->> 'title' = 'one'",
            "SELECT min(data ->> 'title') FROM threads",
            // Along an index that says nothing of what is asked: how a start looked for those that wait.
            "SELECT id FROM threads INDEXED BY threads_shown WHERE NOT archived AND data ->> '$.backgroundWait.state' = 1",
            "SELECT projects.id FROM projects LEFT JOIN threads INDEXED BY threads_shown ON NOT threads.archived
             WHERE threads.data ->> 'title' IS NULL",
        ] {
            let said = refusal(&db, sql).expect(sql);
            assert!(said.contains("walks.rs:") && said.contains(sql), "{said}");
            // The second time too: only what may go on is remembered.
            assert!(refusal(&db, sql).is_some(), "{sql}");
        }
    }

    #[test]
    fn an_index_a_small_table_and_an_exception_go_on() {
        let db = Db::empty();
        for sql in [
            "SELECT id FROM threads WHERE id = 'one'",
            "SELECT count(*) FROM threads INDEXED BY threads_placed",
            "SELECT id FROM projects WHERE data ->> 'name' = 'threads'",
            "SELECT coalesce(max(seq), 0) FROM changes",
            "SELECT data ->> 'title' FROM threads INDEXED BY threads_unsettled WHERE data ->> 'incognito'",
            "SELECT id FROM turns WHERE (status = 'queued' OR status = 'running') AND data ->> 'error' = 'one'",
            "SELECT value FROM documents, json_each(documents.data) WHERE documents.id = 'one'",
            // It sets off a trigger.
            "DELETE FROM threads WHERE id = 'one'",
        ] {
            assert_eq!(refusal(&db, sql), None, "{sql}");
        }
    }
}
