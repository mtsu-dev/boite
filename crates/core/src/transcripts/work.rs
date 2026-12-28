//! What is due is done here: files packed, read back and only then removed, and packs erased.

use super::{
    ABOUT, About, Folder, Old,
    contents::{Contents, RECORDS},
    folders, is_at_rest, is_due, is_idle, is_image,
    pack::{self, Seen, all, pack, strip, weight},
    packed, plan, policy, takes_unlinked,
    used::is_used,
};
use crate::{
    App, attachments,
    disk::write_whole,
    error::{Error, Result, log},
    import, messages,
    store::Tx,
    threads, turns,
};
use api::{ThreadId, Time, settings::TranscriptPolicy, threads::Thread, transcripts::Progress};
use std::{collections::HashSet, fs, iter, path::Path};

/// How long nobody wrote to what no conversation names when it is packed by itself, in days. Who works with one in a
/// terminal comes back to it within a week, and it is what a person asks for by hand.
pub const QUIET: u32 = 7;

/// Does what is due, unless that is being done. What no conversation names is packed when the person asked for it, now
/// or for good.
pub fn start(app: &'static App, unlinked: Option<u32>) -> Progress {
    let mut progress = app.packing.lock();
    if progress.running {
        return progress.clone();
    }
    *progress = Progress { running: true, ..Progress::default() };
    app.hub.lock().emit(&*progress);
    host::task::spawn_blocking(move || {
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
    let is_wanted = || Ok::<_, Error>(unlinked.is_some() || app.read(|view| takes_unlinked(view))?);
    if is_wanted()? {
        let mut quiet = plan(app, &TranscriptPolicy::default())?.unlinked;
        quiet.retain(|_, files| is_idle(files, unlinked.unwrap_or(QUIET)));
        let many = quiet.len();
        for (index, ((_, session), files)) in quiet.into_iter().enumerate() {
            if !is_wanted()? {
                break;
            }
            step(app, many - index, || put_away_unlinked(app, &session, &files));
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
            step(app, old.len() - index, || {
                // Its words may be with the Boite before this one still. They are not worth fetching to be erased.
                if one.deleted.is_some() && !is_due(one.deleted, policy.deleted_erase_days) {
                    import::complete(app, one.thread.id)?;
                }
                put_away(app, one)
            });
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

fn put_away(app: &'static App, old: &Old) -> Result<Freed> {
    let Old { thread, deleted, sessions } = old;
    let folder = packed(app).join(thread.id.to_string());
    let (mut contents, mut packed) = (Contents::of(&folder), 0);
    for (session, files) in sessions {
        packed += pack_all(&folder, session, files, &mut contents)?;
    }
    if deleted.is_some() {
        packed += pack_journal(app, thread.id, &folder)?;
        contents.add(&folder, format!("journal{RECORDS}"))?;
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
fn leave(tx: &mut Tx, Old { thread, deleted, sessions }: &Old) -> Result<bool> {
    if deleted.is_some() {
        let is_there = tx.one::<i64>("SELECT 1 FROM trash WHERE id = ?1", [thread.id])?.is_some();
        if is_there {
            threads::forget(tx, thread.id)?;
        }
        return Ok(is_there);
    }
    let now = tx.find::<Thread>(thread.id)?;
    let same = |now: &Thread| (now.updated_at, &now.session_id) == (thread.updated_at, &thread.session_id);
    let is_same = now.is_some_and(|now| same(&now) && is_at_rest(tx.app, &now));
    // The one it goes on from may be of another too, and then only those before it are packed.
    if is_same && sessions.iter().any(|(session, _)| thread.session_id.as_ref() == Some(session)) {
        turns::lose_session(tx, thread.id)?;
    }
    Ok(is_same)
}

fn put_away_unlinked(app: &'static App, session: &str, files: &[Seen]) -> Result<Freed> {
    put_away_unless(&packed(app), session, files, || is_used(app, session, files))
}

/// Does nothing for one that is in use, or that somebody takes up while it is packed: another look finds it at rest.
fn put_away_unless(
    packed: &Path,
    session: &str,
    files: &[Seen],
    mut is_used: impl FnMut() -> Result<bool>,
) -> Result<Freed> {
    if is_used()? {
        return Ok((0, 0, 0));
    }
    // A program that had it open all along may write the rest of it to a new file, which is no reason to lose the start.
    let names = iter::once(format!("session-{session}")).chain((2..).map(|nth| format!("session-{session}-{nth}")));
    let folder = names.map(|name| packed.join(name)).find(|folder| !folder.join(ABOUT).exists());
    let folder = folder.expect("there is always another name");
    let freed: Result<Option<Freed>> = (|| {
        let mut contents = Contents::of(&folder);
        let bytes = pack_all(&folder, session, files, &mut contents);
        if is_used()? {
            return Ok(None);
        }
        let bytes = bytes?;
        contents.save(&folder, About { title: session.into(), packed_at: Time::now(), ..About::default() })?;
        Ok(Some((1, 0, remove(files)?.saturating_sub(bytes))))
    })();
    // Without this, what stays whole where it was would be here too.
    if !matches!(freed, Ok(Some(_))) && files.iter().all(|file| file.path.exists()) && folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    freed.map(Option::unwrap_or_default)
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

/// What was said in a conversation that leaves the journal, a line for each turn and message, and the files in it.
fn pack_journal(app: &'static App, thread: ThreadId, folder: &Path) -> Result<u64> {
    let (lines, files) = app.read(|view| {
        let turns = view
            .all("SELECT data FROM turns WHERE thread = ?1 ORDER BY queued", [thread], |row| row.get::<_, String>(0))?;
        let mut lines: Vec<_> = turns.iter().map(|turn| format!(r#"{{"k":"turn","turn":{turn}}}"#)).collect();
        let said = "SELECT seq, data FROM messages WHERE thread = ?1 ORDER BY seq";
        for (seq, head) in view.all(said, [thread], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))? {
            let parts = serde_json::to_string(&messages::parts(view, seq)?)?;
            lines.push(format!(r#"{{"k":"message","message":{head},"parts":{parts}}}"#));
        }
        let held = attachments::all_held(view, "message IN (SELECT seq FROM messages WHERE thread = ?1)", [thread])?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process};

    #[test]
    fn one_that_is_written_to_while_it_is_packed_stays_whole() {
        let folder = env::temp_dir().join(format!("boite-used-{}", process::id()));
        let (packed, file) = (folder.join("packed"), folder.join("one.jsonl"));
        fs::create_dir_all(&folder).unwrap();
        fs::write(&file, "{\"first\":1}\n").unwrap();
        let seen = || vec![Seen::of(&file).unwrap()];
        // Nobody has it before the pack, and somebody writes a line right after.
        let (files, mut looks) = (seen(), 0);
        let freed = put_away_unless(&packed, "one", &files, || {
            looks += 1;
            if looks == 2 {
                fs::write(&file, "{\"first\":1}\n{\"second\":2}\n")?;
            }
            Ok(Seen::of(&file).as_ref() != files.first())
        });
        assert_eq!((freed.unwrap(), looks), ((0, 0, 0), 2));
        assert_eq!(fs::read_to_string(&file).unwrap(), "{\"first\":1}\n{\"second\":2}\n");
        assert!(!packed.join("session-one").exists(), "a pack without its last line helps nobody");
        // Its program goes on in a new file after the pack: both are kept.
        for name in ["session-one", "session-one-2"] {
            assert_eq!(put_away_unless(&packed, "one", &seen(), || Ok(false)).unwrap().0, 1);
            assert!(packed.join(name).join("one/one.jsonl.zst").exists() && !file.exists(), "{name}");
            fs::write(&file, "{\"third\":3}\n").unwrap();
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
