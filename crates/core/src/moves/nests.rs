//! Mochis that another machine sends here. The files of one come first and make nothing; the question that brings the
//! rest makes it whole or not at all: its folder is written beside its place, and takes it with the row of the mochi.
//!
//! What was answered to one is kept for good, as for [conversations](super::arrivals). The same question again may
//! bring what changed on the way.

use super::{
    arrivals::{self, write_history},
    brain::{self, Manifest},
    offer::Agent,
    parcel::{Answer, Files, Held, Parcel, Piece, Prints, Receipt},
    scratch,
};
use crate::{
    App, disk,
    error::{Error, Result, log, refuse},
    group::{self, Member},
    mochis::{self, Mochi, away},
    store::{Row, Tx},
    timers::{self, Timer},
};
use api::{
    mochis::{PutPictureParams, Selection},
    moves::{Contents, End},
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::task::spawn_blocking;

/// How long the files of one are kept for a machine that says nothing more, and how much of them.
const LEASE: Duration = Duration::from_secs(10 * 60);
const MOST: u64 = 3 * brain::WHOLE;
const OPEN: i64 = 4;
const EXPIRED: &str = "The files of this move waited for too long. Move the mochi again.";

#[derive(Clone, Serialize, Deserialize)]
struct Nest {
    id: String,
    stage: Stage,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "camelCase")]
enum Stage {
    /// Its files come.
    Receiving,
    /// Its folder is made beside its place, or takes it.
    Placing {
        made: PathBuf,
        brain: PathBuf,
    },
    Here {
        receipt: Box<Receipt>,
        prints: Prints,
        list: Manifest,
    },
    Refused {
        reason: String,
    },
}

impl Row for Nest {
    const TABLE: &'static str = "arrivals";
    const NAME: &'static str = "mochi from another machine";
    type Id = String;

    fn id(&self) -> String {
        self.id.clone()
    }
}

fn key(from: &Member, request: &str) -> String {
    format!("{}/bot/{request}", from.card.core_id)
}

/// The core starts, and was making one. Its machine asks again before long, and it is made then.
pub fn recover(tx: &mut Tx, id: String) -> Result<()> {
    timers::set(tx, &Timer::Arrival(id), tx.now + LEASE)
}

/// Whether something that arrives is a mochi, by its name.
pub fn is_one(id: &str) -> bool {
    id.split('/').nth(1) == Some("bot")
}

/// The files of a mochi: which of them are here, and more of them.
pub async fn files(app: &'static App, from: Member, asked: Files) -> Result<Held> {
    asked.check()?;
    let id = key(&from, &asked.request_id);
    let folder = scratch(app, &id);
    let _alone = app.repositories.lock(folder.clone()).await;
    let known = app.write(|tx| hold(tx, &id))?;
    if let (Stage::Here { receipt, .. }, Some(ask)) = (&known, &asked.ask)
        && receipt.brain.as_ref().is_some_and(|own| ask.contains(own))
    {
        return Ok(Held { held: ask.clone(), ..Held::default() });
    }
    spawn_blocking(move || keep(&folder, asked)).await?
}

/// Notes that a machine still sends something, or refuses to begin with more of it.
fn hold(tx: &mut Tx, id: &str) -> Result<Stage> {
    let nest = match tx.find::<Nest>(id.into())? {
        Some(Nest { stage: Stage::Refused { reason }, .. }) => return Err(Error::Refused(reason)),
        Some(nest) => nest,
        None => {
            let open = "SELECT count(*) FROM arrivals WHERE stage = 'receiving' AND id LIKE '%/bot/%'";
            if tx.one::<i64>(open, [])?.unwrap_or_default() >= OPEN {
                refuse!("{OPEN} mochis are arriving here already; move this one again later");
            }
            let nest = Nest { id: id.into(), stage: Stage::Receiving };
            tx.put(&nest)?;
            nest
        }
    };
    timers::set(tx, &Timer::Arrival(id.into()), tx.now + LEASE)?;
    Ok(nest.stage)
}

