//! A mochi from another machine. Its files come first and make nothing; the question that brings the rest makes it
//! whole or not at all: its folder is written beside its place, and takes it with the row of the mochi.
//!
//! The same question again may bring what changed on the way.

use super::{
    arrivals::{self, Place, Stage, add, give_up, hold, write_history},
    brain::{self, Manifest},
    guests::runs_on,
    offer::History,
    parcel::{Answer, Files, Held, Parcel, Piece, Receipt},
    plain, scratch,
};
use crate::{
    App, disk,
    error::{Error, Result, log, refuse},
    group::{self, Member},
    mochis::{self, Mochi, away},
};
use api::{
    Time,
    mochis::{PutPictureParams, Selection},
    moves::{Contents, End, Notice},
    threads::Thread,
};
use std::{fs, io, path::Path};
use tokio::task::spawn_blocking;

/// The most that one move may send. What changes on the way comes again.
const MOST: u64 = 3 * brain::WHOLE;

fn key(from: &Member, request: &str) -> String {
    format!("{}/bot/{request}", from.card.core_id)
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
    if let (Stage::Lives { receipt, .. }, Some(ask)) = (&known, &asked.ask)
        && receipt.brain.as_ref().is_some_and(|own| ask.contains(own))
    {
        return Ok(Held { held: ask.clone(), ..Held::default() });
    }
    spawn_blocking(move || keep(&folder, asked)).await?
}

/// Keeps each file by its print, and what came of one that is not whole beside those.
fn keep(folder: &Path, asked: Files) -> Result<Held> {
    fs::create_dir_all(folder)?;
    let (mut there, mut weight) = (Held::default(), 0);
    for entry in fs::read_dir(folder)? {
        weight += entry?.metadata()?.len();
    }
    let part = |sha: &str| folder.join(format!("{sha}.part"));
    for sha in asked.ask.into_iter().flatten() {
        if folder.join(&sha).exists() {
            there.held.push(sha);
        } else if let Ok(part) = fs::metadata(part(&sha)) {
            there.at.insert(sha, part.len());
        }
    }
    for piece in asked.pieces.into_iter().flatten() {
        let data = piece.read()?;
        let (Piece { sha, size, offset, .. }, whole) = (&piece, folder.join(&piece.sha));
        weight += data.len() as u64;
        if weight > MOST {
            refuse!("bot.move.files: this move sent more than a mochi may weigh");
        }
        if !whole.exists() {
            let known = add(&part(sha), *offset, &data)?;
            if known < *size {
                there.at.insert(piece.sha, known);
                continue;
            }
            if brain::print(&fs::read(part(sha))?) != *sha {
                fs::remove_file(part(sha))?;
                refuse!("bot.move.files: {} is not what its print says; move the mochi again", &sha[..12]);
            }
            fs::rename(part(sha), whole)?;
        }
        there.at.remove(sha);
        there.held.push(piece.sha);
    }
    Ok(there)
}

/// A mochi, all of it but its files. Whoever asks may stop waiting: what was begun still ends one way or the other.
pub async fn hear(app: &'static App, from: Member, parcel: Parcel) -> Result<Answer> {
    tokio::spawn(answer(app, from, parcel)).await?
}

