//! What a person changed in that Boite since this one last looked, for whoever went back to it for a while. It is the
//! last thing they did, so it counts, whatever became of it here. What they left alone there stays as it is here.
//!
//! Hardly anything there says when it changed. So each look keeps a digest of every thing, and the next one compares.

use super::{JOURNAL, Old, marks::mark, rows};
use crate::{
    accounts::linked,
    error::{Result, log},
    token,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Display, fs, mem::take, time::UNIX_EPOCH};

/// What a digest is of. Each thing has the name that Boite gives it, those of a project after its own: `<project>/<card>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A whole row of the settings.
    Row,
    /// One entry of a row that holds many, `<row>/<entry>`.
    Entry,
    Account,
    Category,
    Project,
    /// A project that is off the list.
    Away,
    Todo,
    Incident,
    /// A program whose windows the agents of a project may see.
    Program,
    Template,
    Device,
}

const KINDS: [Kind; 11] = [
    Kind::Row,
    Kind::Entry,
    Kind::Account,
    Kind::Category,
    Kind::Project,
    Kind::Away,
    Kind::Todo,
    Kind::Incident,
    Kind::Program,
    Kind::Template,
    Kind::Device,
];

/// The rows that come in whole.
const ROWS: [&str; 13] = [
    "account-auth-rejected:*",
    "account-default-removed:*",
    "agents:brain-root",
    "agents:limits",
    "brain",
    "brain.lastSync",
    "brain.links",
    "brain.pullError",
    "quota-accounts",
    "quota-reset-attempts",
    "subscription-proxy-key",
    "subscription-proxy-management-token",
    linked::PROGRAM,
];

impl Kind {
    /// The name of each, and all that it is.
    fn sql(self) -> String {
        let rows = |of: &str| format!("WITH one (data) AS ({of}) SELECT data ->> 'id', data FROM one");
        match self {
            // With an `OR`, SQLite would read what every conversation keeps there.
            Self::Row => {
                ROWS.map(|key| format!("SELECT key, value FROM settings WHERE key GLOB '{key}'")).join(" UNION ALL ")
            }
            Self::Entry => "SELECT settings.key || '/' || one.key, one.type || ' ' || coalesce(one.value, '')
                FROM settings, json_each(settings.value) AS one
                WHERE settings.key IN ('settings', 'provider-switches', 'quota-alerts')"
                .into(),
            Self::Account => rows(rows::ACCOUNTS),
            Self::Category => rows(rows::CATEGORIES),
            Self::Project => rows(rows::PROJECTS),
            Self::Away => "SELECT id, removed_at FROM projects WHERE removed_at IS NOT NULL".into(),
            Self::Todo => "SELECT substr(settings.key, 7) || '/' || (one.value ->> 'id'), one.value
                FROM settings, json_each(settings.value) AS one WHERE settings.key GLOB 'todos:*' AND one.type = 'object'"
                .into(),
            Self::Incident => "SELECT substr(settings.key, 11) || '/' || (one.value ->> 'id'), one.value
                FROM settings, json_each(settings.value, '$.incidents') AS one WHERE settings.key GLOB 'incidents:*'"
                .into(),
            Self::Program => "SELECT project_id || '/' || path, process FROM window_allowlist".into(),
            Self::Template => rows("SELECT data FROM workflow_templates"),
            // When each was last seen is no change of anybody's.
            Self::Device => "SELECT id, (SELECT one.value FROM settings, json_each(settings.value) AS one
                  WHERE settings.key = 'web-push.subscriptions' AND one.key = sessions.id)
                FROM sessions WHERE id NOT IN (SELECT names.key FROM settings, json_each(settings.value) AS names
                  WHERE settings.key = 'group:sessions')"
                .into(),
        }
    }
}

/// What a look saw.
#[derive(Default, Serialize, Deserialize)]
struct Seen {
    at: Value,
    things: BTreeMap<String, Things>,
}

/// Those of one kind. Read with another statement, they say nothing of what changed: that has a digest too.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Things(String, BTreeMap<String, String>);

/// What became there of the things that came in. Nothing, the first time.
#[derive(Default)]
pub struct Since {
    now: Seen,
    /// Those that are new or another there, and those that are gone.
    moved: BTreeMap<Kind, BTreeMap<String, bool>>,
    /// Whether that Boite ran.
    pub ran: bool,
}