fn keep(folder: &Path, asked: Files) -> Result<Held> {
    fs::create_dir_all(folder)?;
    let mut there = Held::default();
    for sha in asked.ask.into_iter().flatten() {
        if folder.join(&sha).exists() {
            there.held.push(sha);
        } else if let Ok(part) = fs::metadata(folder.join(format!("{sha}.part"))) {
            there.at.insert(sha, part.len());
        }
    }
    let mut weight = 0;
    for entry in fs::read_dir(folder)? {
        weight += entry?.metadata()?.len();
    }
    for piece in asked.pieces.into_iter().flatten() {
        let data = piece.read()?;
        weight += data.len() as u64;
        if weight > MOST {
            refuse!("bot.move.files: this move sent more than a mochi may weigh");
        }
        match add(folder, &piece, &data)? {
            Some(at) => drop(there.at.insert(piece.sha, at)),
            None => {
                there.at.remove(&piece.sha);
                there.held.push(piece.sha);
            }
        }
    }
    Ok(there)
}

/// Adds a piece to its file. How far that one is, unless it is whole: one that comes too early is not taken.
fn add(folder: &Path, Piece { sha, size, offset, .. }: &Piece, data: &[u8]) -> Result<Option<u64>> {
    let (whole, part) = (folder.join(sha), folder.join(format!("{sha}.part")));
    if whole.exists() {
        return Ok(None);
    }
    let mut bytes = fs::read(&part).unwrap_or_default();
    if *offset > bytes.len() as u64 {
        return Ok(Some(bytes.len() as u64));
    }
    bytes.truncate(*offset as usize);
    bytes.extend_from_slice(data);
    fs::write(&part, &bytes)?;
    if (bytes.len() as u64) < *size {
        return Ok(Some(bytes.len() as u64));
    }
    if brain::print(&bytes) != *sha {
        fs::remove_file(&part)?;
        refuse!("bot.move.files: what came for {} is not what its print says; move the mochi again", &sha[..12]);
    }
    fs::rename(part, whole)?;
    Ok(None)
}

/// A mochi, all of it but its files. Whoever asks may stop waiting: what was begun still ends one way or the other.
pub async fn hear(app: &'static App, from: Member, parcel: Parcel) -> Result<Answer> {
    tokio::spawn(answer(app, from, parcel)).await?
}

async fn answer(app: &'static App, from: Member, parcel: Parcel) -> Result<Answer> {
    let id = key(&from, &parcel.request_id);
    let _alone = app.repositories.lock(scratch(app, &id)).await;
    let known = app.read(|view| view.find::<Nest>(id.clone()))?.map(|nest| nest.stage);
    if let Some(Stage::Here { receipt, prints, list }) = known {
        if app.read(|view| view.find::<Mochi>(receipt.agent_id))?.is_none() {
            return Ok(Answer::Here(Receipt { gone: Some(true), ..*receipt }));
        }
        let more = match parcel.check(&from.card.core_id) {
            Ok(()) => catch_up(app, &id, parcel, *receipt.clone(), prints, list).await,
            Err(error) => Err(error),
        };
        // It is here, whatever is wrong with the rest: that is no refusal.
        return Ok(
            more.unwrap_or_else(|error| Answer::Here(Receipt { refused: Some(error.problem().message), ..*receipt }))
        );
    }
    parcel.check(&from.card.core_id)?;
    // Whoever was at it is gone.
    clear(app, &id, &app.write(|tx| hold(tx, &id))?, false)?;
    match arrive(app, &id, &from, parcel).await {
        Ok(answer) => Ok(answer),
        Err(error) => {
            let reason = error.problem().message;
            give_up(app, &id, &reason)?;
            Err(Error::Refused(reason))
        }
    }
}

/// The list of its files, or those of them that did not come yet.
fn listed(
    folder: &Path,
    parcel: &Parcel,
    known: &[(String, u64, String)],
) -> Result<std::result::Result<Manifest, Vec<String>>> {
    let Some(tree) = &parcel.tree else { refuse!("bot.move.tree: expected the list of its files") };
    let Ok(list) = fs::read(folder.join(&tree.manifest)) else { return Ok(Err(vec![tree.manifest.clone()])) };
    let list = Manifest::read(&list, std::env::consts::OS)?;
    if (list.files.len(), list.bytes()) != (tree.files, tree.bytes) {
        refuse!("bot.move.brain: its list does not name the files the move counts; move the mochi again");
    }
    let new = list.files.iter().filter(|file| !known.contains(file)).map(|(.., sha)| sha);
    let mut missing: Vec<_> = new.filter(|sha| !folder.join(sha).exists()).cloned().collect();
    missing.sort();
    missing.dedup();
    Ok(if missing.is_empty() { Ok(list) } else { Err(missing) })
}

