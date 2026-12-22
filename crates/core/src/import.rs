//! Brings in the journal of the Boite that this one takes over from.
//!
//! Accounts and projects are there before the core serves, the conversations follow behind everything else. The old
//! folder is only read, and that Boite may still be at work in it: what is said there later comes in the next time.
//! The conversations that moved last come first, and each is there once all that was said in it is, for its own row is
//! written last. A mochi comes in with its conversation, before those of others.

use crate::{
    App, attachments,
    error::{Error, Result, log, refuse},
    incidents,
    messages::{self, Place},
    mochis::{self, Former},
    projects, pulls,
    store::Db,
    todos, turns,
};
use api::{
    AccountId, MessageId, MochiSessionId, ProjectId, ThreadId, Time,
    accounts::Account,
    artifacts::HEAVIEST,
    incidents::Incident,
    merge,
    messages::{Artifact, Attachment, File, Head, Image, Kind, Part, Role},
    mochis::{Config, Grant, Profile, Session},
    projects::{Category, Project},
    routines::Routine,
    threads::Thread,
    turns::{Execution, Turn},
};
use rusqlite::{Connection, OpenFlags, Params};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json, value::RawValue};
use std::{
    cell::Cell,
    collections::HashMap,
    fmt::Display,
    path::{Path, PathBuf},
    slice,
    thread::Builder,
    time::{Duration, Instant},
};

/// The version of the old journal that gave it the columns read here.
const OLDEST: i64 = 55;
/// One change writes this many messages at most, or bytes: every other change waits for it.
const MESSAGES: usize = 200;
const BYTES: usize = 4 << 20;
/// How much of the log of our journal is filled before it goes into the file.
const LOG: usize = 64 << 20;
/// Where the places of what comes in start: before those of all that is said here, for a search looks at the last
/// places first. There is room for a million parts in a message.
const FIRST: i64 = -1 << 60;
const PARTS: u32 = 20;

// The rows of the old journal, in the shape they have here.

const ACCOUNT_ROWS: &str = "
    SELECT json_object('id', id, 'providerId', provider_id, 'label', label, 'isolationDir', isolation_dir,
      'status', status, 'identity', identity, 'createdAt', created_at)
    FROM accounts ORDER BY rowid";

const PROJECT_ROWS: &str = "
    SELECT json_object('id', id, 'name', name, 'path', path, 'createdAt', created_at,
      'archived', json(iif(archived, 'true', 'null')),
      'worktreeDefault', json(CASE worktree_default WHEN 1 THEN 'true' WHEN 0 THEN 'false' END),
      'category', (SELECT value ->> ('$.placed.' || projects.id) FROM settings WHERE key = 'project-categories'))
    FROM projects WHERE removed_at IS NULL ORDER BY rowid";

/// Those of a council or of a mochi are part of something else, which does not come in yet.
const THREAD_IDS: &str = "
    SELECT threads.id FROM threads LEFT JOIN projects ON projects.id = project_id
    WHERE removed_at IS NULL AND threads.id NOT IN (SELECT thread_id FROM thread_deletions)
      AND team_id IS NULL AND debate_id IS NULL AND NOT coalesce(incognito, 0)
      AND (agent_session_id IS NULL OR agent_session_id IN (
        SELECT sessions.id FROM agent_entities AS sessions JOIN agent_entities AS profiles
          ON profiles.kind = 'profile' AND profiles.id = sessions.data ->> 'agentId'
        WHERE sessions.kind = 'session' AND profiles.data ->> 'builtin' IS NULL))
    ORDER BY agent_session_id IS NULL, updated_at DESC";

const THREAD_ROW: &str = "
    SELECT json_object('id', id, 'projectId', project_id, 'parentThreadId', parent_thread_id,
      'forkOrigin', json(fork_origin), 'title', title, 'titleSource', title_source,
      'agentSessionId', agent_session_id, 'providerId', provider_id,
      'accountId', account_id, 'model', model, 'effort', effort, 'speed', speed, 'permissionMode', permission_mode,
      'cwd', cwd, 'branch', branch, 'worktreeStart', json(worktree_start),
      'worktreeRemoved', json((SELECT value FROM settings WHERE key = 'worktree-removed:' || id)),
      'folderGone', json((SELECT value FROM settings WHERE key = 'folder-gone:' || id)),
      'selectionVersion', selection_version, 'sessionId', session_id, 'sessionGeneration', session_generation,
      'sessionResumeAt', session_resume_at, 'status', iif(status = 'error', 'error', 'idle'),
      'context', json(context), 'unread', json(iif(unread, 'true', 'false')),
      'archived', json(iif(archived, 'true', 'false')), 'pinned', json(iif(pinned, 'true', 'false')),
      'doneAt', done_at, 'archivedAt', archived_at, 'createdAt', created_at, 'updatedAt', updated_at)
    FROM threads WHERE id = ?1";

