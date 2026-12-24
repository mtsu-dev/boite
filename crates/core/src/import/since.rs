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
    // Between this machine and others, and between their owners.
    Link,
    Contact,
    /// One of what is kept by its id or its name between two owners, `<row>/<id>`.
    Between,
    /// Two projects that belong together, with what each side lets the other do.
    Association,
    /// Work that an association had done, `<id>/<role>`.
    Job,
    /// What a mochi is yet to be told, `<mochi>/<fact>`. One that is gone was told there.
    Fact,
    /// What a mochi was told of the pull requests of a place on its desk, `<mochi>/<conversation>`.
    Pull,
    /// When a conversation goes on by itself.
    Wake,
    /// An MCP server.
    Server,
    /// Who a mochi is. The others of one are after its own name: `<mochi>/<routine>`.
    Profile,
    Routine,
    Trigger,
    Mailbox,
    Remote,
    /// A conversation on the desk of a mochi.
    Desk,
    /// What a [file](super::servers) beside the journal says of one thing, `<file>/<thing>`, or a file of a plugin.
    File,
}

const KINDS: [Kind; 27] = [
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
    Kind::Link,
    Kind::Contact,
    Kind::Between,
    Kind::Association,
    Kind::Job,
    Kind::Fact,
    Kind::Pull,
    Kind::Wake,
    Kind::Server,
    Kind::Profile,
    Kind::Routine,
    Kind::Trigger,
    Kind::Mailbox,
    Kind::Remote,
    Kind::Desk,
    Kind::File,
];

/// The rows that come in whole.
const ROWS: [&str; 37] = [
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
    "contact-policy-revoked:*",
    "contacts:bot-away",
    "contacts:bot-coming",
    "contacts:funnel",
    "contacts:hand-cancels",
    "contacts:handed",
    "contacts:held",
    "contacts:incoming",
    "contacts:move-receipts",
    "contacts:relayed",
    "contacts:settings",
    "contacts:withdrawn-asks",
    "coordination:group-reads",
    "group",
    "remote-delegation-stops:*",
    "thread-machine-receipt:*",
    "agents:account-grants",
    "agents:brain-dir:*",
    "agents:moved-in:*",
    "agents:runtime:*",
    "gateway-port:*",
    "plugin-grants:*",
    "plugin-off:*",
    "plugin-settings:*",
];

