//! Conversations that are old: the files their agents keep of them are packed, then erased, as the person chose.
//!
//! An open conversation stays whole in the app, and the agent of its next prompt is told what was said. A deleted one
//! leaves the journal once its pack has what was said in it. A pack is a folder, `packed/<conversation>/`, which says by
//! itself what it is [about](About).
//!
//! Only the files of an account that this core made are ever touched, and only those of one conversation. What is in
//! the person's own folder may be of a conversation they have in a terminal too, or in another Boite.

mod contents;
mod gone;
mod pack;
mod read;
mod work;

pub use contents::{Session, take_over};
pub use gone::{gone, leave};

use crate::{
    App, attachments,
    error::{Result, refuse},
    outside::{self, Kept},
    router::{Ctx, Routes},
    settings::settings,
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{
    AccountId, Empty, Time,
    accounts::Account,
    rules::Whole,
    settings::{TranscriptMode, TranscriptPolicy},
    threads::{Thread, ThreadStatus},
    transcripts::{CompactUnlinked, Forecast, Images, Preview, PreviewParams, Read, Step, Unlinked, UnlinkedParams},
};
use pack::{Seen, all, weight};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    time::Duration,
};
use work::start;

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

/// A session of an agent, under the account that has it.
type Owned = (AccountId, String);

struct Plan {
    old: Vec<Old>,
    /// What no conversation names.
    unlinked: HashMap<Owned, Vec<Seen>>,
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

/// The files of the accounts that this core made. One that a link leads out of its folder to is not.
fn on_disk(app: &'static App) -> Result<HashMap<Owned, Vec<Seen>>> {
    let ours = app.dir.canonicalize()?;
    let mut found = HashMap::<Owned, Vec<Seen>>::new();
    for account in app.read(|view| view.rows::<Account>("true", []))? {
        let (Some(home), Ok(Some(protocol))) = (&account.isolation_dir, outside::protocol(app, &account)) else {
            continue;
        };
        for Kept { file, session } in outside::kept(protocol, Path::new(home), None) {
            if file.canonicalize().is_ok_and(|file| file.starts_with(&ours)) {
                let beside = all(&file.with_extension(""));
                found.entry((account.id, session)).or_default().extend(Seen::of(&file).into_iter().chain(beside));
            }
        }
    }
    Ok(found)
}

fn plan(app: &'static App, policy: &TranscriptPolicy) -> Result<Plan> {
    let mut disk = on_disk(app)?;
    let bytes = disk.values().map(weight).sum();
    // Which files a conversation goes on from is known once all of them are here.
    if !app.coming.is_empty() {
        return Ok(Plan { old: vec![], unlinked: HashMap::new(), bytes });
    }
    let (open, gone, mut own, named) = app.read(|view| {
        let gone =
            view.all("SELECT data, at FROM trash", [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Time>(1)?)))?;
        let gone = gone
            .into_iter()
            .map(|(data, at)| Ok((serde_json::from_str(&data)?, Some(at))))
            .collect::<Result<Vec<_>>>()?;
        Ok((view.rows::<Thread>("true", [])?, gone, gone::owned(view)?, gone::named(view, "true", [])?))
    })?;
    let is_old = |(thread, deleted): &(Thread, Option<Time>)| match deleted {
        Some(_) => is_due(*deleted, policy.deleted_compact_days) || is_due(*deleted, policy.deleted_erase_days),
        None => is_due(Some(thread.updated_at), policy.idle_compact_days) && is_at_rest(app, thread),
    };
    let old =
        open.into_iter().map(|thread| (thread, None)).chain(gone).filter(is_old).filter_map(|(thread, deleted)| {
            let own = own.remove(&thread.id).unwrap_or_default().into_iter();
            let sessions: Vec<_> = own.filter_map(|key| Some((key.1.clone(), disk.remove(&key)?))).collect();
            // One that stays has nothing to pack but these.
            (deleted.is_some() || !sessions.is_empty()).then_some(Old { thread, deleted, sessions })
        });
    let old = old.collect();
    named.iter().for_each(|key| drop(disk.remove(key)));
    Ok(Plan { old, unlinked: disk, bytes })
}

fn is_at_rest(app: &App, thread: &Thread) -> bool {
    let is_quiet = thread.status == ThreadStatus::Idle && thread.background_work.is_none() && !thread.incognito;
    is_quiet && !app.sessions.lock().contains_key(&thread.id)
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
        let kept_ratio = ratio(plan.old.iter().flat_map(Old::files).chain(plan.unlinked.values().flatten()));
        let packed = kept_ratio.map_or(0, |ratio| (compact.bytes as f64 * (1.0 - ratio)) as u64);
        let archive_bytes = folders.iter().map(|folder| weight(&folder.files)).sum();
        Ok(Forecast {
            total_bytes: plan.bytes + archive_bytes,
            archive_bytes,
            freed_bytes: erase.bytes + images.bytes + packed,
            unlinked: Unlinked {
                sessions: plan.unlinked.len() as u32,
                bytes: plan.unlinked.values().map(weight).sum(),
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