async fn answer(app: &'static App, from: Member, mut parcel: Parcel) -> Result<Answer> {
    let id = key(&from, &parcel.request_id);
    let _alone = app.repositories.lock(scratch(app, &id)).await;
    let folder = scratch(app, &id);
    let unfolded = if parcel.v == 1 { plain::unfold(&mut parcel, &folder) } else { Ok(()) };
    let checked = unfolded.and_then(|()| parcel.check(&from.card.core_id));
    if checked.is_ok() {
        wear(app, &mut parcel).await;
    }
    if let Some(Stage::Lives { receipt, before, list }) = app.read(|view| arrivals::stage(view, &id))? {
        let Some(mochi) = app.read(|view| view.find::<Mochi>(receipt.agent_id))? else {
            return Ok(Answer::Here(Receipt { gone: Some(true), ..receipt }));
        };
        let receipt_then = receipt.clone();
        let more = checked.and_then(|()| catch_up(app, &id, &mochi.brain, parcel, receipt_then, before, list));
        // It is here, whatever is wrong with the rest: that is no refusal.
        return Ok(more.unwrap_or_else(|error| {
            let refused = Some(error.problem().message);
            Answer::Here(Receipt { refused, ..receipt })
        }));
    }
    checked?;
    app.write(|tx| hold(tx, &id))?;
    // Whoever was at it is gone.
    arrivals::undo(app, &id).await?;
    match arrive(app, &id, &from, parcel).await {
        Ok(answer) => Ok(answer),
        Err(error) => {
            let reason = error.problem().message;
            give_up(app, &id, &reason).await?;
            Err(Error::Refused(reason))
        }
    }
}

/// The list of its files, or those of them that did not come yet.
fn listed(folder: &Path, parcel: &Parcel, known: &Manifest) -> Result<Result<Manifest, Vec<String>>> {
    let Some(tree) = &parcel.tree else { refuse!("bot.move.tree: expected the list of its files") };
    let Ok(list) = fs::read(folder.join(&tree.manifest)) else { return Ok(Err(vec![tree.manifest.clone()])) };
    let list = Manifest::read(&list, std::env::consts::OS)?;
    if (list.files.len(), list.bytes()) != (tree.files, tree.bytes) {
        refuse!("bot.move.brain: its list does not name the files the move counts; move the mochi again");
    }
    let new = list.files.iter().filter(|file| !known.files.contains(file)).map(|(.., sha)| sha);
    let mut missing: Vec<_> = new.filter(|sha| !folder.join(sha).exists()).cloned().collect();
    missing.sort();
    missing.dedup();
    Ok(if missing.is_empty() { Ok(list) } else { Err(missing) })
}

async fn arrive(app: &'static App, id: &str, from: &Member, parcel: Parcel) -> Result<Answer> {
    let folder = scratch(app, id);
    let list = match listed(&folder, &parcel, &Manifest::default())? {
        Ok(list) => list,
        Err(missing) => return Ok(Answer::Missing { missing }),
    };
    let (made, brain, selection) = app.write(|tx| {
        let wanted = &parcel.profile.selection;
        let Some(Thread { provider_id, account_id, model, effort, .. }) = runs_on(tx, app, wanted)? else {
            let (here, name) = (group::own_name(), &parcel.profile.name);
            refuse!(
                { "field": "machine", "expected": "a signed-in account" },
                "agents.move: {here} has no signed-in account to run {name}; sign in there first"
            );
        };
        let selection = Selection { provider_id, account_id, model, effort, permission_mode: wanted.permission_mode };
        let brain = away::place(tx, &parcel.profile)?;
        let name = brain.file_name().unwrap_or_default().to_string_lossy();
        let made = brain.with_file_name(format!(".{name}-{}", &crate::token::hash(id)[..8]));
        let place = Place::Folder { made: made.clone(), brain: brain.clone() };
        arrivals::put(tx, id, Stage::Placing { place })?;
        Ok((made, brain, selection))
    })?;
    let (to, blobs) = (made.clone(), folder.clone());
    let unpacked = spawn_blocking(move || {
        brain::unpack(&list, &to, |sha| Ok(fs::read(blobs.join(sha))?))?;
        Ok::<_, Error>((list.contents(mochis::open_items(&to)?), list))
    });
    let (contents, list) = unpacked.await??;
    let receipt = app.write(|tx| {
        let thread = away::arrive(tx, &parcel, selection, brain.clone())?;
        write_history(tx, &thread, &parcel.history, "mochi")?;
        let notice = notice(app, from, &parcel, &thread, contents);
        tx.edit(thread.id, |thread: &mut Thread| thread.move_note = Some(notice))?;
        let receipt = Receipt::new(&parcel, &thread);
        arrivals::put(tx, id, Stage::Lives { receipt: receipt.clone(), before: kept(parcel), list })?;
        // The last thing that may fail, for no write takes it back.
        away::settle(&made, &brain)?;
        Ok(receipt)
    })?;
    let _ = fs::remove_dir_all(folder);
    Ok(Answer::Here(receipt))
}