async fn arrive(app: &'static App, id: &str, from: &Member, parcel: Parcel) -> Result<Answer> {
    if let Some(kind) = &parcel.profile.builtin {
        refuse!("{} is the {kind} mochi that comes with Boite, and this version has none", parcel.profile.name);
    }
    let folder = scratch(app, id);
    let list = match listed(&folder, &parcel, &[])? {
        Ok(list) => list,
        Err(missing) => return Ok(Answer::Missing { missing }),
    };
    wear(app, &parcel).await;
    let wanted = &parcel.profile.selection;
    let agent = Agent {
        provider_id: wanted.provider_id.clone(),
        model: wanted.model.clone(),
        effort: wanted.effort.clone(),
        speed: None,
        permission_mode: wanted.permission_mode,
    };
    let runs = app.read(|view| arrivals::runs_on(view, &agent, api::Time::now()))?;
    let Thread { provider_id, account_id, model, effort, .. } = runs;
    let selection = Selection { provider_id, account_id, model, effort, permission_mode: wanted.permission_mode };
    // Written down before it is made, for whoever has to take it back.
    let (made, brain) = app.write(|tx| {
        let brain = away::place(tx, &parcel.profile)?;
        let name = brain.file_name().unwrap_or_default().to_string_lossy();
        let made = brain.with_file_name(format!(".{name}-{}", &crate::token::hash(id)[..8]));
        tx.put(&Nest { id: id.into(), stage: Stage::Placing { made: made.clone(), brain: brain.clone() } })?;
        Ok((made, brain))
    })?;
    let (to, blobs) = (made.clone(), folder.clone());
    let unpacked = spawn_blocking(move || {
        brain::unpack(&list, &to, |sha| Ok(fs::read(blobs.join(sha))?))?;
        Ok::<_, Error>((mochis::open_items(&to)?, list))
    });
    let (open, list) = unpacked.await??;
    let house = House { brain: brain.clone(), selection, contents: list.contents(open), list };
    let receipt = app.write(|tx| {
        away::settle(&made, &brain)?;
        let written = live(tx, id, from, &parcel, house);
        if written.is_err() {
            // The folder is the last thing that goes: it is taken back with the rest.
            fs::rename(&brain, &made)?;
        }
        written
    })?;
    let _ = fs::remove_dir_all(folder);
    Ok(Answer::Here(receipt))
}

/// The picture it wears, if it came. Without it the mochi shows the robot that its id draws.
async fn wear(app: &'static App, parcel: &Parcel) {
    let Some(data_url) = parcel.profile.picture.clone() else { return };
    let ctx = crate::router::Ctx { app, caller: crate::Caller::Core, client: 0 };
    if let Err(error) = mochis::put_picture(ctx, PutPictureParams { thread_id: None, data_url }).await {
        log!("moves: the picture of {} stays behind: {}", parcel.profile.name, error.problem().message);
    }
}

/// Where a mochi will live, and on what.
struct House {
    brain: PathBuf,
    selection: Selection,
    list: Manifest,
    contents: Contents,
}

fn live(tx: &mut Tx, id: &str, from: &Member, parcel: &Parcel, house: House) -> Result<Receipt> {
    let House { brain, selection, list, contents } = house;
    let thread = away::arrive(tx, parcel, selection, brain)?;
    write_history(tx, &thread, &parcel.history, "mochi")?;
    let end = |core: &str, name: String, cwd: String| End { project_id: core.into(), name, cwd };
    let there = end(&from.card.core_id, from.card.name.clone(), String::new());
    let here = end(&tx.app.keys.id, group::own_name(), thread.cwd.clone());
    let notice = away::notice(parcel, there, here, contents);
    tx.edit(thread.id, |thread: &mut Thread| thread.move_note = Some(notice))?;
    let receipt = Receipt {
        agent_id: parcel.profile.id,
        thread_id: thread.id.to_string(),
        project_ids: vec![],
        group_projects: vec![],
        brain: parcel.tree.as_ref().map(|tree| tree.manifest.clone()),
        refused: None,
        gone: None,
    };
    let stage = Stage::Here { receipt: Box::new(receipt.clone()), prints: parcel.prints()?, list };
    tx.put(&Nest { id: id.into(), stage })?;
    timers::unset(tx, &Timer::Arrival(id.into()))?;
    Ok(receipt)
}

