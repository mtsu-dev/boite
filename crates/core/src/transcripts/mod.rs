//! Files that agents keep of conversations nobody has gone on with for long: they are packed, for whoever had it so before
//! how long conversations stay was [one choice](crate::settings).
//!
//! The conversation stays whole in the app, and the agent of its next prompt is told what was said. A pack is a folder,
//! `packed/<conversation>/`, which says by itself what it is [about](About). It leaves with its conversation. An older
//! version packed those that were deleted, too, and took them off the journal: such a pack is all there is of one.
//!
//! Of a conversation, only its own files are ever touched. What an agent keeps beside the login it has by itself may be
//! of what the person has in a terminal too, or in another Boite: there, only what nobody has written to for as long is
//! packed.

mod contents;
mod gone;
mod kinds;
mod pack;
mod read;
mod work;

pub use contents::{Session, take_over};
pub use gone::{Gone, at_once, erase_last, gone, leave, named};

use crate::{
    App, accounts,
    error::Result,
    import, order,
    outside::{self, Kept},
    router::{Ctx, Routes},
    settings::{settings, storage},
    store::{Db, Tx},
    timers::{self, Timer},
};
use agents::Protocol;
use api::{
    Empty, ThreadId, Time,
    accounts::Account,
    rules::Whole,
    settings::TranscriptPolicy,
    threads::{Thread, ThreadStatus},
    transcripts::Read,
};
use pack::{Seen, all};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs, iter,
    path::{Path, PathBuf},
    time::Duration,
};

pub const DAY: Duration = Duration::from_secs(24 * 60 * 60);
pub const ABOUT: &str = "about.json";
pub fn routes(routes: &mut Routes) {
    routes.call::<Read, _>(|ctx: Ctx, _: Empty| async move { Ok(ctx.app.packing.lock().clone()) });
    read::routes(routes);
}

/// What is done with the files of agents, for whoever had something done with them. Nobody else is asked.
pub fn policy(db: &Db) -> Result<Option<TranscriptPolicy>> {
    let Some(mut policy) = settings(db)?.transcript_storage.and_then(|kept| kept.custom) else { return Ok(None) };
    // As long as the trash itself is left alone.
    if !is_due(Some(storage::turned(db)?), policy.deleted_erase_days) || db.has_lost() {
        policy.deleted_erase_days = None;
    }
    Ok(Some(policy))
}

/// The person chose otherwise. The first look is after so long.
pub fn chosen(tx: &mut Tx, after: Duration) -> Result<()> {
    match policy(tx)? {
        Some(_) => timers::set(tx, &Timer::Pack, tx.now + after),
        None => timers::unset(tx, &Timer::Pack),
    }
}

pub fn due(tx: &mut Tx) -> Result<()> {
    if policy(tx)?.is_some() {
        tx.then(work::start);
        timers::set(tx, &Timer::Pack, tx.now + DAY)?;
    }
    Ok(())
}

/// What a pack is about.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct About {
    pub title: String,
    pub cwd: String,
    pub provider: String,
    pub model: Option<String>,
    pub created_at: Time,
    pub updated_at: Time,
    /// Absent while the conversation is still in the app.
    pub deleted_at: Option<Time>,
    pub packed_at: Time,
    pub images_erased: bool,
    /// The files of records in it, the oldest first, and how much went wrong in them.
    pub sessions: Vec<Session>,
    pub failures: usize,
}

struct Folder {
    path: PathBuf,
    about: About,
    files: Vec<Seen>,
}

impl Folder {
    fn at(path: PathBuf) -> Option<Self> {
        let about = serde_json::from_slice(&fs::read(path.join(ABOUT)).ok()?).ok()?;
        Some(Self { files: all(&path), about, path })
    }
}

/// A conversation to pack, with the files its agents have of it and of no other, by session.
struct Old {
    thread: Thread,
    sessions: Vec<(String, Vec<Seen>)>,
}

/// A session of an agent, under the folder of the login that has it: none for the one that an agent has by itself, which
/// several accounts may be.
pub type Owned = (Option<String>, String);

fn packed(app: &App) -> PathBuf {
    app.dir.join("packed")
}

fn pack_of(app: &App, thread: ThreadId) -> PathBuf {
    packed(app).join(thread.to_string())
}

fn folders(app: &App) -> Vec<Folder> {
    let entries = fs::read_dir(packed(app)).into_iter().flatten().flatten();
    entries.filter_map(|entry| Folder::at(entry.path())).collect()
}

fn is_due(since: Option<Time>, days: Option<Whole<0, 3650>>) -> bool {
    since.zip(days).is_some_and(|(since, days)| since + DAY * days.0 <= Time::now())
}

/// Whether nobody wrote to any of these for so long.
fn is_quiet(files: &[Seen], days: Option<Whole<0, 3650>>) -> bool {
    let is_quiet = |file: &Seen| file.written.elapsed().ok().zip(days).is_some_and(|(ago, days)| ago >= DAY * days.0);
    files.iter().all(is_quiet)
}