/// What its agent has to know of the way it came, and of what did not.
fn notice(app: &App, from: &Member, parcel: &Parcel, thread: &Thread, brain: Contents) -> Notice {
    let (project_id, name, os) = (from.card.core_id.clone(), from.card.name.clone(), from.card.os.as_deref());
    let from = End { project_id, name, cwd: String::new() };
    let to = End { project_id: app.keys.id.clone(), name: group::own_name(), cwd: thread.cwd.clone() };
    let at = Time::now();
    let note = mochis::moved::note(parcel, (&from.name, os), &to.name, at, brain);
    Notice { from, to, note, at, by: None }
}

/// The picture it wears, if it came. Without it the mochi shows the robot that its id draws.
async fn wear(app: &'static App, parcel: &mut Parcel) {
    let Some(data_url) = parcel.profile.picture.take() else { return };
    let ctx = crate::router::Ctx { app, caller: crate::Caller::Core, client: 0 };
    if let Err(error) = mochis::put_picture(ctx, PutPictureParams { thread_id: None, data_url }).await {
        log!("moves: the picture of {} stays behind: {}", parcel.profile.name, error.problem().message);
    }
}

fn kept(parcel: Parcel) -> Option<Box<Parcel>> {
    Some(Box::new(Parcel { history: History::default(), ..parcel }))
}

/// The same mochi again. What its machine changed since it came is changed here, and the rest is as it is here.
fn catch_up(
    app: &'static App,
    id: &str,
    brain: &Path,
    parcel: Parcel,
    mut receipt: Receipt,
    before: Option<Box<Parcel>>,
    mut list: Manifest,
) -> Result<Answer> {
    let folder = scratch(app, id);
    let named = parcel.tree.as_ref().map(|tree| tree.manifest.clone());
    if named != receipt.brain {
        let new = match listed(&folder, &parcel, &list)? {
            Ok(new) => new,
            Err(missing) => return Ok(Answer::Missing { missing }),
        };
        rewrite(brain, &folder, &list, &new)?;
        (list, receipt.brain) = (new, named);
    }
    app.write(|tx| {
        away::catch_up(tx, &parcel, before.as_deref())?;
        arrivals::put(tx, id, Stage::Lives { receipt: receipt.clone(), before: kept(parcel), list })
    })?;
    let _ = fs::remove_dir_all(folder);
    Ok(Answer::Here(receipt))
}

/// Changes the files of a mochi that lives here by what changed between two lists.
fn rewrite(brain: &Path, staged: &Path, before: &Manifest, now: &Manifest) -> Result<()> {
    for (path, _, sha) in now.files.iter().filter(|file| !before.files.contains(file)) {
        let to = brain.join(path);
        fs::create_dir_all(to.parent().unwrap_or(brain))?;
        disk::write_whole(&to, fs::read(staged.join(sha))?)?;
    }
    for (path, _, sha) in &before.files {
        let own = brain.join(path);
        let is_there = now.files.iter().any(|(other, ..)| other == path);
        if !is_there && fs::read(&own).is_ok_and(|bytes| brain::print(&bytes) == *sha) {
            fs::remove_file(own)?;
        }
    }
    Ok(())
}

/// Takes away the folder of one that never lived here.
pub fn clear(app: &'static App, made: &Path, brain: &Path) -> Result<()> {
    let own = "SELECT 1 FROM mochis WHERE data ->> 'brain' = ?1";
    let owner = app.read(|view| view.one::<i64>(own, [brain.to_string_lossy()]))?;
    // The core ended between the two: the folder had its place, and nobody lives in it.
    let is_lost = !made.exists() && owner.is_none();
    match fs::remove_dir_all(if is_lost { brain } else { made }) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}
