//! Brings in the journal of the Boite that this one takes over from.
//!
//! Accounts, projects and [what is of the machine](machine) are there before the core serves, the conversations follow
//! behind everything else. The old folder is only read, and that Boite may still be at work in it: what is said there
//! later comes in the next time. The conversations that moved last come first, and each is there once all that was said
//! in it is, for its own row is written last, with [what is kept beside it](beside). [Mochis](mochi) come before others.
//!
//! Nothing that comes in starts by itself, whatever was under way there. What cannot be read is told, and stays there.

mod beside;
mod machine;
mod messages;
mod mochi;
mod servers;

use crate::{
    App,
    error::{Error, Result, log, refuse},
    incidents, projects, speech,
    store::{Db, Tx},
    todos, turns,
};
use api::{
    AccountId, ProjectId, ThreadId, Time,
    accounts::Account,
    incidents::Incident,
    messages::Role,
    projects::{Category, Project},
    threads::Thread,
    turns::Turn,
};
use messages::Kept;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Params};
use serde::de::DeserializeOwned;
use std::{
    cell::Cell,
    collections::HashMap,
    fmt::Display,
    io,
    path::{Path, PathBuf},
    thread::Builder,
    time::{Duration, Instant},
};

/// The version of the old journal that gave it the columns read here.
const OLDEST: i64 = 55;
/// One change writes this many messages at most, or bytes: every other change waits for it.
const MESSAGES: usize = 200;
const BYTES: usize = 4 << 20;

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

const THREAD_IDS: &str = "
    SELECT threads.id FROM threads LEFT JOIN projects ON projects.id = project_id
    WHERE removed_at IS NULL AND threads.id NOT IN (SELECT thread_id FROM thread_deletions)
      AND team_id IS NULL AND NOT coalesce(incognito, 0)
      AND (agent_session_id IS NULL OR agent_session_id IN (
        SELECT sessions.id FROM agent_entities AS sessions JOIN agent_entities AS profiles
          ON profiles.kind = 'profile' AND profiles.id = sessions.data ->> 'agentId'
        WHERE sessions.kind = 'session' AND profiles.data ->> 'builtin' IS NULL))
    ORDER BY agent_session_id IS NULL, updated_at DESC";

/// The salon of a council is a child here, of the conversation that started it.
const THREAD_ROW: &str = "
    SELECT json_object('id', id, 'projectId', project_id, 'councilId', debate_id, 'parentThreadId',
      coalesce(parent_thread_id, (SELECT parent_thread_id FROM debates WHERE debates.id = debate_id)),
      'forkOrigin', json(fork_origin), 'title', title, 'titleSource', title_source,
      'agentSessionId', agent_session_id, 'providerId', provider_id,
      'accountId', account_id, 'model', model, 'effort', effort, 'speed', speed, 'permissionMode', permission_mode,
      'cwd', cwd, 'branch', branch, 'worktreeStart', json(worktree_start),
      'worktreeRemoved', json((SELECT value FROM settings WHERE key = 'worktree-removed:' || id)),
      'folderGone', json((SELECT value FROM settings WHERE key = 'folder-gone:' || id)),
      'selectionVersion', selection_version, 'sessionId', session_id, 'sessionGeneration', session_generation,
      'sessionResumeAt', session_resume_at, 'status', iif(status = 'error', 'error', 'idle'),
      'context', json(context), 'contextMode', json(context_mode), 'unread', json(iif(unread, 'true', 'false')),
      'archived', json(iif(archived, 'true', 'false')), 'pinned', json(iif(pinned, 'true', 'false')),
      'doneAt', done_at, 'archivedAt', archived_at, 'createdAt', created_at, 'updatedAt', updated_at)
    FROM threads WHERE id = ?1";

/// Nothing goes on here by itself: what was waiting or under way there was stopped. A turn of a time that did not say
/// what it ran on has `?2`.
fn turn_rows() -> String {
    let usage = used("execution ->> 'providerId'");
    format!(
        "SELECT json_object('id', id, 'threadId', thread_id,
           'status', iif(status IN ('queued', 'running'), 'stopped', status), 'queuedAt', queued_at,
           'startedAt', started_at, 'finishedAt', coalesce(finished_at, started_at, queued_at), 'usage', {usage},
           'error', error, 'execution', json(coalesce(execution, ?2)), 'checkpoint', json(checkpoint))
         FROM turns WHERE thread_id = ?1 ORDER BY rowid"
    )
}

