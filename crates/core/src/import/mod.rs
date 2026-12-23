//! Brings in the journal of the Boite that this one takes over from.
//!
//! Accounts, projects and [what is of the machine](machine) are there before the core serves, the conversations follow
//! behind everything else. The old folder is only read. What comes in is the same whoever asks for it, and the [`Mode`]
//! says what becomes of it:
//!
//! - On a trial, that Boite may still be at work in its folder: what is said there later comes in the next time, and
//!   nothing that comes in starts by itself, whatever was under way there. The conversations that moved last come first,
//!   and each is there once all that was said in it is, for its own row is written last.
//! - In the folder of that Boite itself, this core is [the next one](next): everything goes on.
//!
//! What cannot be read is told, and stays there.

mod archive;
mod beside;
mod coming;
mod contacts;
mod disk;
pub mod keeper;
mod lists;
mod machine;
mod marks;
mod messages;
mod mochi;
mod next;
mod older;
mod plugins;
mod rows;
mod servers;
mod starting;
mod trash;

pub use coming::{Coming, holds, is_coming};
pub use machine::keys;
pub use trash::{complete, wake};

use crate::{
    App, announcements,
    error::{Error, Result, log, refuse},
    messages::remove_all,
    projects, speech, turns,
};
use api::{AccountId, ProjectId, ThreadId, Time, threads::Thread, turns::Turn};
use disk::is_full;
use marks::{DONE, is_due, is_here, mark, moved, without_words};
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Params};
use serde::de::DeserializeOwned;
use starting::Starting;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fmt::Display,
    fs, io,
    path::{Path, PathBuf},
    thread::Builder,
    time::{Duration, Instant},
};
use tokio::runtime::Handle;

/// The first version of the old journal whose rows still mean what they do today. What later ones added has a
/// [stand-in](older).
const OLDEST: i64 = 27;

/// The Boite that this one takes over from.
#[derive(Clone, Copy)]
pub struct Import<'a> {
    /// Its data folder.
    pub folder: &'a Path,
    pub mode: Mode,
}

/// How this core stands to that Boite.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// That one goes on beside it. What comes in waits for a person, and what opens this machine to others stays off.
    Trial,
    /// The same, but this core is that machine from now on, for its devices and its group. Two that are would be a
    /// fault, so the other must not run any more.
    Machine,
    /// This core is what that Boite became, in the same folder. Nothing is held back.
    Next,
}

impl<'a> Import<'a> {
    /// What a core has to go on with in its own folder: the journal of the Boite that had it before.
    pub fn next(folder: &'a Path) -> Option<Self> {
        folder.join(JOURNAL).exists().then_some(Self { folder, mode: Mode::Next })
    }
}

pub const JOURNAL: &str = "journal.db";

/// The old journal, and what ours calls the accounts and projects that both know.
pub struct Old {
    app: &'static App,
    folder: PathBuf,
    mode: Mode,
    db: Connection,
    accounts: HashMap<AccountId, AccountId>,
    projects: HashMap<ProjectId, ProjectId>,
    /// What it was up to when it ended.
    left: next::Left,
    /// How much was written since the log was last emptied.
    logged: Cell<usize>,
    said: Cell<usize>,
    /// How much could not be read.
    unread: Cell<usize>,
    /// The projects that were taken off the list, and when.
    gone: HashMap<ProjectId, Time>,
    /// Until this core serves.
    starting: Option<Starting>,
}

