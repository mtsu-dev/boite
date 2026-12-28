//! Conversations that are old: the files their agents keep of them are packed, then erased, as the person chose.
//!
//! An open conversation stays whole in the app, and the agent of its next prompt is told what was said. A deleted one
//! leaves the journal once its pack has what was said in it. A pack is a folder, `packed/<conversation>/`, which says by
//! itself what it is [about](About).
//!
//! Of a conversation, only its own files are ever touched. What an agent keeps beside the login it has by itself may be
//! of what the person has in a terminal too, or in another Boite: there, only what the person chose takes files away. It
//! takes those of a session that no conversation here names only if they asked for that by itself.

mod contents;
mod gone;
mod kinds;
mod pack;
mod read;
mod used;
mod work;

pub use contents::{Session, take_over};
pub use gone::{Gone, at_once, erase_last, gone, leave, named};

use crate::{
    App, accounts, attachments,
    error::{Result, refuse},
    import, order,
    outside::{self, Kept},
    router::{Ctx, Routes},
    settings::settings,
    store::{Db, Tx},
    timers::{self, Timer},
};
use agents::Protocol;
use api::{
    Empty, Time,
    accounts::Account,
    rules::Whole,
    settings::{TranscriptMode, TranscriptPolicy},
    threads::{Thread, ThreadStatus},
    transcripts::{
        Automatic, CompactUnlinked, Forecast, Images, Preview, PreviewParams, Read, Step, Unlinked, UnlinkedParams,
    },
};
use pack::{Seen, all, weight};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read as _,
    iter,
    path::{Path, PathBuf},
    time::Duration,
};
use work::{QUIET, start};

pub const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// A deletion may be taken back for this long, even when it is packed at once.
const REGRET: Duration = Duration::from_secs(60);
pub const ABOUT: &str = "about.json";
/// How many files a forecast packs a piece of, and how large a piece.
const SAMPLE: (usize, u64) = (6, 1 << 20);

pub fn routes(routes: &mut Routes) {
    routes.call::<Preview, _>(preview);
    routes.call::<Read, _>(|ctx: Ctx, _: Empty| async move { Ok(ctx.app.packing.lock().clone()) });
    routes.call::<CompactUnlinked, _>(|ctx: Ctx, UnlinkedParams { days }| async move {
        let Some(days) = days.and_then(|days| days.try_into().ok()) else {
            refuse!("days must be a whole number of days, 0 or more");
        };
        Ok(start(ctx.app, Some(days)))
    });
    read::routes(routes);
}

/// What the person chose, if they did. Until then a deleted conversation is erased as it always was.
pub fn policy(db: &Db) -> Result<Option<TranscriptPolicy>> {
    let settings = settings(db)?;
    let Some(chosen) = &settings.transcript_storage else { return Ok(None) };
    let after = |days: [Option<u32>; 4]| {
        let [idle_compact_days, deleted_compact_days, deleted_erase_days, images_erase_days] =
            days.map(|days| days.map(Whole));
        TranscriptPolicy { idle_compact_days, deleted_compact_days, deleted_erase_days, images_erase_days }
    };
    let usual = Some(settings.thread_deletion_retention_days.0).filter(|days| *days > 0);
    Ok(Some(match chosen.mode {
        TranscriptMode::Delete => after([None, Some(0), Some(7), Some(7)]),
        TranscriptMode::Classic => after([None, Some(7), None, Some(30)]),
        TranscriptMode::Storage => after([Some(30), Some(30), None, None]),
        TranscriptMode::Custom => chosen.custom.unwrap_or_else(|| after([None, None, usual, None])),
    }))
}

/// Whether the person has what no conversation names packed by itself, and in their own folders too.
fn takes_unlinked(db: &Db) -> Result<bool> {
    Ok(settings(db)?.transcript_storage.as_ref().is_some_and(|chosen| chosen.unlinked))
}

/// The person chose otherwise. The first look is after so long.
pub fn chosen(tx: &mut Tx, after: Duration) -> Result<()> {
    match policy(tx)? {
        Some(_) => timers::set(tx, &Timer::Pack, tx.now + after),
        None => timers::unset(tx, &Timer::Pack),
    }
}