/// What a turn of this provider used. Before `buckets`, Codex counted what its cache gave back twice, and Claude Code
/// did not say that it kept what it wrote for an hour.
fn used(provider: &str) -> String {
    format!(
        "CASE coalesce(usage ->> 'buckets', {provider})
           WHEN 'codex' THEN json_set(usage, '$.inputTokens', max(0,
             (usage ->> 'inputTokens') - (usage ->> 'cacheReadTokens') - (usage ->> 'cacheWriteTokens')))
           WHEN 'claude' THEN json_set(usage, '$.cacheWriteHourTokens', usage ->> 'cacheWriteTokens')
           ELSE json(usage) END"
    )
}

const MESSAGE_ROWS: &str = "
    SELECT rowid, parts, json_object('id', id, 'threadId', thread_id, 'turnId', turn_id, 'role', role,
      'state', iif(state = 'streaming', 'complete', state), 'createdAt', created_at)
    FROM messages WHERE thread_id = ?1 ORDER BY rowid";

/// The Boite that this one takes over from.
#[derive(Clone, Copy)]
pub struct Import<'a> {
    /// Its data folder.
    pub folder: &'a Path,
    /// Whether this core is that machine from now on, for its devices and its group. Two that are would be a fault, so
    /// the other must not run any more.
    pub identity: bool,
}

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
    /// How much could not be read.
    unread: Cell<usize>,
}

impl Old {
    /// Opens the journal in the data folder of the old Boite, and brings in all but its conversations.
    pub fn open(app: &'static App, Import { folder, identity }: Import) -> Result<Self> {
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
        let (accounts, projects, logged, said, unread) = Default::default();
        let mut old = Self { app, folder: folder.into(), db, accounts, projects, logged, said, unread };
        (old.accounts, old.projects) = (old.accounts()?, old.projects()?);
        old.machine()?;
        if identity {
            old.group()?;
        }
        old.servers()?;
        speech::take_over(app, folder)?;
        Ok(old)
    }

    /// Every row a statement gives.
    fn rows<T: DeserializeOwned>(&self, sql: &str, params: impl Params) -> Result<Vec<T>> {
        let mut rows = self.db.prepare_cached(sql)?;
        let texts = rows.query_map(params, |row| row.get::<_, String>(0))?;
        texts.map(|text| Ok(serde_json::from_str(&text?)?)).collect()
    }

    /// The rows that go with something larger, `what` for the log. It comes in without those that cannot be read.
    fn beside<T: DeserializeOwned>(&self, what: impl Display, sql: &str, params: impl Params) -> Result<Vec<T>> {
        let mut rows = self.db.prepare_cached(sql)?;
        let mut found = vec![];
        for text in rows.query_map(params, |row| row.get::<_, String>(0))? {
            match text.map_err(Into::into).and_then(|text| Ok(serde_json::from_str(&self.ours(text))?)) {
                Ok(row) => found.push(row),
                Err(error) => self.stays(&what, error)?,
            }
        }
        Ok(found)
    }

    /// A row that a conversation is nothing without: when it cannot be read, both stay there.
    fn needed<T: DeserializeOwned>(&self, sql: &str, params: impl Params) -> Result<Option<T>> {
        let text = self.db.prepare_cached(sql)?.query_row(params, |row| row.get(0)).optional()?;
        Ok(text.map(|text| serde_json::from_str(&self.ours(text))).transpose()?)
    }

    fn setting<T: DeserializeOwned + Default>(&self, key: &str) -> Result<T> {
        let found = self.beside::<Option<T>>(key, "SELECT value FROM settings WHERE key = ?1", [key])?.pop();
        Ok(found.flatten().unwrap_or_default())
    }

    /// What the old Boite keeps of one thing beside its row.
    fn kept<T: DeserializeOwned + Default>(&self, what: &str, id: impl Display) -> Result<T> {
        self.setting(&format!("{what}:{id}"))
    }

