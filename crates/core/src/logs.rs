//! The log of the core: what went wrong, and the little one has to know to understand why.
//!
//! [`log!`](crate::error::log) writes a line. It goes to standard error, and to a thread nobody waits for, which adds
//! it to `logs/core.ndjson` in the data folder, keeps the last ones at hand and tells the owner's clients. How things
//! went ([`story`]) is kept for whoever looks, and told to nobody: a client shows an error it hears of.
//!
//! What a line may hold:
//!
//! - One of the core: ids, numbers, the names of methods, programs, files, hosts and models, and what a library, `git`,
//!   `gh` or an agent answers when it refuses. Never what a person or an agent wrote, never a token, never the value of
//!   a setting or of a secret.
//! - One of a client (`diagnostics.report`): what it says went wrong there. It is held to the same.
//! - All of them lose the keys that agents were lent, and what looks like another one, for an error can quote what it
//!   failed on ([`clean`]).
//!
//! The owner reads them as they are. Nobody else does without the [`Veil`](crate::veil::Veil).

pub mod pace;
pub mod story;

use crate::{App, files::modified, order, token, veil};
use api::{
    Time,
    logs::{Data, Level, Line, LogFile, Origin, Record},
    threads::Thread,
    turns::Turn,
};
use host::task::spawn_blocking;
use serde_json::Value;
use std::{
    collections::{HashSet, VecDeque},
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    panic,
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};
use tokio::sync::oneshot;

/// The file that grows, and the one before it. The older one goes when this one is as large as it may be.
const FILES: [&str; 2] = ["core.ndjson", "core.old.ndjson"];
/// How many files, numbered from the newest, hold the log of the Boite before this program, and how many that of the
/// window of the desktop app. Both write the lines of this one.
const BEFORE: usize = 8;
const SHELL: usize = 4;
const LARGEST: u64 = 8 << 20;
/// How many lines are at hand.
const LAST: usize = 1000;
/// How many can wait for the disk. More than that are lost, as is the disk.
const WAITING: usize = 4096;
/// How long a message is, and a fact beside it.
const LONG: usize = 4096;
const FACT: usize = 300;
/// Clients tell what happened up to that long ago.
pub const LATE: Duration = Duration::from_secs(10 * 60);

static WRITER: OnceLock<(&App, SyncSender<Task>)> = OnceLock::new();
static STARTED: OnceLock<Time> = OnceLock::new();
static CLOSED: AtomicBool = AtomicBool::new(false);

type Task = Box<dyn FnOnce(&mut Log) + Send>;

/// What the thread of the log knows.
struct Log {
    app: &'static App,
    run: String,
    count: u64,
    last: VecDeque<Arc<Record>>,
    /// How many of those, the newest, the disk did not take yet.
    unwritten: usize,
    folder: PathBuf,
    /// The one that grows, and how large it is.
    file: Option<(File, u64)>,
}

/// From here on lines are kept.
pub fn start(app: &'static App) -> io::Result<()> {
    started();
    let folder = folder(app);
    fs::create_dir_all(&folder)?;
    let run = token::id::<12>("run_");
    let mut log = Log { app, run, count: 0, last: VecDeque::new(), unwritten: 0, folder, file: None };
    let (writer, tasks) = sync_channel::<Task>(WAITING);
    let _ = WRITER.set((app, writer));
    thread::Builder::new().name("log".into()).spawn(move || tasks.into_iter().for_each(|task| task(&mut log)))?;
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        usual(info);
        let (file, line) = info.location().map_or(("", 0), |place| (place.file(), place.line()));
        write(Level::Error, "core::panic", line, format_args!("{file}: {}", info.payload_as_str().unwrap_or_default()));
    }));
    Ok(())
}

/// When this core began.
pub fn started() -> Time {
    *STARTED.get_or_init(Time::now)
}

pub fn folder(app: &App) -> PathBuf {
    app.dir.join("logs")
}