impl Kind {
    /// The name of each, and all that it is.
    fn sql(self) -> String {
        let rows = |of: &str| format!("WITH one (data) AS ({of}) SELECT data ->> 'id', data FROM one");
        // Without what changes by itself.
        let of_mochi = |kind: &str, but: &str| {
            let but = ["revision", "updatedAt"].into_iter().chain(but.split_whitespace());
            let but = but.map(|field| format!(", '$.{field}'")).collect::<String>();
            format!(
                "SELECT (data ->> 'agentId') || '/' || id, json_remove(data{but}) FROM agent_entities
                WHERE kind = '{kind}'"
            )
        };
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
            Self::Link => "SELECT one.value ->> 'coreId', one.value
                FROM settings, json_each(settings.value) AS one
                WHERE settings.key = 'coordination:peers' AND one.type = 'object'"
                .into(),
            // What it says of itself comes anew with each link. Its name does too, until a person gives it another.
            Self::Contact => "SELECT one.value ->> 'coreId', json_remove(one.value, '$.lastSeenAt', '$.syncPending',
                  '$.announced', '$.url', '$.lan', '$.offers', '$.capabilities', '$.bot', '$.machine', '$.group',
                  iif(one.value ->> 'name' = one.value ->> 'machine', '$.name', '$.machine'))
                FROM settings, json_each(settings.value) AS one
                WHERE settings.key = 'contacts' AND one.type = 'object'"
                .into(),
            // Each has the name of its contact as well, which follows that of the contact. The last is where a contact
            // answers, which it says itself.
            Self::Between => "SELECT settings.key || '/' || CASE json_type(settings.value)
                  WHEN 'array' THEN iif(one.type = 'object', one.value ->> 'id', NULL) ELSE one.key END,
                  one.type || ' ' ||
                  coalesce(iif(one.type = 'object', json_remove(one.value, '$.contact'), one.value), '')
                FROM settings, json_each(settings.value) AS one
                WHERE settings.key IN ('contacts:cards', 'contacts:flags', 'contacts:invites', 'contacts:mailboxes',
                  'contacts:recent', 'contacts:relations', 'contacts:relations-ended', 'contacts:requests')
                UNION ALL SELECT 'contacts/' || (one.value ->> 'coreId'),
                  json_array(one.value ->> 'url', one.value ->> 'lan')
                FROM settings, json_each(settings.value) AS one
                WHERE settings.key = 'contacts' AND one.type = 'object'"
                .into(),
            // What waits to be said to the other side goes by itself, and nothing new does without a change here.
            Self::Association => "SELECT own.data ->> 'id', json_array(own.data, contact_id, project_id,
                  (SELECT value FROM settings WHERE key = 'shared-compute-host:' || (own.data ->> 'id')),
                  (SELECT data FROM shared_review_config WHERE association_id = own.data ->> 'id'),
                  (SELECT group_concat(data) FROM shared_file_overrides
                    WHERE data ->> '$.value.sharedProjectId' = own.data ->> 'id'))
                FROM shared_projects AS own"
                .into(),
            Self::Job => "SELECT (data ->> '$.job.id') || '/' || (data ->> 'role'), data FROM shared_compute_jobs".into(),
            // What the pass of a routine had taken waits again once that Boite ended.
            Self::Fact => "SELECT substr(settings.key, 16) || '/' || (one.value ->> 'key'), one.value ->> 'text'
                FROM settings, json_each(settings.value, '$.facts') AS one WHERE settings.key GLOB 'agents:pending:*'
                UNION ALL SELECT substr(settings.key, 16) || '/' || (one.value ->> 'key'), one.value ->> 'prompt'
                FROM settings, json_each(settings.value, '$.events') AS one WHERE settings.key GLOB 'agents:pending:*'
                UNION ALL SELECT (settings.value ->> 'agentId') || '/' || (one.value ->> 'key'), one.value ->> 'text'
                FROM settings, json_each(settings.value, '$.facts') AS one
                WHERE settings.key GLOB 'agents:apart-run:*'"
                .into(),
            Self::Pull => "SELECT substr(settings.key, 17) || '/' || one.key,
                  coalesce(one.value -> 'pr', '') || coalesce(one.value -> 'below', '')
                FROM settings, json_each(settings.value) AS one WHERE settings.key GLOB 'resident-follow:*'"
                .into(),
            Self::Wake => "SELECT one.key, one.value ->> '$.wake.at' FROM settings, json_each(settings.value) AS one
                WHERE settings.key = 'scheduled-wakes'"
                .into(),
            Self::Server => "SELECT one.value ->> 'id', one.value FROM settings, json_each(settings.value) AS one
                WHERE settings.key = 'mcp:servers'"
                .into(),
            // What the one that comes with Boite is for changes with each version.
            Self::Profile => "SELECT id, json_remove(data, '$.revision', '$.updatedAt',
                  iif(data ->> 'builtin' IS NULL, '$.revision', '$.domain'),
                  iif(data ->> 'builtin' IS NULL, '$.revision', '$.instructions'))
                FROM agent_entities WHERE kind = 'profile'"
                .into(),
            Self::Routine => {
                of_mochi("routine", "nextAt lastTurnId lastScheduledAt lastOutcome checkSeen quietRun")
            }
            Self::Trigger => of_mochi(
                "trigger",
                "configRevision lastFiredAt lastOutcome lastOutcomeAt watchUnavailable watchUnavailableReason",
            ),
            Self::Mailbox => of_mochi("mailbox", "withheld setAside"),
            Self::Remote => of_mochi("remote", "configRevision lastCall lastNotice"),
            // Its pull requests come by themselves.
            Self::Desk => "SELECT substr(settings.key, 17) || '/' || one.key, json_remove(one.value, '$.pr', '$.below')
                FROM settings, json_each(settings.value) AS one WHERE settings.key GLOB 'resident-follow:*'"
                .into(),
            // They are no rows.
            Self::File => String::new(),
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
    /// The digests of the last look.
    last: BTreeMap<Kind, BTreeMap<String, String>>,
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

    /// Whether one is gone there. Another that cannot be read is still there.
    pub fn lost(&self, kind: Kind, name: impl Display) -> bool {
        self.moved.get(&kind).and_then(|moved| moved.get(&name.to_string())) == Some(&false)
    }

    /// Whether a [file](super::servers) beside the journal says something else of one thing. When it says nothing any
    /// more, that one stays here.
    pub fn says(&self, file: &str, thing: impl Display) -> bool {
        let name = format!("{file}/{thing}");
        self.has(Kind::File, &name) && !self.lost(Kind::File, &name)
    }

    /// Whether one was this when that Boite was last looked at.
    pub fn was(&self, kind: Kind, name: impl Display, what: &str) -> bool {
        self.last.get(&kind).and_then(|last| last.get(&name.to_string())) == Some(&digest(what))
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
            let things = match if kind == Kind::File { self.files() } else { self.things(&sql) } {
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
                since.last.insert(kind, last);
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

pub(super) fn digest(text: &str) -> String {
    token::hash(text)[..16].into()
}