/// Nothing goes on here by itself: what was waiting or under way there was stopped. A turn of a time that did not say
/// what it ran on has `?2`. Before `buckets`, Codex counted what its cache gave back twice, and Claude Code did not say
/// that it kept what it wrote for an hour.
const TURN_ROWS: &str = "
    SELECT json_object('id', id, 'threadId', thread_id,
      'status', iif(status IN ('queued', 'running'), 'stopped', status), 'queuedAt', queued_at,
      'startedAt', started_at, 'finishedAt', coalesce(finished_at, started_at, queued_at),
      'usage', CASE coalesce(usage ->> 'buckets', execution ->> 'providerId')
        WHEN 'codex' THEN json_set(usage, '$.inputTokens', max(0,
          (usage ->> 'inputTokens') - (usage ->> 'cacheReadTokens') - (usage ->> 'cacheWriteTokens')))
        WHEN 'claude' THEN json_set(usage, '$.cacheWriteHourTokens', usage ->> 'cacheWriteTokens')
        ELSE json(usage) END,
      'error', error, 'execution', json(coalesce(execution, ?2)), 'checkpoint', json(checkpoint))
    FROM turns WHERE thread_id = ?1 ORDER BY rowid";

const MESSAGE_ROWS: &str = "
    SELECT rowid, parts, json_object('id', id, 'threadId', thread_id, 'turnId', turn_id, 'role', role,
      'state', iif(state = 'streaming', 'complete', state), 'createdAt', created_at)
    FROM messages WHERE thread_id = ?1 ORDER BY rowid";

/// The old journal, and what ours calls the accounts and projects that both know.
pub struct Old {
    app: &'static App,
    folder: PathBuf,
    db: Connection,
    accounts: HashMap<AccountId, AccountId>,
    projects: HashMap<ProjectId, ProjectId>,
    /// How much was written since the log was last emptied.
    logged: Cell<usize>,
    said: Cell<usize>,
}

/// A message on its way in: its place there, and its parts as the journal has them, or as one of our files.
struct Said {
    place: i64,
    head: Head,
    parts: Vec<Kept>,
}

enum Kept {
    Packed(String, Option<Vec<u8>>),
    File(Box<Part>),
}