impl Since {
    pub fn has(&self, kind: Kind, name: impl Display) -> bool {
        self.moved.get(&kind).is_some_and(|moved| moved.contains_key(&name.to_string()))
    }

    /// Those whose name begins so, by the rest of it.
    pub fn of<'a>(&'a self, kind: Kind, start: &'a str) -> impl Iterator<Item = &'a str> {
        self.moved.get(&kind).into_iter().flatten().filter_map(move |(name, _)| name.strip_prefix(start))
    }

    pub fn gone(&self, kind: Kind) -> impl Iterator<Item = &str> {
        self.moved.get(&kind).into_iter().flatten().filter(|(_, is_there)| !**is_there).map(|(name, _)| name.as_str())
    }
}

impl Old {
    /// When that journal was last written to. A setting that changes leaves no event, so its files tell as well.
    pub(super) fn at(&self) -> Result<Value> {
        let last = self.db.query_row("SELECT coalesce(max(id), 0) FROM events", [], |row| row.get::<_, i64>(0))?;
        let files = [JOURNAL, "journal.db-wal"].map(|name| {
            let about = fs::metadata(self.folder.join(name)).ok().filter(|about| about.len() > 0)?;
            let changed = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some((changed.as_millis() as u64, about.len()))
        });
        Ok(json!([last, files]))
    }

    /// Compares that journal with the last look at it. The first look is kept at once: what changes there after it
    /// was cut counts as well.
    pub(super) fn look(&self) -> Result<Since> {
        let before = self.app.read(|view| view.document::<Value>(&mark(SEEN)))?;
        let mut before = serde_json::from_value::<Option<Seen>>(before).ok().flatten();
        let (is_first, at) = (before.is_none(), self.at()?);
        if before.as_ref().is_some_and(|before| before.at[0].as_i64() > at[0].as_i64()) {
            log!("import: that journal is an older one than the last time: what is not in it stays here");
            before = None;
        }
        let ran = before.as_ref().is_some_and(|before| before.at != at);
        let mut since = Since { now: Seen { at, ..Seen::default() }, ran, ..Since::default() };
        let mut before = before.unwrap_or_default().things;
        for kind in KINDS {
            let (name, sql) = (format!("{kind:?}"), kind.sql());
            let last = before.remove(&name).filter(|last| last.0 == digest(&sql));
            let things = match self.things(&sql) {
                Ok(things) => things,
                Err(error) => {
                    self.stays(format!("what changed since of {kind:?}"), error.into_anyhow())?;
                    since.now.things.extend(last.map(|last| (name, last)));
                    continue;
                }
            };
            if let Some(Things(_, last)) = last {
                let there = things.iter().filter(|(name, now)| last.get(*name) != Some(now));
                let gone = last.keys().filter(|name| !things.contains_key(*name));
                let moved = there.map(|(name, _)| (name.clone(), true)).chain(gone.map(|name| (name.clone(), false)));
                since.moved.insert(kind, moved.collect());
            }
            since.now.things.insert(name, Things(digest(&sql), things));
        }
        if is_first {
            self.app.write(|tx| tx.put_document(&mark(SEEN), &since.now))?;
        }
        Ok(since)
    }

    fn things(&self, sql: &str) -> Result<BTreeMap<String, String>> {
        let sql = format!(
            "WITH thing (name, data) AS ({sql})
             SELECT CAST(name AS TEXT), coalesce(CAST(data AS TEXT), '') FROM thing WHERE name IS NOT NULL"
        );
        let mut rows = self.db.prepare(&sql)?;
        let things = rows.query_map([], |row| Ok((row.get(0)?, digest(&row.get::<_, String>(1)?))))?;
        Ok(things.collect::<Result<_, _>>()?)
    }

    /// From here on what moved has the names that accounts and projects have here.
    pub(super) fn rename(&mut self) {
        for moved in take(&mut self.since.moved) {
            let named = moved.1.into_iter().map(|(name, is_there)| (self.ours(name), is_there)).collect();
            self.since.moved.insert(moved.0, named);
        }
    }

    /// All of it is here: the next look begins at this one.
    pub(super) fn looked(&mut self) -> Result<()> {
        let now = take(&mut self.since.now);
        self.app.write(|tx| tx.put_document(&mark(SEEN), &now))
    }
}

/// What the document is about that keeps the last look.
const SEEN: &str = "seen";

fn digest(text: &str) -> String {
    token::hash(text)[..16].into()
}