/// A conversation was deleted. The look of each day is soon enough, unless it is to be packed at once.
pub fn deleted(tx: &mut Tx) -> Result<()> {
    if policy(tx)?.is_some_and(|policy| policy.deleted_compact_days == Some(Whole(0))) {
        timers::set(tx, &Timer::Pack, tx.now + REGRET)?;
    }
    Ok(())
}

pub fn due(tx: &mut Tx) -> Result<()> {
    if policy(tx)?.is_some() {
        tx.then(|app| drop(start(app, None)));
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
    deleted: Option<Time>,
    sessions: Vec<(String, Vec<Seen>)>,
}

impl Old {
    fn files(&self) -> impl Iterator<Item = &Seen> {
        self.sessions.iter().flat_map(|(_, files)| files)
    }
}

/// A session of an agent, under the folder of the login that has it: none for the one that an agent has by itself, which
/// several accounts may be.
pub type Owned = (Option<String>, String);

struct Plan {
    old: Vec<Old>,
    /// What no conversation names. Beside the login that an agent has by itself, only if the person asked for it.
    unlinked: HashMap<Owned, Vec<Seen>>,
    /// What is there all the same while they did not.
    theirs: HashMap<Owned, Vec<Seen>>,
    bytes: u64,
}

fn packed(app: &App) -> PathBuf {
    app.dir.join("packed")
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

/// Whether nobody wrote for so many days to the files of what no conversation names.
fn is_idle(files: &[Seen], days: u32) -> bool {
    !files.is_empty() && is_quiet(files, Some(Whole(days)))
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

/// Those that no conversation names, whatever the account, and whose agent was begun by none that one names.
fn unnamed(mut disk: HashMap<Owned, Vec<Seen>>, named: &[Owned]) -> HashMap<Owned, Vec<Seen>> {
    let named: HashSet<&str> = named.iter().map(|(_, session)| &**session).collect();
    disk.retain(|(_, session), _| !named.contains(&**session));
    let parents: HashMap<_, _> = disk
        .iter()
        .filter_map(|((_, session), files)| Some((session.clone(), parent(&files.first()?.path)?)))
        .collect();
    disk.retain(|(_, session), _| {
        let mut above = iter::successors(parents.get(session), |above| parents.get(*above)).take(parents.len());
        !above.any(|above| named.contains(&**above))
    });
    disk
}

fn plan(app: &'static App, policy: &TranscriptPolicy) -> Result<Plan> {
    let mut disk = on_disk(app, Whose::Ours)?;
    let (is_beside, takes_unlinked) = app.read(|view| Ok((import::is_beside(view)?, takes_unlinked(view)?)))?;
    // Beside a Boite that may still be at work, it is what the conversations of that one go on from.
    if !is_beside {
        disk.extend(on_disk(app, Whose::Theirs)?);
    }
    let bytes = disk.values().map(weight).sum();
    // Which files a conversation goes on from is known once all of them are here.
    if !app.coming.is_empty() {
        return Ok(Plan { old: vec![], unlinked: HashMap::new(), theirs: HashMap::new(), bytes });
    }
    let (open, gone, mut own, named) = app.read(|view| {
        let gone =
            view.all("SELECT data, at FROM trash", [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Time>(1)?)))?;
        let gone = gone
            .into_iter()
            .map(|(data, at)| Ok((serde_json::from_str(&data)?, Some(at))))
            .collect::<Result<Vec<_>>>()?;
        Ok((view.rows::<Thread>("true", [])?, gone, gone::owned(view)?, named(view, "true", [])?))
    })?;
    let is_old = |(thread, deleted): &(Thread, Option<Time>)| match deleted {
        Some(_) => is_due(*deleted, policy.deleted_compact_days) || is_due(*deleted, policy.deleted_erase_days),
        None => is_due(Some(thread.updated_at), policy.idle_compact_days) && is_at_rest(app, thread),
    };
    let old =
        open.into_iter().map(|thread| (thread, None)).chain(gone).filter(is_old).filter_map(|(thread, deleted)| {
            let own = own.remove(&thread.id).unwrap_or_default().into_iter();
            let sessions = own.filter_map(|(folder, session)| {
                let files = disk.remove(&(folder.clone(), session.clone()))?;
                // The person may go on in a terminal with what an open one names.
                let is_in_use = folder.is_none() && deleted.is_none() && !is_quiet(&files, policy.idle_compact_days);
                (!is_in_use).then_some((session, files))
            });
            let sessions: Vec<_> = sessions.collect();
            // One that stays has nothing to pack but these.
            (deleted.is_some() || !sessions.is_empty()).then_some(Old { thread, deleted, sessions })
        });
    let old = old.collect();
    let mut unlinked = unnamed(disk, &named);
    let theirs = unlinked.extract_if(|(folder, _), _| folder.is_none() && !takes_unlinked).collect();
    Ok(Plan { old, unlinked, theirs, bytes })
}

/// One that ended in an error is as old as any other.
fn is_at_rest(app: &App, thread: &Thread) -> bool {
    let is_over = matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error);
    is_over && thread.background_work.is_none() && !thread.incognito && !app.sessions.lock().contains_key(&thread.id)
}

async fn preview(ctx: Ctx, PreviewParams { policy }: PreviewParams) -> Result<Forecast> {
    let app = ctx.app;
    attachments::in_background(move || {
        let (plan, folders) = (plan(app, &policy)?, folders(app));
        let (mut compact, mut erase, mut images) = (Step::default(), Step::default(), Images::default());
        let add = |step: &mut Step, bytes: u64| (step.threads, step.bytes) = (step.threads + 1, step.bytes + bytes);
        for old in &plan.old {
            let leaves = is_due(old.deleted, policy.deleted_erase_days);
            add(if leaves { &mut erase } else { &mut compact }, weight(old.files()));
        }
        for folder in &folders {
            if is_due(folder.about.deleted_at, policy.deleted_erase_days) {
                add(&mut erase, weight(&folder.files));
            } else if is_due(folder.about.deleted_at, policy.images_erase_days) && !folder.about.images_erased {
                let shown = folder.files.iter().filter(|file| is_image(&file.path));
                shown.for_each(|file| (images.count, images.bytes) = (images.count + 1, images.bytes + file.bytes));
            }
        }
        let idle = plan.unlinked.values().chain(plan.theirs.values()).filter(|files| is_idle(files, QUIET));
        let idle: Vec<_> = idle.collect();
        let sample = plan.old.iter().flat_map(Old::files).chain(plan.unlinked.values().flatten());
        let kept_ratio = ratio(sample.chain(plan.theirs.values().flatten()));
        let frees = |bytes: u64| kept_ratio.map_or(0, |ratio| (bytes as f64 * (1.0 - ratio)) as u64);
        let packed = frees(compact.bytes);
        let archive_bytes = folders.iter().map(|folder| weight(&folder.files)).sum();
        Ok(Forecast {
            total_bytes: plan.bytes + archive_bytes,
            archive_bytes,
            freed_bytes: erase.bytes + images.bytes + packed,
            unlinked: Unlinked {
                sessions: plan.unlinked.len() as u32,
                bytes: plan.unlinked.values().map(weight).sum(),
            },
            automatic: Automatic {
                sessions: idle.len() as u32,
                freed_bytes: frees(idle.into_iter().map(weight).sum()),
            },
            policy,
            compact,
            erase,
            images,
            kept_ratio,
        })
    })
    .await
}

/// How much of the files a pack keeps, by a piece of a few.
fn ratio<'a>(files: impl Iterator<Item = &'a Seen>) -> Option<f64> {
    let pieces = files.take(SAMPLE.0).filter_map(|file| {
        let mut piece = vec![];
        fs::File::open(&file.path).ok()?.take(SAMPLE.1).read_to_end(&mut piece).ok()?;
        Some((piece.len(), zstd::encode_all(&*piece, 3).ok()?.len()))
    });
    let (whole, packed) = pieces.fold((0, 0), |(whole, packed), piece| (whole + piece.0, packed + piece.1));
    (whole > 0).then(|| (packed as f64 / whole as f64).min(1.0))
}

fn is_image(path: &Path) -> bool {
    let kind = path.extension().and_then(|kind| kind.to_str()).unwrap_or_default().to_ascii_lowercase();
    matches!(&*kind, "png" | "jpg" | "jpeg" | "webp" | "gif")
}