impl Old {
    /// Opens the journal in the data folder of the old Boite, and brings in its accounts and its projects.
    pub fn open(app: &'static App, folder: &Path) -> Result<Self> {
        let path = folder.join("journal.db");
        let opened = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|db| Ok((db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?, db)));
        let (version, db) = match opened {
            Ok(opened) => opened,
            Err(error) => refuse!("{} cannot be read: {error}", path.display()),
        };
        if version < OLDEST {
            refuse!("{} is of an older Boite. Update that one, open it once, then try again.", path.display());
        }
        db.busy_timeout(Duration::from_secs(5))?;
        let (logged, said) = Default::default();
        let folder = folder.into();
        let mut old = Self { app, folder, db, accounts: HashMap::new(), projects: HashMap::new(), logged, said };
        (old.accounts, old.projects) = (old.accounts()?, old.projects()?);
        Ok(old)
    }

    /// Every row a statement gives.
    fn rows<T: DeserializeOwned>(&self, sql: &str, params: impl Params) -> Result<Vec<T>> {
        let mut rows = self.db.prepare_cached(sql)?;
        let texts = rows.query_map(params, |row| row.get::<_, String>(0))?;
        texts.map(|text| Ok(serde_json::from_str(&text?)?)).collect()
    }

    /// What the old Boite keeps of one thing beside its row.
    fn kept<T: DeserializeOwned + Default>(&self, what: &str, id: impl Display) -> Result<T> {
        let kept = self.rows("SELECT value FROM settings WHERE key = ?1", [format!("{what}:{id}")])?.pop();
        Ok(kept.unwrap_or_default())
    }

    /// An account is the login its folder holds. Both Boites share it.
    fn accounts(&self) -> Result<HashMap<AccountId, AccountId>> {
        let accounts = self.rows::<Account>(ACCOUNT_ROWS, [])?;
        self.app.write(|tx| {
            let mut names = HashMap::new();
            for account in accounts {
                let same = "SELECT id FROM accounts WHERE provider = ?1 AND data ->> 'isolationDir' IS ?2";
                let known = tx.one(same, (&account.provider_id, &account.isolation_dir))?;
                if known.is_none() {
                    tx.put(&account)?;
                }
                names.insert(account.id, known.unwrap_or(account.id));
            }
            Ok(names)
        })
    }

    fn projects(&self) -> Result<HashMap<ProjectId, ProjectId>> {
        let projects = self.rows::<Project>(PROJECT_ROWS, [])?;
        let groups = "SELECT value -> '$.categories' FROM settings WHERE key = 'project-categories'";
        let groups = self.rows::<Vec<Category>>(groups, [])?.pop().unwrap_or_default();
        let todos = projects.iter().map(|project| self.kept("todos", project.id)).collect::<Result<Vec<_>>>()?;
        let mut incidents = HashMap::new();
        for Project { id, .. } in &projects {
            let mut register: Value = self.kept("incidents", id)?;
            match serde_json::from_value::<Option<Vec<Incident>>>(register["incidents"].take()) {
                Ok(known) => drop(incidents.insert(*id, known.unwrap_or_default())),
                Err(error) => log!("the incidents of {id} stay behind: {error}"),
            }
        }
        self.app.write(|tx| {
            if tx.document::<Vec<Category>>(projects::CATEGORIES)?.is_empty() {
                tx.put_document(projects::CATEGORIES, &groups)?;
            }
            let mut names = HashMap::new();
            for (project, todos) in projects.into_iter().zip(todos) {
                let known = tx.one("SELECT id FROM projects WHERE data ->> 'path' = ?1", [&project.path])?;
                if known.is_none() {
                    tx.put(&Project { kind: projects::kind(&project.path), ..project.clone() })?;
                    todos::take_over(tx, project.id, todos)?;
                    incidents::take_over(tx, project.id, incidents.remove(&project.id).unwrap_or_default())?;
                }
                names.insert(project.id, known.unwrap_or(project.id));
            }
            Ok(names)
        })
    }

    /// Brings in the conversations, on a thread of its own.
    pub fn start(self) -> Result<()> {
        let bring = move || {
            let started = Instant::now();
            match self.conversations() {
                Ok((brought, failed)) => log!(
                    "import: {brought} conversations with {} messages in {:.0?}, {failed} could not be read",
                    self.said.get(),
                    started.elapsed()
                ),
                Err(error) => log!("import: it stopped, and goes on the next time: {error:?}"),
            }
        };
        Builder::new().name("import".into()).spawn(bring)?;
        Ok(())
    }

    /// Says how many came in, and how many hold something this build cannot read.
    fn conversations(&self) -> Result<(usize, usize)> {
        let ids = self.db.prepare(THREAD_IDS)?.query_map([], |row| row.get(0))?.collect::<Result<Vec<_>, _>>()?;
        log!("import: {} conversations to look at", ids.len());
        let (mut brought, mut failed) = (0, 0);
        for id in ids {
            match self.conversation(id) {
                Ok(came) => brought += usize::from(came),
                Err(Error::Internal(error)) if error.is::<serde_json::Error>() => {
                    log!("import: {id} stays there: {error}");
                    failed += 1;
                }
                Err(error) => return Err(error),
            }
        }
        // The rows of the projects count the conversations that were put away.
        self.app.write(|tx| {
            self.projects.values().for_each(|id| tx.project_changed(*id));
            Ok(())
        })?;
        Ok((brought, failed))
    }

    /// Whether it came in.
    fn conversation(&self, id: ThreadId) -> Result<bool> {
        // One moment of the old journal, whatever is said there meanwhile.
        let _moment = self.db.unchecked_transaction()?;
        let Some(mut thread) = self.rows::<Thread>(THREAD_ROW, [id])?.pop() else { return Ok(false) };
        if !self.app.read(|view| is_due(view, &thread))? {
            return Ok(false);
        }
        thread.account_id = self.account(thread.account_id);
        thread.project_id = thread.project_id.map(|id| self.projects.get(&id).copied().unwrap_or(id));
        // What an import that was cut left, or what came in before.
        self.app.write(|tx| messages::remove_all(tx, id))?;

        let mut rows = self.db.prepare_cached(MESSAGE_ROWS)?;
        let mut rows = rows.query([id])?;
        let (mut step, mut bytes) = (vec![], 0);
        while let Some(row) = rows.next()? {
            let (place, parts, head) = (row.get(0)?, row.get_ref(1)?.as_str()?, row.get_ref(2)?.as_str()?);
            let head = serde_json::from_str::<Head>(head)?;
            if head.role == Role::User {
                thread.last_user_message_at = Some(head.created_at);
            }
            let parts = serde_json::from_str::<Vec<Box<RawValue>>>(parts)?.into_iter().enumerate();
            let parts = parts.map(|(index, part)| self.part(head.id, index, part.get())).collect::<Result<Vec<_>>>()?;
            bytes += parts.iter().map(Kept::len).sum::<usize>();
            step.push(Said { place, head, parts });
            if step.len() == MESSAGES || bytes > BYTES {
                self.write(&step, bytes)?;
                (step, bytes) = (vec![], 0);
            }
        }
        self.write(&step, bytes)?;

        let mut turns = self.rows::<Turn>(TURN_ROWS, (id, serde_json::to_string(&turns::execution(&thread))?))?;
        for Turn { execution, .. } in &mut turns {
            *execution = Execution { account_id: self.account(execution.account_id), ..execution.clone() };
        }
        let links = self.kept("linked-pull-requests", id)?;
        let mochi = thread.agent_session_id.map(|session| self.mochi(session)).transpose()?.flatten();
        self.app.write(|tx| {
            turns.iter().try_for_each(|turn| tx.put(turn))?;
            tx.put(&thread)?;
            if let Some(mochi) = mochi {
                mochis::take_over(tx, mochi)?;
            }
            pulls::take_over(tx, id, links)?;
            tx.put_document(&mark(id), &thread.updated_at)
        })?;
        Ok(true)
    }

    /// A mochi, which comes in with its conversation. Its folder stays where it is.
    fn mochi(&self, session: MochiSessionId) -> Result<Option<Former>> {
        let of_kind = "SELECT data FROM agent_entities WHERE kind = ?1 AND id = ?2";
        let Some(session) = self.rows::<Session>(of_kind, ("session", session))?.pop() else { return Ok(None) };
        let Some(mut profile) = self.rows::<Profile>(of_kind, ("profile", session.agent_id))?.pop() else {
            return Ok(None);
        };
        profile.own.selection.account_id = self.account(profile.own.selection.account_id);
        for project in profile.own.project_ids.iter_mut().flatten() {
            *project = self.projects.get(project).copied().unwrap_or(*project);
        }
        let mut config = self.kept::<Option<Config>>("agents:runtime", profile.id)?;
        if let Some(config) = &mut config {
            for route in config.allowed_routes.iter_mut().chain(&mut config.subagents.profiles) {
                route.account_id = self.account(route.account_id);
            }
        }
        let setting = "SELECT value FROM settings WHERE key = ?1";
        let mut grants = self.rows::<Vec<Grant>>(setting, ["agents:account-grants"])?.pop().unwrap_or_default();
        for grant in &mut grants {
            grant.account_id = self.account(grant.account_id);
        }
        let routines =
            "SELECT data FROM agent_entities WHERE kind = 'routine' AND data ->> 'agentId' = ?1 ORDER BY rowid";
        let routines = self.rows::<Routine>(routines, [profile.id])?;
        let brain = match self.rows::<PathBuf>(setting, ["agents:brain-root"])?.pop() {
            None => self.folder.join("agent-workspaces").join(profile.id.to_string()).join("brain"),
            Some(root) => root.join(self.kept::<PathBuf>("agents:brain-dir", profile.id)?),
        };
        Ok(Some(Former { profile, session, config, routines, brain, grants }))
    }

    fn account(&self, id: AccountId) -> AccountId {
        self.accounts.get(&id).copied().unwrap_or(id)
    }

    /// A part as our journal has it. What this build has no field for stays in it.
    fn part(&self, message: MessageId, index: usize, part: &str) -> Result<Kept> {
        let mut whole = self.whole(message, index, part)?;
        let mut part = serde_json::from_str::<Part>(&whole).unwrap_or(Part::Unknown);
        // The index of the words knows a text by the start of its JSON.
        if matches!(part, Part::Text(_)) && !whole.starts_with(r#"{"type":"text""#) {
            whole = serde_json::to_string(&part)?;
        }
        if self.settled(&mut part) {
            return Ok(Kept::File(part.into()));
        }
        if let Part::Tool(call) = &mut part {
            agents::describe(call);
            whole = merge(&whole, &json!({ "deed": call.deed, "lines": call.lines.unwrap_or_default() }).to_string());
        }
        let (head, body) = messages::pack(&part, whole)?;
        Ok(Kept::Packed(head, body))
    }

    /// The part with its long texts, which the old journal has in a table of their own.
    fn whole(&self, message: MessageId, index: usize, part: &str) -> Result<String> {
        const APART: &str = "$blob";
        if !part.contains(APART) {
            return Ok(part.into());
        }
        let mut fields = serde_json::from_str::<Map<String, Value>>(part)?;
        let Some(Value::Array(apart)) = fields.remove(APART) else { return Ok(part.into()) };
        let sql = "SELECT data, codec FROM part_blobs WHERE message_id = ?1 AND part_index = ?2 AND field = ?3";
        let mut texts = self.db.prepare_cached(sql)?;
        for name in apart.iter().filter_map(Value::as_str) {
            let text = texts.query_row((message, index as i64, name), |row| {
                Ok((row.get_ref(0)?.as_bytes()?.to_vec(), row.get::<_, i64>(1)? == 1))
            });
            let text = match text? {
                (data, true) => zstd::decode_all(&*data)?,
                (data, false) => data,
            };
            fields.insert(name.into(), String::from_utf8(text)?.into());
        }
        Ok(serde_json::to_string(&fields)?)
    }

    /// Puts the file of a part among ours. Says whether it did: a part may have none, or one we would not take.
    fn settled(&self, part: &mut Part) -> bool {
        let (kind, mime_type, data, name) = match part {
            Part::Image(Image { mime_type, data, alt, .. }) => (Kind::Image, mime_type, data, alt),
            Part::File(File { mime_type, data, name, .. }) => (Kind::File, mime_type, data, name),
            Part::Artifact(Artifact { id, mime_type, name, .. }) => {
                let file = self.folder.join("artifacts").join(&id);
                let kept = attachments::copy(self.app, &file, name, mime_type, HEAVIEST);
                return kept.map(|file| *id = file.id).is_ok();
            }
            _ => return false,
        };
        let mut file = Attachment { kind, mime_type: mime_type.clone(), data: data.clone(), name: name.clone() };
        let settled = attachments::settle(self.app, slice::from_mut(&mut file), &[]).is_ok();
        if settled {
            *data = file.data;
        }
        settled
    }

    fn write(&self, step: &[Said], bytes: usize) -> Result<()> {
        self.app.write(|tx| {
            for Said { place, head, parts } in step {
                let message = tx.insert("INSERT INTO messages (data) VALUES (?1)", [serde_json::to_string(head)?])?;
                for (index, part) in parts.iter().enumerate() {
                    match part {
                        Kept::File(part) => drop(messages::put(tx, Place { message, index }, part)?),
                        Kept::Packed(head, body) => {
                            let sql = "INSERT INTO parts (seq, message, idx, head, body) VALUES (?1, ?2, ?3, ?4, ?5)";
                            let seq = FIRST + (place << PARTS) + index as i64;
                            tx.execute(sql, (seq, message, index as i64, head, body))?;
                        }
                    }
                }
            }
            Ok(())
        })?;
        self.said.set(self.said.get() + step.len());
        self.logged.set(self.logged.get() + bytes);
        if self.logged.get() > LOG {
            self.app.store.flush()?;
            self.logged.set(0);
        }
        Ok(())
    }
}

impl Kept {
    fn len(&self) -> usize {
        match self {
            Self::Packed(head, body) => head.len() + body.as_ref().map_or(0, Vec::len),
            Self::File(_) => 0,
        }
    }
}

/// The document that says up to when a conversation came in. It outlives the conversation: one that a person removed
/// here does not come back.
fn mark(id: ThreadId) -> String {
    format!("imported:{id}")
}

/// Whether there is something to bring in: it never came, or it went on there and not here.
fn is_due(db: &Db, old: &Thread) -> Result<bool> {
    let came = db.document::<Option<Time>>(&mark(old.id))?;
    let here = db.find::<Thread>(old.id)?.map(|thread| thread.updated_at);
    Ok(came == here && came < Some(old.updated_at))
}
