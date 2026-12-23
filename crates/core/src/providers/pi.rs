//! The files of pi. Boite says what its conversations are called and in which folder each is written, so it also finds
//! where to go on from, and can copy one up to there.

use super::{Provider, models};
use crate::{
    App,
    disk::write_private,
    error::Result,
    files::modified,
    settings::{compaction, limit, settings},
    store::Db,
    token,
};
use agents::{
    Compaction, Env, Session,
    pi::{file, models::vendor},
};
use api::{Time, accounts::Account, settings::CompactionPolicy, threads::Thread};
use serde_json::json;
use std::{
    env, fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const CONVERSATIONS: &str = "pi-sessions";
const ADDITIONS: &str = "pi-extensions";
/// What pi reads of its models only as it starts.
const MODELS: &str = "models.json";

/// What a conversation of pi starts with, besides what each agent does.
pub fn complete(app: &App, db: &Db, thread: &Thread, account: &Account, session: &mut Session) -> Result<()> {
    let folder = account.isolation_dir.as_ref().map_or_else(|| app.dir.clone(), PathBuf::from);
    let kept = folder.join(CONVERSATIONS).join(thread.id.to_string());
    if !session.private {
        fs::create_dir_all(&kept)?;
    }
    session.kept = Some(kept.to_string_lossy().into_owned());
    session.additions = app.dir.join(ADDITIONS).to_string_lossy().into_owned();
    session.name = session.resume.is_none().then(|| agents::uuid('4'));
    session.compaction = background(compaction(&settings(db)?, thread));
    Ok(())
}

/// Who serves the model, as far as the list of its account tells, and which of its own files pi is to have read.
pub fn know(db: &Db, provider: &Provider, account: &Account, session: &mut Session, own: &Env) -> Result<()> {
    let models = agent_folder(own, Path::new(&session.cwd)).join(MODELS);
    session.edition = fs::read(&models).ok().map(token::hash);
    let Some(kept) = models::kept(db, account.id)? else { return Ok(()) };
    if !changed(own, &session.cwd, kept.probed_at) {
        let listed = models::offered(db, provider, account.id)?.unwrap_or_default();
        let model = listed.iter().find(|model| Some(&model.id) == session.model.as_ref());
        session.vendor = model.and_then(vendor).map(String::from);
    }
    Ok(())
}

/// Whether pi may have another list of models in a folder than the one it told `then`.
pub fn changed(own: &Env, cwd: &str, then: Time) -> bool {
    let is_of_the_folder = agent_folder(own, Path::new("")).is_relative();
    let models = agent_folder(own, Path::new(cwd)).join(MODELS);
    is_of_the_folder || fs::metadata(models).is_ok_and(|about| modified(&about) > then)
}

/// Where pi has the settings of an account.
fn agent_folder(own: &Env, cwd: &Path) -> PathBuf {
    const VARIABLE: &str = "PI_CODING_AGENT_DIR";
    let home = env::home_dir().unwrap_or_default();
    let set = own.iter().rev().find(|(name, _)| name == VARIABLE).map(|(_, value)| value.clone());
    let set = set.unwrap_or_else(|| env::var(VARIABLE).ok()).filter(|folder| !folder.is_empty());
    match set.as_deref() {
        None => home.join(".pi").join("agent"),
        Some("~") => home,
        Some(folder) => folder.strip_prefix("~/").map_or_else(|| cwd.join(folder), |rest| home.join(rest)),
    }
}

/// The rules for a conversation that is full, where a summary is to be made beside the work.
fn background(rules: CompactionPolicy) -> Option<Compaction> {
    let tokens = Some(limit(&rules)?);
    rules.background_compaction.then_some(Compaction { tokens, background: true, ..Compaction::default() })
}

/// Has the conversation go on from the entry it goes back to: in a file of its own, for pi only goes on from the last.
/// `None` when that entry is not to be found.
pub fn branch(session: &Session) -> Result<Option<String>> {
    let (Some(id), Some(entry), Some(kept)) = (&session.resume, &session.resume_at, &session.kept) else {
        return Ok(None);
    };
    let kept = Path::new(kept);
    // It can be that of another conversation, which this one continues.
    let Some(from) = kept.parent().and_then(|all| find(all, id)) else { return Ok(None) };
    let (new, now) = (agents::uuid('4'), Time::now().precise().replace(' ', "T"));
    // As pi writes it, which looks for a conversation by the folder too.
    let cwd = host::real(&session.cwd).unwrap_or_else(|_| session.cwd.clone().into());
    let about = json!({ "id": new, "timestamp": now, "cwd": cwd, "parentSession": from });
    let Some(copy) = file::copy(&fs::read_to_string(&from)?, id, entry, about) else { return Ok(None) };
    fs::create_dir_all(kept)?;
    let name = now.replace([':', '.'], "-") + &file::ending(&new);
    write_private(&kept.join(name), copy.as_bytes())?;
    Ok(Some(new))
}

/// Whether the conversation it goes on with is in the folder where pi looks for it.
pub fn is_there(session: &Session) -> bool {
    let kept = session.kept.as_deref().map(Path::new);
    let found = kept.and_then(|kept| find(kept.parent()?, session.resume.as_ref()?));
    found.is_some_and(|file| file.parent() == kept)
}

/// The one file of a conversation, in the folder of whichever has it.
fn find(all: &Path, id: &str) -> Option<PathBuf> {
    let ending = file::ending(id);
    let folders = fs::read_dir(all).ok()?.flatten().filter_map(|folder| fs::read_dir(folder.path()).ok());
    let mut found = folders.flat_map(|folder| folder.flatten().map(|file| file.path()));
    let is_it = |path: &PathBuf| path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(&ending));
    let first = found.find(is_it)?;
    found.find(is_it).is_none().then_some(first)
}

/// Where a conversation can go on from once a turn is over: the last entry of its file.
pub fn last_entry(session: &Session, id: Option<&str>, path: &str) -> Option<String> {
    let path = Path::new(path);
    let is_its_own = path.parent() == session.kept.as_deref().map(Path::new)
        && path.file_name()?.to_string_lossy().ends_with(&file::ending(id?));
    file::entry(&last_line(path).filter(|_| is_its_own)?)
}

/// The last line of a file that ends with one.
fn last_line(path: &Path) -> Option<String> {
    const STEP: u64 = 64 << 10;
    let mut file = fs::File::open(path).ok()?;
    let mut start = file.metadata().ok()?.len();
    let mut end = vec![];
    while start > 0 {
        let step = STEP.min(start);
        start -= step;
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut piece = vec![];
        file.by_ref().take(step).read_to_end(&mut piece).ok()?;
        end.splice(0..0, piece);
        let text = end.strip_suffix(b"\n")?;
        if let Some(at) = text.iter().rposition(|byte| *byte == b'\n') {
            return String::from_utf8(text[at + 1..].to_vec()).ok();
        }
    }
    String::from_utf8(end.strip_suffix(b"\n")?.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_no_longer_that_of_a_file_that_changed() {
        let folder = env::temp_dir().join(format!("boite-pi-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let own = |at: &str| vec![("PI_CODING_AGENT_DIR".to_string(), Some(at.to_string()))];
        let at = |then: i64| changed(&own(folder.to_str().unwrap()), "/", Time(then));
        assert!(!at(0), "it has no file");
        fs::write(folder.join(MODELS), "{}").unwrap();
        assert_eq!((at(0), at(i64::MAX)), (true, false));
        assert!(changed(&own("here"), "/", Time(i64::MAX)), "each folder has its own");
        fs::remove_dir_all(&folder).unwrap();
    }
}
