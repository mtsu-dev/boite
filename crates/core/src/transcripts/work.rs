//! What is due is done here: files packed, read back and only then removed, and packs erased.

use super::{
    About, Folder, Old,
    contents::{Contents, RECORDS},
    folders, is_at_rest, is_due,
    pack::{Seen, pack, weight},
    pack_of, plan, policy,
};
use crate::{
    App,
    error::{Error, Result, log},
    store::Tx,
    turns,
};
use api::{Time, threads::Thread, transcripts::Progress};
use std::{collections::HashSet, fs, path::Path};

/// Does what is due, unless that is being done.
pub fn start(app: &'static App) {
    let mut progress = app.packing.lock();
    if progress.running {
        return;
    }
    *progress = Progress { running: true, ..Progress::default() };
    app.hub.lock().emit(&*progress);
    host::task::spawn_blocking(move || {
        let done = work(app);
        tell(app, |progress| {
            (progress.running, progress.remaining, progress.finished_at) = (false, 0, Some(Time::now()));
            if let Err(error) = done {
                log!("transcripts: {error:?}");
                progress.last_error = Some(error.problem().message);
            }
        });
    });
}

fn tell(app: &'static App, change: impl FnOnce(&mut Progress)) {
    let mut progress = app.packing.lock();
    change(&mut progress);
    app.hub.lock().emit(&*progress);
}

fn work(app: &'static App) -> Result<()> {
    let mut last = None;
    // What the person chose may change while this works.
    while let Some(policy) = app.read(|view| policy(view))?.filter(|policy| last != Some(*policy)) {
        last = Some(policy);
        let is_wanted = || Ok::<_, Error>(app.read(|view| self::policy(view))? == Some(policy));
        let old = plan(app, &policy)?;
        for (index, one) in old.iter().enumerate() {
            if !is_wanted()? {
                break;
            }
            step(app, old.len() - index, || put_away(app, one));
        }
        // Those of an older version, which are of no conversation here any more. Each has to be opened to tell.
        if policy.deleted_erase_days.is_none() {
            continue;
        }
        for folder in folders(app) {
            if !is_wanted()? {
                break;
            }
            if is_due(folder.about.deleted_at, policy.deleted_erase_days) {
                step(app, 0, || erase(&folder));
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

fn put_away(app: &'static App, old: &Old) -> Result<Freed> {
    let Old { thread, sessions } = old;
    let folder = pack_of(app, thread.id);
    let (mut contents, mut packed) = (Contents::of(&folder), 0);
    for (session, files) in sessions {
        packed += pack_all(&folder, session, files, &mut contents)?;
    }
    let about = About {
        title: thread.title.clone(),
        cwd: thread.cwd.clone(),
        provider: thread.provider_id.clone(),
        model: thread.model.clone(),
        created_at: thread.created_at,
        updated_at: thread.updated_at,
        packed_at: Time::now(),
        ..About::default()
    };
    contents.save(&folder, about)?;
    // Whoever took it up again meanwhile keeps its files. The pack is of no harm.
    if !app.write(|tx| leave(tx, old))? {
        return Ok((0, 0, 0));
    }
    let freed = sessions.iter().map(|(_, files)| remove(files)).sum::<Result<u64>>()?;
    Ok((1, 0, freed.saturating_sub(packed)))
}

/// The conversation does without its files from here on, unless something became of it since it was looked at.
fn leave(tx: &mut Tx, Old { thread, sessions }: &Old) -> Result<bool> {
    let now = tx.find::<Thread>(thread.id)?;
    let same = |now: &Thread| (now.updated_at, &now.session_id) == (thread.updated_at, &thread.session_id);
    let is_same = now.is_some_and(|now| same(&now) && is_at_rest(tx.app, &now));
    // The one it goes on from may be of another too, and then only those before it are packed.
    if is_same && sessions.iter().any(|(session, _)| thread.session_id.as_ref() == Some(session)) {
        turns::lose_session(tx, thread.id)?;
    }
    Ok(is_same)
}

/// Packs the files of a conversation in a folder with its name, each under its own.
fn pack_all(folder: &Path, session: &str, files: &[Seen], contents: &mut Contents) -> Result<u64> {
    let Some(above) = files.first().and_then(|first| first.path.parent()) else { return Ok(0) };
    let mut names = HashSet::new();
    files.iter().try_fold(0, |bytes, file| {
        // Those of Codex are in the folder of the day each began.
        let name = file.path.strip_prefix(above).ok().or(file.path.file_name().map(Path::new)).unwrap_or(&file.path);
        let mut name = name.to_string_lossy().replace('\\', "/");
        name.truncate(name.strip_suffix(".zst").unwrap_or(&name).len());
        while !names.insert(name.clone()) {
            name = format!("other/{name}");
        }
        let to = format!("{session}/{name}.zst");
        let packed = pack(file, &folder.join(&to))?;
        if to.ends_with(RECORDS) {
            contents.add(folder, to)?;
        }
        Ok(bytes + packed)
    })
}

pub fn remove(files: &[Seen]) -> Result<u64> {
    let bytes = files.iter().map(Seen::remove).sum::<Result<u64>>()?;
    for file in files {
        // Only a folder that is empty goes. The one of a project may be of use again.
        let beside = file.path.with_extension("");
        drop(fs::remove_dir(beside.join("subagents")).and(fs::remove_dir(beside.join("tool-results"))));
        drop(fs::remove_dir(beside));
    }
    Ok(bytes)
}

fn erase(folder: &Folder) -> Result<Freed> {
    fs::remove_dir_all(&folder.path)?;
    Ok((0, 1, weight(&folder.files)))
}