/// What [`log!`](crate::error::log) does.
pub fn write(level: Level, module: &str, line: u32, text: fmt::Arguments) {
    // `boite_core::turns::session` is what `turns` has to say.
    let inside = module.split_once("::").map_or("core", |(_, inside)| inside);
    let (source, place) =
        (inside.split("::").next().unwrap_or_default(), inside.rsplit("::").next().unwrap_or_default());
    let event = format!("{place}:{line}");
    let message = text.to_string();
    let thread_id = message.split(':').next().and_then(|id| id.parse().ok());
    let (at, source) = (Time::now(), source.into());
    let line = Line { level, at, source, event, message, thread_id, turn_id: None, duration_ms: None, data: None };
    keep(Origin::Core, line, level > Level::Debug);
}

/// Takes a line and comes back at once. The owner's clients hear of it when it `is_news`.
pub fn keep(origin: Origin, line: Line, is_news: bool) {
    if CLOSED.load(Ordering::Relaxed) {
        return;
    }
    let line = allowed(line);
    // Whoever reads may be gone, which is no reason to end.
    let _ = writeln!(io::stderr(), "{:?} {}/{}: {}", line.level, line.source, line.event, line.message);
    if let Some((_, writer)) = WRITER.get() {
        let _ = writer.try_send(Box::new(move |log| log.keep(origin, line, is_news)));
    }
}

/// A line with no more in it than one may hold.
fn allowed(mut line: Line) -> Line {
    line.message = clean(&line.message, LONG);
    line.data = line.data.map(facts).filter(|data| !data.is_empty());
    line
}

/// A text without the keys lent to agents, nor what looks like a secret.
fn clean(text: &str, most: usize) -> String {
    match WRITER.get() {
        Some((app, _)) => veil::clean(&app.secrets.known.over(text), most),
        None => veil::clean(text, most),
    }
}

/// The facts beside a line: short ones, and nothing with something inside.
fn facts(data: Data) -> Data {
    let short = |(name, value): (String, Value)| match value {
        Value::String(text) => {
            // By its name too, it can be a secret.
            let said = clean(&format!("{name}={text}"), FACT);
            let (_, text) = said.split_once('=')?;
            Some((name, text.into()))
        }
        Value::Array(_) | Value::Object(_) => None,
        value => Some((name, value)),
    };
    data.into_iter().filter(|(name, _)| name.len() <= 40).take(16).filter_map(short).collect()
}

/// The lines since a moment that somebody asks for, the newest first.
pub async fn read(since: Time, limit: usize, wanted: impl Fn(&Record) -> bool + Send + 'static) -> Vec<Arc<Record>> {
    let (answer, lines) = oneshot::channel();
    let task: Task = Box::new(move |log| drop(answer.send(log.read(since, limit, wanted))));
    let Some((_, writer)) = WRITER.get() else { return vec![] };
    let _ = spawn_blocking(move || writer.send(task)).await;
    lines.await.unwrap_or_default()
}

/// Waits until all that was written is in the file. The core ends then: what tasks say as they are cut short is no fault.
pub async fn close() {
    CLOSED.store(true, Ordering::Relaxed);
    read(Time::now(), 0, |_| false).await;
}

/// The files of the core, the newest first.
fn of_the_core() -> impl Iterator<Item = String> {
    FILES.into_iter().map(String::from).chain(numbered("core", BEFORE))
}

fn numbered(program: &str, count: usize) -> impl Iterator<Item = String> {
    (0..count).map(move |one| format!("{program}.{one}.ndjson"))
}

pub fn files(app: &App) -> Vec<LogFile> {
    let folder = folder(app);
    let size = |name: String| Some(LogFile { bytes: fs::metadata(folder.join(&name)).ok()?.len(), name });
    of_the_core().chain(numbered("shell", SHELL)).filter_map(size).collect()
}