    /// With the names that accounts and projects have here, wherever they are in it.
    fn ours(&self, text: String) -> String {
        let accounts = self.accounts.iter().map(|(there, here)| (there.as_str(), here.as_str()));
        let projects = self.projects.iter().map(|(there, here)| (there.as_str(), here.as_str()));
        let other = accounts.chain(projects).filter(|(there, here)| there != here);
        other.fold(text, |text, (there, here)| text.replace(there, here))
    }

    /// Something cannot be read. An error that is not of that thing alone comes back.
    fn stays(&self, what: impl Display, error: anyhow::Error) -> Result<()> {
        let is_its_own = match error.downcast_ref() {
            // What SQLite says of a text that is not JSON.
            Some(rusqlite::Error::SqliteFailure(error, _)) => error.code == ErrorCode::Unknown,
            _ => !error.is::<io::Error>(),
        };
        if !is_its_own {
            return Err(error.into());
        }
        // An error may quote what a person wrote.
        let said = error.to_string();
        let (head, tail) = (said.split('"').next().unwrap_or_default(), said.rsplit('"').next().unwrap_or_default());
        log!("import: {what} stays there: {head}{}", if head.len() < said.len() { tail } else { "" });
        self.unread.set(self.unread.get() + 1);
        Ok(())
    }

    /// An account is the login its folder holds. Both Boites share it.
    fn accounts(&self) -> Result<HashMap<AccountId, AccountId>> {
        let accounts = self.beside::<Account>("an account", ACCOUNT_ROWS, [])?;
        self.app.write(|tx| {
            let mut names = HashMap::new();
            for account in accounts {
                let same = "SELECT id FROM accounts WHERE provider = ?1 AND data ->> 'isolationDir' IS ?2";
                let known = tx.one(same, (&account.provider_id, &account.isolation_dir))?;
                if is_new(tx, account.id)? && known.is_none() {
                    tx.put(&account)?;
                }
                names.insert(account.id, known.unwrap_or(account.id));
            }
            Ok(names)
        })
    }

    fn projects(&self) -> Result<HashMap<ProjectId, ProjectId>> {
        let projects = self.beside::<Project>("a project", PROJECT_ROWS, [])?;
        let groups = "SELECT value -> '$.categories' FROM settings WHERE key = 'project-categories'";
        let groups = self.beside::<Vec<Category>>("the groups", groups, [])?.pop().unwrap_or_default();
        let (mut todos, mut incidents) = (vec![], vec![]);
        for Project { id, .. } in &projects {
            todos.push(self.kept("todos", id)?);
            let known = "SELECT value -> '$.incidents' FROM settings WHERE key = ?1";
            let known = self.beside::<Vec<Incident>>(format!("incidents:{id}"), known, [format!("incidents:{id}")])?;
            incidents.push(known.into_iter().flatten().collect());
        }
        self.app.write(|tx| {
            if tx.document::<Vec<Category>>(projects::CATEGORIES)?.is_empty() {
                tx.put_document(projects::CATEGORIES, &groups)?;
            }
            let mut names = HashMap::new();
            for ((project, todos), incidents) in projects.into_iter().zip(todos).zip(incidents) {
                let mut known = tx.one("SELECT id FROM projects WHERE data ->> 'path' = ?1", [&project.path])?;
                if is_new(tx, project.id)? && known.is_none() {
                    tx.put(&Project { kind: projects::kind(&project.path), ..project.clone() })?;
                    todos::take_over(tx, project.id, todos)?;
                    incidents::take_over(tx, project.id, incidents)?;
                    known = Some(project.id);
                }
                // One that a person removed here takes its conversations with it.
                names.extend(known.map(|known| (project.id, known)));
            }
            Ok(names)
        })
    }

    /// Brings in the conversations, on a thread of its own.
    pub fn start(self) -> Result<()> {
        let bring = move || {
            let started = Instant::now();
            match self.conversations() {
                Ok(brought) => log!(
                    "import: {brought} conversations with {} messages in {:.0?}, {} things could not be read",
                    self.said.get(),
                    started.elapsed(),
                    self.unread.get()
                ),
                Err(error) => log!("import: it stopped, and goes on the next time: {error:?}"),
            }
        };
        Builder::new().name("import".into()).spawn(bring)?;
        Ok(())
    }