impl Old {
    /// Opens the journal in the data folder of the old Boite, and brings in all but its conversations. There is nothing
    /// to do when all of it is here.
    fn open(app: &'static App, Import { folder, mode }: Import) -> Result<Option<Self>> {
        let path = folder.join(JOURNAL);
        let (goes_on, is_known) = (mode == Mode::Next, app.read(|view| is_here(view))?);
        let db = match journal(&path) {
            Ok(Some(db)) => db,
            // The Boite that made it never began.
            Ok(None) if goes_on => return Ok(None),
            Ok(None) => refuse!("{} is empty.", path.display()),
            // The person works here already, and has most of it.
            Err(error) if goes_on && is_known => {
                log!("import: it goes on without that journal: {error:?}");
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let mut old = Self::of(app, folder, mode, db);
        if goes_on && app.read(|view| view.document::<Option<Whole>>(DONE))? == Some(old.whole()?) {
            return Ok(None);
        }
        if goes_on {
            old.starting = Some(Starting::say(&old.folder, fs::metadata(&path)?.len())?);
        }
        (old.accounts, old.projects) = (old.accounts()?, old.projects()?);
        if goes_on {
            old.left = old.was_left()?;
            old.gone()?;
        }
        old.machine()?;
        old.plugins()?;
        if mode != Mode::Trial {
            old.group()?;
            old.contacts()?;
        }
        old.servers()?;
        speech::take_over(app, &old.folder)?;
        app.write(|tx| announcements::take_over(tx, &old.folder))?;
        if goes_on {
            old.outlines()?;
        }
        Ok(Some(old))
    }

    fn of(app: &'static App, folder: &Path, mode: Mode, db: Connection) -> Self {
        let (accounts, projects, left, gone) = Default::default();
        let (logged, said, unread, starting) = Default::default();
        let folder = folder.into();
        Self { app, folder, mode, db, accounts, projects, left, logged, said, unread, gone, starting }
    }

    fn goes_on(&self) -> bool {
        self.mode == Mode::Next
    }

    /// Whether that Boite may still be at work, in the very folders this one has now.
    fn lives_on(&self) -> bool {
        self.mode == Mode::Trial
    }

    /// What stands in [`DONE`] once all of this journal is here.
    fn whole(&self) -> Result<Whole> {
        let last = self.db.query_row("SELECT coalesce(max(id), 0) FROM events", [], |row| row.get(0))?;
        Ok((last, env!("CARGO_PKG_VERSION").into()))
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
            // The first is what SQLite says of a text that is not JSON.
            // A damaged page has a few rows, and the others are as good as ever.
            Some(rusqlite::Error::SqliteFailure(error, _)) => {
                matches!(error.code, ErrorCode::Unknown | ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            }
            _ => !error.downcast_ref::<io::Error>().is_some_and(is_full),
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

    fn bring_all(self) {
        let started = Instant::now();
        match if self.goes_on() { self.follow() } else { self.conversations() } {
            Ok(brought) => log!(
                "import: {brought} conversations with {} messages in {:.0?}, {} things could not be read",
                self.said.get(),
                started.elapsed(),
                self.unread.get()
            ),
            Err(error) => log!("import: it stopped, and goes on the next time: {error:?}"),
        }
    }

    /// Says how many came in.
    fn conversations(&self) -> Result<usize> {
        self.spent()?;
        let ids = self.ids()?;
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
        self.archive()?;
        Ok(brought)
    }

    /// The conversations that are to come in, in the order in which they are likely to be wanted.
    fn ids(&self) -> Result<Vec<ThreadId>> {
        let ids = rows::thread_ids(self.goes_on());
        Ok(self.db.prepare(&ids)?.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
    }

    /// The row of a conversation, unless it is gone or its project is not here.
    fn thread(&self, id: ThreadId) -> Result<Option<Thread>> {
        let Some(mut thread) = self.rows::<Thread>(rows::THREAD, [id])?.pop() else { return Ok(None) };
        thread.account_id = self.accounts.get(&thread.account_id).copied().unwrap_or(thread.account_id);
        if let Some(project) = &mut thread.project_id {
            let Some(known) = self.projects.get(project) else { return Ok(None) };
            *project = *known;
        }
        Ok(Some(thread))
    }

    fn turns(&self, thread: &Thread) -> Result<Vec<Turn>> {
        let (id, unsaid) = (thread.id, serde_json::to_string(&turns::execution(thread))?);
        self.beside(format!("a turn of {id}"), &rows::turns(self.goes_on()), (id, unsaid))
    }

    /// Whether it came in.
    fn conversation(&self, id: ThreadId) -> Result<bool> {
        // One moment of the old journal, whatever is said there meanwhile.
        let _moment = self.db.unchecked_transaction()?;
        let Some(mut thread) = self.thread(id)? else { return Ok(false) };
        if !self.app.read(|view| is_due(view, id, moved(view, id)?, thread.updated_at))? {
            return Ok(false);
        }
        let beside = self.what_is_beside(&thread)?;
        // What an import that was cut left, or what came in before.
        self.app.write(|tx| remove_all(tx, id))?;
        thread.last_user_message_at = self.all_said(id)?;
        let turns = self.turns(&thread)?;
        self.app.write(|tx| {
            turns.iter().try_for_each(|turn| tx.put(turn))?;
            tx.put(&thread)?;
            beside.take_over(tx, id)?;
            tx.put_document(&mark(id), &thread.updated_at)
        })?;
        Ok(true)
    }
}

/// Opens what this one takes over, and brings in what is there before the core serves. Without that journal, or with all
/// of it, there may still be conversations whose words are only there.
pub fn open(app: &'static App, import: Option<Import>) -> Result<Option<Old>> {
    let old = import.map(|import| Old::open(app, import)).transpose()?.flatten();
    if old.is_none() {
        let (mut left, asleep) = app.read(|view| without_words(view))?;
        // One that lives goes on without its words when nobody has them any more.
        if !left.is_empty()
            && let Err(error) = Old::again(app)
        {
            log!("import: {} conversations go on without what was said before: {error:?}", left.len());
            left.clear();
        }
        app.coming.expect(left.into_iter().collect(), HashSet::new(), asleep);
    }
    Ok(old)
}

/// Brings in the conversations, on a thread of its own.
pub fn start(app: &'static App, mut old: Option<Old>) -> Result<()> {
    if old.is_none() && app.coming.is_empty() && app.coming.asleep() == 0 {
        return Ok(());
    }
    // What goes on once it is here is work for the threads of the core.
    let core = Handle::current();
    if let Some(old) = &mut old {
        old.starting = None;
        if old.goes_on() {
            let core = core.clone();
            // A project on a disk that does not answer holds up nothing else.
            let find = move || {
                let _core = core.enter();
                if let Err(error) = projects::find_icons(app) {
                    log!("import: the marks of the projects: {error:?}");
                }
            };
            Builder::new().name("icons".into()).spawn(find)?;
        }
    }
    let bring = move || {
        let (_core, _bringing) = (core.enter(), app.coming.begins());
        if let Some(old) = old {
            old.bring_all();
        }
        trash::serve(app);
    };
    Builder::new().name("import".into()).spawn(bring)?;
    Ok(())
}

/// The last thing that happened in an old journal, and the build that brought it in.
type Whole = (i64, String);

/// None for one that nothing was ever written in.
fn journal(path: &Path) -> Result<Option<Connection>> {
    let open = || {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(5))?;
        match db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? {
            0 => return Ok(None),
            version @ 1..OLDEST => refuse!("it is of a Boite too old for this one ({version}). Update that one first."),
            _ => older::complete(&db)?,
        }
        Ok(Some(db))
    };
    match open() {
        Err(error) => refuse!("{} cannot be read: {}", path.display(), Error::into_anyhow(error)),
        open => open,
    }
}