/// Whose login it is that an agent keeps its files beside.
#[derive(Clone, Copy, PartialEq)]
enum Whose {
    /// Of an account that this core made.
    Ours,
    /// The one that the agent has by itself on this machine.
    Theirs,
}

/// The files that agents keep beside those logins. One that a link leads out of there to is not.
fn on_disk(app: &'static App, whose: Whose) -> Result<HashMap<Owned, Vec<Seen>>> {
    let (mut found, mut homes) = (HashMap::<Owned, Vec<Seen>>::new(), HashSet::new());
    for account in app.read(|view| view.rows::<Account>("true", []))? {
        let Ok(Some(protocol)) = outside::protocol(app, &account) else { continue };
        let (home, is_ours) = (accounts::home(app, &account)?, account.isolation_dir.is_some());
        if is_ours != (whose == Whose::Ours) || !homes.insert(home.clone()) {
            continue;
        }
        let Ok(within) = host::real(if is_ours { &app.dir } else { &home }) else { continue };
        let mut kept = outside::kept(protocol, &home, None);
        kept.retain(|kept| host::real(&kept.file).is_ok_and(|file| file.starts_with(&within)));
        let above = if protocol == Protocol::Codex { above(&kept) } else { HashMap::new() };
        // The one of the conversation itself comes first.
        order::by_key(&mut kept, |kept| above.contains_key(&kept.session));
        for Kept { file, session } in kept {
            let session = above.get(&session).cloned().unwrap_or(session);
            let beside = all(&file.with_extension(""));
            let owned = (account.isolation_dir.clone(), session);
            found.entry(owned).or_default().extend(Seen::of(&file).into_iter().chain(beside));
        }
    }
    Ok(found)
}

/// The session whose agent began the one of this file. Only Codex keeps both side by side.
fn parent(file: &Path) -> Option<String> {
    file.file_name()?.to_str().filter(|name| name.starts_with("rollout-"))?;
    outside::parent(pack::open(file).ok()?)
}

/// Codex keeps what each agent did that another one started in a file like any other. Here are those it is packed and
/// erased with: the session at the top, as far as its file is here.
fn above(kept: &[Kept]) -> HashMap<String, String> {
    let parent = |Kept { file, session }: &Kept| {
        let parent = parent(file)?;
        let is_here = parent != *session && kept.iter().any(|kept| kept.session == parent);
        is_here.then(|| (session.clone(), parent))
    };
    let parents: HashMap<_, _> = kept.iter().filter_map(parent).collect();
    let top = |session: &String| {
        // No more steps than there are, should two name each other.
        let line = iter::successors(parents.get(session), |above| parents.get(*above));
        line.take(parents.len()).last().filter(|top| *top != session).cloned()
    };
    parents.keys().filter_map(|session| Some((session.clone(), top(session)?))).collect()
}

/// The conversations that nobody has gone on with for so long, and their files.
fn plan(app: &'static App, policy: &TranscriptPolicy) -> Result<Vec<Old>> {
    // Which files a conversation goes on from is known once all of them are here.
    let Some(days) = policy.idle_compact_days.filter(|_| app.coming.is_empty()) else { return Ok(vec![]) };
    let mut disk = on_disk(app, Whose::Ours)?;
    // Beside a Boite that may still be at work, it is what the conversations of that one go on from.
    if !app.read(|view| import::is_beside(view))? {
        disk.extend(on_disk(app, Whose::Theirs)?);
    }
    // Those that somebody went on with are not opened.
    let idle = "INDEXED BY threads_placed WHERE updated <= ?1 ORDER BY rowid";
    let since = Time::now() - DAY * days.0;
    let (idle, mut own) = app.read(|view| Ok((view.rows::<Thread>(idle, [since])?, gone::owned(view)?)))?;
    let old = idle.into_iter().filter(|thread| is_at_rest(app, thread)).filter_map(|thread| {
        let own = own.remove(&thread.id).unwrap_or_default().into_iter();
        let sessions = own.filter_map(|(folder, session)| {
            let files = disk.remove(&(folder.clone(), session.clone()))?;
            // The person may go on in a terminal with what it names.
            let is_in_use = folder.is_none() && !is_quiet(&files, policy.idle_compact_days);
            (!is_in_use).then_some((session, files))
        });
        let sessions: Vec<_> = sessions.collect();
        (!sessions.is_empty()).then_some(Old { thread, sessions })
    });
    Ok(old.collect())
}

/// One that ended in an error is as old as any other.
fn is_at_rest(app: &App, thread: &Thread) -> bool {
    let is_over = matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error);
    is_over && thread.background_work.is_none() && !thread.incognito && !app.sessions.lock().contains_key(&thread.id)
}