/// The same mochi again. What its machine changed since it came is changed here, and the rest is as it is here.
async fn catch_up(
    app: &'static App,
    id: &str,
    parcel: Parcel,
    mut receipt: Receipt,
    prints: Prints,
    mut list: Manifest,
) -> Result<Answer> {
    let folder = scratch(app, id);
    let named = parcel.tree.as_ref().map(|tree| tree.manifest.clone());
    if named != receipt.brain {
        let new = match listed(&folder, &parcel, &list.files)? {
            Ok(new) => new,
            Err(missing) => return Ok(Answer::Missing { missing }),
        };
        let brain = app.read(|view| view.get::<Mochi>(receipt.agent_id))?.brain;
        rewrite(&brain, &folder, &list, &new)?;
        (list, receipt.brain) = (new, named);
    }
    app.write(|tx| {
        let prints = away::catch_up(tx, &parcel, &prints)?;
        tx.put(&Nest { id: id.into(), stage: Stage::Here { receipt: Box::new(receipt.clone()), prints, list } })
    })?;
    let _ = fs::remove_dir_all(folder);
    Ok(Answer::Here(receipt))
}

/// Changes the files of a mochi that lives here by what changed between two lists.
fn rewrite(brain: &Path, staged: &Path, before: &Manifest, now: &Manifest) -> Result<()> {
    for file in now.files.iter().filter(|file| !before.files.contains(file)) {
        let (path, _, sha) = file;
        let to = brain.join(path);
        fs::create_dir_all(to.parent().unwrap_or(brain))?;
        disk::write_whole(&to, fs::read(staged.join(sha))?)?;
    }
    for (path, _, sha) in &before.files {
        let is_there = now.files.iter().any(|(other, ..)| other == path);
        let own = brain.join(path);
        if !is_there && fs::read(&own).is_ok_and(|bytes| brain::print(&bytes) == *sha) {
            fs::remove_file(own)?;
        }
    }
    Ok(())
}

/// Takes away what was made of one that is not here, and its files if nobody waits for them any more.
fn clear(app: &'static App, id: &str, stage: &Stage, is_over: bool) -> Result<()> {
    let gone = |folder: &Path| match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    if is_over {
        gone(&scratch(app, id))?;
    }
    if let Stage::Placing { made, brain } = stage {
        let own = "SELECT 1 FROM mochis WHERE data ->> 'brain' = ?1";
        let owner = app.read(|view| view.one::<i64>(own, [brain.to_string_lossy()]))?;
        // The core ended between the two: the folder had its place, and nobody lives in it.
        let is_lost = !made.exists() && owner.is_none();
        gone(if is_lost { brain } else { made })?;
    }
    Ok(())
}

/// Nothing will come of it. What it left here goes, and only that.
fn give_up(app: &'static App, id: &str, reason: &str) -> Result<()> {
    let known = app.read(|view| view.find::<Nest>(id.into()))?.map_or(Stage::Receiving, |nest| nest.stage);
    clear(app, id, &known, true)?;
    if matches!(known, Stage::Here { .. } | Stage::Refused { .. }) {
        return Ok(());
    }
    app.write(|tx| {
        tx.put(&Nest { id: id.into(), stage: Stage::Refused { reason: reason.into() } })?;
        timers::unset(tx, &Timer::Arrival(id.into()))
    })
}

/// Nothing more came of it for a while, unless something did just now.
pub async fn expire(app: &'static App, id: &str) {
    let timer = serde_json::to_string(&Timer::Arrival(id.into()));
    let again = app.read(|view| view.one::<i64>("SELECT 1 FROM timers WHERE what = ?1", [timer?]));
    let over = match again {
        Ok(None) => give_up(app, id, EXPIRED),
        Ok(Some(_)) => Ok(()),
        Err(error) => Err(error),
    };
    over.unwrap_or_else(|error| log!("moves: {error:?}"));
}

/// What the Boite before this one answered to a machine. What it knew of the parts is not known here, so all of them
/// are new if that one asks again.
pub fn answered(tx: &mut Tx, id: String, answer: Value) -> Result<()> {
    let receipt = serde_json::from_value(answer)?;
    tx.put(&Nest { id, stage: Stage::Here { receipt, prints: Prints::default(), list: Manifest::default() } })
}
