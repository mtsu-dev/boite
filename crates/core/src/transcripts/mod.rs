//! Conversations that are old: the files their agents keep of them are packed, then erased, as the person chose.
//!
//! An open conversation stays whole in the app, and the agent of its next prompt is told what was said. A deleted one
//! leaves the journal once its pack has what was said in it. A pack is a folder, `packed/<conversation>/`, which says by
//! itself what it is [about](About).
//!
//! Only the files of an account that this core made are ever touched, and only those of one conversation. What is in
//! the person's own folder may be of a conversation they have in a terminal too, or in another Boite.

mod pack;

use crate::{
    App, attachments,
    disk::write_whole,
    error::{Error, Result, log},
    messages,
    outside::{self, Kept},
    router::{Ctx, Routes},
    settings::settings,
    store::{Db, Tx},
    threads,
    timers::{self, Timer},
    turns,
};
use api::{
    AccountId, Empty, ThreadId, Time,
    accounts::Account,
    rules::Whole,
    settings::{TranscriptMode, TranscriptPolicy},
    threads::{Thread, ThreadStatus},
    transcripts::{
        CompactUnlinked, Forecast, Images, Preview, PreviewParams, Progress, Read, Step, Unlinked, UnlinkedParams,
    },
};
use pack::{Seen, all, pack, strip, weight};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    time::Duration,
};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// A deletion may be taken back for this long, even when it is packed at once.
const REGRET: Duration = Duration::from_secs(60);
const ABOUT: &str = "about.json";
/// How many files a forecast packs a piece of, and how large a piece.
const SAMPLE: (usize, u64) = (6, 1 << 20);