    /// Says how many came in.
    fn conversations(&self) -> Result<usize> {
        self.spent()?;
        let ids = self.db.prepare(THREAD_IDS)?.query_map([], |row| row.get(0))?.collect::<Result<Vec<_>, _>>()?;
        log!("import: {} conversations to look at", ids.len());
        let mut brought = 0;
        for id in ids {
            match self.conversation(id) {
                Ok(came) => brought += usize::from(came),
                Err(Error::Internal(error)) => self.stays(id, error)?,
                Err(error) => return Err(error),
            }
            self.draft("inputs", id)?;
        }
        // The rows of the projects count the conversations that were put away.
        self.app.write(|tx| {
            self.projects.values().for_each(|id| tx.project_changed(*id));
            Ok(())
        })?;
        Ok(brought)
    }

    /// Whether it came in.
    fn conversation(&self, id: ThreadId) -> Result<bool> {
        // One moment of the old journal, whatever is said there meanwhile.
        let _moment = self.db.unchecked_transaction()?;
        let Some(mut thread) = self.rows::<Thread>(THREAD_ROW, [id])?.pop() else { return Ok(false) };
        let is_due = self.app.read(|view| {
            let here = view.find::<Thread>(id)?.map(|here| here.updated_at);
            is_due(view, id, here, thread.updated_at)
        })?;
        if !is_due {
            return Ok(false);
        }
        thread.account_id = self.account(thread.account_id);
        if let Some(project) = &mut thread.project_id {
            let Some(known) = self.projects.get(project) else { return Ok(false) };
            *project = *known;
        }
        let beside = self.what_is_beside(&thread)?;
        // What an import that was cut left, or what came in before.
        self.app.write(|tx| crate::messages::remove_all(tx, id))?;

        let mut rows = self.db.prepare_cached(MESSAGE_ROWS)?;
        let mut rows = rows.query([id])?;
        let (mut step, mut bytes) = (vec![], 0);
        while let Some(row) = rows.next()? {
            let said = match self.message(row) {
                Ok(said) => said,
                Err(error) => {
                    self.stays(format!("a message of {id}"), error.into_anyhow())?;
                    continue;
                }
            };
            if said.head.role == Role::User {
                thread.last_user_message_at = Some(said.head.created_at);
            }
            bytes += said.parts.iter().map(Kept::len).sum::<usize>();
            step.push(said);
            if step.len() == MESSAGES || bytes > BYTES {
                self.write(&step, bytes)?;
                (step, bytes) = (vec![], 0);
            }
        }
        self.write(&step, bytes)?;

        let unsaid = serde_json::to_string(&turns::execution(&thread))?;
        let turns = self.beside::<Turn>(format!("a turn of {id}"), &turn_rows(), (id, unsaid))?;
        self.app.write(|tx| {
            turns.iter().try_for_each(|turn| tx.put(turn))?;
            tx.put(&thread)?;
            beside.take_over(tx, id)?;
            tx.put_document(&mark(id), &thread.updated_at)
        })?;
        Ok(true)
    }

    fn account(&self, id: AccountId) -> AccountId {
        self.accounts.get(&id).copied().unwrap_or(id)
    }
}

/// The document that says up to when something came in. It outlives that: what a person removed here does not come back.
fn mark(what: impl Display) -> String {
    format!("imported:{what}")
}

/// Whether this never came in, for what does so once. From here on it has.
fn is_new(tx: &mut Tx, what: impl Display) -> Result<bool> {
    let (mark, now) = (mark(what), tx.now);
    let is_new = tx.document::<Option<Time>>(&mark)?.is_none();
    if is_new {
        tx.put_document(&mark, &now)?;
    }
    Ok(is_new)
}

/// Whether there is something to bring in: it never came, or it went on there and not here.
fn is_due(db: &Db, what: impl Display, here: Option<Time>, there: Time) -> Result<bool> {
    let came = db.document::<Option<Time>>(&mark(what))?;
    Ok(came == here && came < Some(there))
}