impl Log {
    fn keep(&mut self, origin: Origin, line: Line, is_news: bool) {
        let thread = line.thread_id.and_then(|id| self.app.read(|view| view.find::<Thread>(id)).ok()?);
        self.count += 1;
        let (mut provider_id, mut model, parent_thread_id) = thread
            .map_or((None, None, None), |thread| (Some(thread.provider_id), thread.model, thread.parent_thread_id));
        // The agent a turn began with stays its own, whatever the conversation is given later.
        if let Some(turn) = line.turn_id.and_then(|id| self.app.read(|view| view.find::<Turn>(id)).ok()?) {
            let run = turn.execution;
            (provider_id, model) = (Some(run.provider_id), run.effective_model.or(run.model).or(model));
        }
        let (id, run_id) = (format!("{}:{}", self.run, self.count), self.run.clone());
        let record = Record { id, run_id, origin, line, provider_id, model, parent_thread_id };
        if is_news {
            self.app.hub.lock().emit(&record.line);
        }
        self.last.push_back(record.into());
        if self.last.len() > LAST {
            self.last.pop_front();
        }
        self.unwritten = (self.unwritten + 1).min(LAST);
        while self.unwritten > 0 {
            let record = self.last[self.last.len() - self.unwritten].clone();
            // A full disk takes them once it has room. To say so here would only make another line.
            if self.append(&record).is_err() {
                self.file = None;
                break;
            }
            self.unwritten -= 1;
        }
    }

    fn append(&mut self, record: &Record) -> io::Result<()> {
        let [now, old] = FILES.map(|name| self.folder.join(name));
        if self.file.as_ref().is_some_and(|(_, size)| *size > LARGEST) {
            self.file = None;
            fs::rename(&now, old)?;
            // There is as much of this program by now as the one before it kept.
            numbered("core", BEFORE).for_each(|name| drop(fs::remove_file(self.folder.join(name))));
        }
        if self.file.is_none() {
            let mut file = OpenOptions::new().append(true).create(true).open(now)?;
            // The last line of a machine that lost its power may have no end.
            file.write_all(b"\n")?;
            let size = file.metadata()?.len();
            self.file = Some((file, size));
        }
        let text = serde_json::to_string(record)? + "\n";
        let (file, size) = self.file.as_mut().expect("it was just opened");
        *size += text.len() as u64;
        file.write_all(text.as_bytes())
    }

    fn read(&self, since: Time, limit: usize, wanted: impl Fn(&Record) -> bool) -> Vec<Arc<Record>> {
        let is_asked = |record: &Record| record.line.at >= since && wanted(record);
        let mut found: Vec<_> = self.last.iter().rev().filter(|record| is_asked(record)).cloned().collect();
        let at_hand: HashSet<_> = self.last.iter().map(|record| &*record.id).collect();
        let is_new = |record: &Record| !at_hand.contains(&*record.id) && is_asked(record);
        if self.last.front().is_none_or(|first| first.line.at + LATE > since) {
            self.search(of_the_core(), since, limit, is_new, &mut found);
        }
        // The app turns the pages of its own log, so its last lines can be newer than any of those.
        let mut of_the_shell = vec![];
        self.search(numbered("shell", SHELL), since, limit, is_new, &mut of_the_shell);
        found.append(&mut of_the_shell);
        order::by_key(&mut found, |record| std::cmp::Reverse(record.line.at));
        found.truncate(limit);
        found
    }

    /// Adds to `found` what is asked for in these files, the newest first, until there is enough or the rest is older.
    fn search(
        &self,
        files: impl Iterator<Item = String>,
        since: Time,
        limit: usize,
        is_asked: impl Fn(&Record) -> bool,
        found: &mut Vec<Arc<Record>>,
    ) {
        for name in files {
            let file = self.folder.join(name);
            let Ok(about) = fs::metadata(&file) else { continue };
            if found.len() >= limit || modified(&about) + LATE <= since {
                return;
            }
            let text = fs::read(file).unwrap_or_default();
            for line in text.rsplit(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
                let Ok(record) = serde_json::from_slice::<Record>(line) else { continue };
                if found.len() >= limit {
                    return;
                }
                // They are not in the order of their times: a turn that waited is told with the moment it began to.
                if is_asked(&record) {
                    // Another program wrote it, or a key it quotes was lent since.
                    found.push(Record { line: allowed(record.line), ..record }.into());
                }
            }
        }
    }
}