pub fn routes(routes: &mut Routes) {
    routes.call::<Preview, _>(preview);
    routes.call::<Read, _>(|ctx: Ctx, _: Empty| async move { Ok(ctx.app.packing.lock().clone()) });
    routes
        .call::<CompactUnlinked, _>(|ctx: Ctx, UnlinkedParams { days }| async move { Ok(start(ctx.app, Some(days))) });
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

/// Something was put away, or the person chose otherwise.
pub fn consider(tx: &mut Tx, chose: bool) -> Result<()> {
    if policy(tx)?.is_none() {
        return timers::unset(tx, &Timer::Pack);
    }
    let wait = if chose { Duration::ZERO } else { REGRET };
    timers::set(tx, &Timer::Pack, tx.now + wait)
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
#[serde(rename_all = "camelCase")]
struct About {
    title: String,
    cwd: String,
    provider: String,
    model: Option<String>,
    created_at: Time,
    updated_at: Time,
    /// Absent while the conversation is still in the app.
    deleted_at: Option<Time>,
    packed_at: Time,
    images_erased: bool,
}

struct Folder {
    path: PathBuf,
    about: About,
    files: Vec<Seen>,
}

/// A conversation to pack, with the files its agent has of it.
struct Old {
    thread: Thread,
    deleted: Option<Time>,
    files: Vec<Seen>,
}

type Session = (AccountId, String);

struct Plan {
    old: Vec<Old>,
    /// What no conversation names.
    unlinked: HashMap<Session, Vec<Seen>>,
    bytes: u64,
}

fn packed(app: &App) -> PathBuf {
    app.dir.join("packed")
}

fn folders(app: &App) -> Vec<Folder> {
    let entries = fs::read_dir(packed(app)).into_iter().flatten().flatten();
    let folders = entries.filter_map(|entry| {
        let path = entry.path();
        let about = serde_json::from_slice(&fs::read(path.join(ABOUT)).ok()?).ok()?;
        Some(Folder { files: all(&path), about, path })
    });
    folders.collect()
}

fn is_due(since: Option<Time>, days: Option<Whole<0, 3650>>) -> bool {
    since.zip(days).is_some_and(|(since, days)| since + DAY * days.0 <= Time::now())
}

/// The files of the accounts that this core made. One that a link leads out of its folder to is not.
fn on_disk(app: &'static App) -> Result<HashMap<Session, Vec<Seen>>> {
    let ours = app.dir.canonicalize()?;
    let mut found = HashMap::<Session, Vec<Seen>>::new();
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
    let bytes = disk.values().map(|files| weight(files)).sum();
    let (open, gone) = app.read(|view| {
        let gone =
            view.all("SELECT data, at FROM trash", [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Time>(1)?)))?;
        let gone = gone
            .into_iter()
            .map(|(data, at)| Ok((serde_json::from_str(&data)?, Some(at))))
            .collect::<Result<Vec<_>>>()?;
        Ok((view.rows::<Thread>("true", [])?, gone))
    })?;
    let key = |thread: &Thread| Some((thread.account_id, thread.session_id.clone()?));
    // A copy of a conversation goes on from the files of the first until it has its own.
    let mut names = HashMap::<Session, u32>::new();
    for name in open.iter().chain(gone.iter().map(|(thread, _)| thread)).filter_map(key) {
        *names.entry(name).or_default() += 1;
    }
    let is_old = |(thread, deleted): &(Thread, Option<Time>)| match deleted {
        Some(_) => is_due(*deleted, policy.deleted_compact_days) || is_due(*deleted, policy.deleted_erase_days),
        None => is_due(Some(thread.updated_at), policy.idle_compact_days) && is_at_rest(app, thread),
    };
    let old =
        open.into_iter().map(|thread| (thread, None)).chain(gone).filter(is_old).filter_map(|(thread, deleted)| {
            let own = key(&thread).filter(|key| names[key] == 1);
            let files = own.and_then(|key| disk.remove(&key)).unwrap_or_default();
            // One that stays has nothing to pack but these.
            (deleted.is_some() || !files.is_empty()).then_some(Old { thread, deleted, files })
        });
    let old = old.collect();
    disk.retain(|key, _| !names.contains_key(key));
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
            add(if leaves { &mut erase } else { &mut compact }, weight(&old.files));
        }
        for folder in &folders {
            if is_due(folder.about.deleted_at, policy.deleted_erase_days) {
                add(&mut erase, weight(&folder.files));
            } else if is_due(folder.about.deleted_at, policy.images_erase_days) && !folder.about.images_erased {
                let shown = folder.files.iter().filter(|file| is_image(&file.path));
                shown.for_each(|file| (images.count, images.bytes) = (images.count + 1, images.bytes + file.bytes));
            }
        }
        let kept_ratio = ratio(plan.old.iter().flat_map(|old| &old.files).chain(plan.unlinked.values().flatten()));
        let packed = kept_ratio.map_or(0, |ratio| (compact.bytes as f64 * (1.0 - ratio)) as u64);
        let archive_bytes = folders.iter().map(|folder| weight(&folder.files)).sum();
        Ok(Forecast {
            total_bytes: plan.bytes + archive_bytes,
            archive_bytes,
            freed_bytes: erase.bytes + images.bytes + packed,
            unlinked: Unlinked {
                sessions: plan.unlinked.len() as u32,
                bytes: plan.unlinked.values().map(|files| weight(files)).sum(),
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

/// Does what is due, unless that is being done. What no conversation names is packed when the person asked for it.
fn start(app: &'static App, unlinked: Option<u32>) -> Progress {
    let mut progress = app.packing.lock();
    if progress.running {
        return progress.clone();
    }
    *progress = Progress { running: true, ..Progress::default() };
    app.hub.lock().emit(&*progress);
    tokio::task::spawn_blocking(move || {
        let done = work(app, unlinked);
        tell(app, |progress| {
            (progress.running, progress.remaining, progress.finished_at) = (false, 0, Some(Time::now()));
            if let Err(error) = done {
                log!("transcripts: {error:?}");
                progress.last_error = Some(error.problem().message);
            }
        });
    });
    progress.clone()
}

fn tell(app: &'static App, change: impl FnOnce(&mut Progress)) {
    let mut progress = app.packing.lock();
    change(&mut progress);
    app.hub.lock().emit(&*progress);
}

fn work(app: &'static App, unlinked: Option<u32>) -> Result<()> {
    if let Some(days) = unlinked {
        let nothing = TranscriptPolicy {
            idle_compact_days: None,
            deleted_compact_days: None,
            deleted_erase_days: None,
            images_erase_days: None,
        };
        for ((_, session), files) in plan(app, &nothing)?.unlinked {
            let written = files.iter().filter_map(|file| file.written.elapsed().ok()).min();
            if written.is_some_and(|ago| ago >= DAY * days) {
                step(app, 0, || put_away_unlinked(app, &session, &files));
            }
        }
    }
    let mut last = None;
    // What the person chose may change while this works.
    while let Some(policy) = app.read(|view| policy(view))?.filter(|policy| last != Some(*policy)) {
        last = Some(policy);
        let is_wanted = || Ok::<_, Error>(app.read(|view| self::policy(view))? == Some(policy));
        let old = plan(app, &policy)?.old;
        for (index, one) in old.iter().enumerate() {
            if !is_wanted()? {
                break;
            }
            step(app, old.len() - index, || put_away(app, one));
        }
        for folder in folders(app) {
            if !is_wanted()? {
                break;
            }
            if is_due(folder.about.deleted_at, policy.deleted_erase_days) {
                step(app, 0, || erase(&folder));
            } else if is_due(folder.about.deleted_at, policy.images_erase_days) && !folder.about.images_erased {
                step(app, 0, || erase_images(folder));
            }
        }
    }
    Ok(())
}

/// What one step packed and erased, and the bytes it freed.
type Freed = (u32, u32, u64);

/// One that fails is told, and the others go on: it is due again at the next look.
fn step(app: &'static App, remaining: usize, act: impl FnOnce() -> Result<Freed>) {
    let freed = act();
    tell(app, |progress| {
        progress.remaining = remaining.saturating_sub(1) as u32;
        match freed {
            Ok((compacted, erased, bytes)) => {
                progress.compacted += compacted;
                progress.erased += erased;
                progress.freed_bytes += bytes;
            }
            Err(error) => {
                log!("transcripts: {error:?}");
                progress.last_error = Some(error.problem().message);
            }
        }
    });
}

fn put_away(app: &'static App, Old { thread, deleted, files }: &Old) -> Result<Freed> {
    let folder = packed(app).join(thread.id.to_string());
    let mut packed = pack_all(&folder, thread.session_id.as_deref().unwrap_or_default(), files)?;
    if deleted.is_some() {
        packed += pack_journal(app, thread.id, &folder)?;
    }
    let about = About {
        title: thread.title.clone(),
        cwd: thread.cwd.clone(),
        provider: thread.provider_id.clone(),
        model: thread.model.clone(),
        created_at: thread.created_at,
        updated_at: thread.updated_at,
        deleted_at: *deleted,
        packed_at: Time::now(),
        images_erased: false,
    };
    write_whole(&folder.join(ABOUT), serde_json::to_vec(&about)?)?;
    // Whoever took it up again meanwhile keeps its files. The pack is of no harm.
    if !app.write(|tx| leave(tx, thread, deleted.is_some()))? {
        return Ok((0, 0, 0));
    }
    Ok((1, 0, remove(files)?.saturating_sub(packed)))
}

/// The conversation does without its files from here on, unless something became of it since it was looked at.
fn leave(tx: &mut Tx, thread: &Thread, is_deleted: bool) -> Result<bool> {
    if is_deleted {
        let is_there = tx.one::<i64>("SELECT 1 FROM trash WHERE id = ?1", [thread.id])?.is_some();
        if is_there {
            threads::forget(tx, thread.id)?;
        }
        return Ok(is_there);
    }
    let now = tx.find::<Thread>(thread.id)?;
    let same = |now: &Thread| (now.updated_at, &now.session_id) == (thread.updated_at, &thread.session_id);
    let is_same = now.is_some_and(|now| same(&now) && is_at_rest(tx.app, &now));
    if is_same {
        turns::lose_session(tx, thread.id)?;
    }
    Ok(is_same)
}

fn put_away_unlinked(app: &'static App, session: &str, files: &[Seen]) -> Result<Freed> {
    let folder = packed(app).join(format!("session-{session}"));
    let packed = pack_all(&folder, session, files)?;
    let about = About { title: session.into(), packed_at: Time::now(), ..About::default() };
    write_whole(&folder.join(ABOUT), serde_json::to_vec(&about)?)?;
    Ok((1, 0, remove(files)?.saturating_sub(packed)))
}

/// Packs the files of a conversation in a folder with its name, each under its own.
fn pack_all(folder: &Path, session: &str, files: &[Seen]) -> Result<u64> {
    let Some(above) = files.first().and_then(|first| first.path.parent()) else { return Ok(0) };
    files.iter().try_fold(0, |bytes, file| {
        let name = file.path.strip_prefix(above).unwrap_or(&file.path).to_string_lossy();
        Ok(bytes + pack(file, &folder.join(session).join(format!("{name}.zst")))?)
    })
}

fn remove(files: &[Seen]) -> Result<u64> {
    let bytes = files.iter().map(Seen::remove).sum::<Result<u64>>()?;
    for file in files {
        // Only a folder that is empty goes. The one of a project may be of use again.
        let beside = file.path.with_extension("");
        drop(fs::remove_dir(beside.join("subagents")).and(fs::remove_dir(beside.join("tool-results"))));
        drop(fs::remove_dir(beside));
    }
    Ok(bytes)
}

/// What was said in a conversation that leaves the journal, a line for each turn and message, and the files in it.
fn pack_journal(app: &'static App, thread: ThreadId, folder: &Path) -> Result<u64> {
    let (lines, files) = app.read(|view| {
        let turns = view
            .all("SELECT data FROM turns WHERE thread = ?1 ORDER BY queued", [thread], |row| row.get::<_, String>(0))?;
        let mut lines: Vec<_> = turns.iter().map(|turn| format!(r#"{{"k":"turn","turn":{turn}}}"#)).collect();
        let said = "SELECT seq, data FROM messages WHERE thread = ?1 ORDER BY seq";
        for (seq, head) in view.all(said, [thread], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))? {
            let head: Value = serde_json::from_str(&head)?;
            let line = json!({ "k": "message", "message": head, "parts": messages::parts(view, seq)? });
            lines.push(line.to_string());
        }
        let held = attachments::all_held(view, "message IN (SELECT seq FROM messages WHERE thread = ?1)", thread)?;
        let files = held.iter().map(|id| attachments::Stored::find(view, id)).collect::<Result<Vec<_>>>()?;
        Ok((lines, files.into_iter().flatten().map(|file| file.path(app)).collect::<Vec<_>>()))
    })?;
    let mut bytes =
        pack::write(&folder.join("journal.jsonl.zst"), |out| Ok(writeln!(out, "{}", lines.join("\n"))?), |_| Ok(()))?;
    for file in files.iter().filter(|file| file.is_file()) {
        // Each is in a folder of its own, named after its id.
        let id = file.parent().and_then(Path::file_name).unwrap_or_default();
        let to = folder.join("files").join(id);
        fs::create_dir_all(&to)?;
        bytes += fs::copy(file, to.join(file.file_name().unwrap_or_default()))?;
    }
    Ok(bytes)
}

fn erase(folder: &Folder) -> Result<Freed> {
    fs::remove_dir_all(&folder.path)?;
    Ok((0, 1, weight(&folder.files)))
}

fn erase_images(Folder { path, mut about, files }: Folder) -> Result<Freed> {
    for file in files.iter().filter(|file| !file.path.ends_with(ABOUT)) {
        if is_image(&file.path) {
            fs::remove_file(&file.path)?;
        } else if file.path.to_string_lossy().ends_with(".jsonl.zst") {
            strip(&file.path)?;
        }
    }
    about.images_erased = true;
    write_whole(&path.join(ABOUT), serde_json::to_vec(&about)?)?;
    Ok((0, 0, weight(&files).saturating_sub(weight(&all(&path)))))
}
