//! One Boite takes the place of another.
//!
//! The old core writes down which release follows, and ends. Its process becomes `boite-core change`, which puts the
//! new folder where the old one was, has the new program show that it runs here and reads the journal, and becomes the
//! new core: whoever looks after the process sees one that never ended.
//!
//! The new one takes the note away once nothing can stop it any more. Until then it gave the host no order and [the
//! journal](crate::store::take_back) can be what it was. If it fails before that, or hangs, or comes back to find the
//! note as it left it, the process becomes the old program again, which puts everything back and says why.

use super::{
    VERSION, debug_time,
    place::Folder,
    release::{JOURNAL, Release},
};
use crate::{
    disk::write_lasting,
    error::{Error, log},
    store::{self, Store},
};
use anyhow::{Context, Result, anyhow, bail};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

/// How long the new one has for each half of its start. A journal of many years takes a while to change.
const PATIENCE: Duration = Duration::from_secs(60);
const PATIENCE_TO_CHANGE: Duration = Duration::from_secs(20 * 60);

/// Held by whoever goes back, and by the core that stays while it takes the note away: only one of the two happens.
static DECIDING: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize)]
pub struct Note {
    pub release: Release,
    folder: Folder,
    /// It started once.
    #[serde(default)]
    is_tried: bool,
    /// Why it did not stay.
    pub failed: Option<String>,
}

impl Note {
    pub fn new(release: Release, folder: Folder) -> Self {
        Self { release, folder, is_tried: false, failed: None }
    }

    fn path(dir: &Path) -> PathBuf {
        dir.join("update.json")
    }

    pub fn read(dir: &Path) -> Result<Option<Self>> {
        match fs::read(Self::path(dir)) {
            Ok(text) => Ok(Some(serde_json::from_slice(&text)?)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn write(&self, dir: &Path) -> Result<()> {
        Ok(write_lasting(&Self::path(dir), &serde_json::to_vec(self)?)?)
    }

    /// Nothing leads back from here on.
    pub fn take(dir: &Path) -> Result<()> {
        let _deciding = DECIDING.lock();
        if Self::path(dir).exists() { Ok(fs::remove_file(Self::path(dir))?) } else { Ok(()) }
    }

    /// Whether this program is the new one, and may still have to give the place back.
    fn is_ours(&self) -> bool {
        self.release.version == *VERSION
    }

    fn patience(&self) -> Duration {
        let usual = if self.release.journal > JOURNAL { PATIENCE_TO_CHANGE } else { PATIENCE };
        debug_time("BOITE_UPDATE_PATIENCE", usual)
    }

    /// Becomes the old program again. Comes back only with why it cannot.
    fn go_back(self, dir: &Path, args: &[&str], why: String) -> anyhow::Error {
        let old = self.folder.other().join("boite-core");
        let written = Self { failed: Some(why), ..self }.write(dir);
        written.err().unwrap_or_else(|| host::turn_into(Command::new(old).arg("change").args(args)).into())
    }
}

/// What a core does first: one that is new here goes on once, and not for longer than it may take.
pub fn begin(dir: &Path, args: &[&str]) -> Result<()> {
    let Some(note) = read(dir).filter(Note::is_ours) else { return Ok(()) };
    if let Some(why) = note.failed.clone() {
        // It was cut off on its way back.
        return Err(note.go_back(dir, args, why));
    }
    if note.is_tried {
        return Err(note.go_back(dir, args, "it ended before it was ready".into()));
    }
    let patience = note.patience();
    Note { is_tried: true, ..note }.write(dir)?;
    let (dir, args) = (dir.to_path_buf(), args.iter().map(ToString::to_string).collect::<Vec<_>>());
    thread::Builder::new().name("patience".into()).spawn(move || {
        thread::sleep(patience);
        let _deciding = DECIDING.lock();
        if let Some(note) = read(&dir).filter(Note::is_ours) {
            let args: Vec<_> = args.iter().map(String::as_str).collect();
            log!("{:#}", note.go_back(&dir, &args, late(patience)));
        }
    })?;
    Ok(())
}

/// The core could not start for this `error`. Comes back with it when nothing leads back.
pub fn give_up(dir: &Path, args: &[&str], error: anyhow::Error) -> anyhow::Error {
    let _deciding = DECIDING.lock();
    match read(dir).filter(Note::is_ours) {
        Some(note) => note.go_back(dir, args, format!("{error:#}")),
        None => error,
    }
}

fn read(dir: &Path) -> Option<Note> {
    let note = Note::read(dir);
    note.unwrap_or_else(|error| {
        log!("the note of an update: {error:#}");
        None
    })
}

/// The new program shows that it runs on this machine and reads this journal, which it may change to do so.
pub fn try_out(dir: &Path) -> Result<()> {
    Store::open(&dir.join("boite.db")).map(drop).map_err(Error::into_anyhow)
}

fn late(patience: Duration) -> String {
    format!("it did not answer within {} s", patience.as_secs_f32())
}

/// Goes on as the release of the note, or as the program it came from again. Comes back only when it can be neither.
/// `args` are those of the core.
pub async fn run(dir: &Path, args: &[&str]) -> Result<()> {
    let mut note = Note::read(dir)?.context("no other Boite is to follow this one")?;
    let program = note.folder.program();
    let become_it = || anyhow!(host::turn_into(Command::new(&program).args(args)));
    if note.failed.is_none() {
        let error = match enter(&note, dir).await {
            Ok(()) => become_it(),
            Err(error) => error,
        };
        note.failed = Some(format!("{error:#}"));
    }
    // First what this one can read. Cut off after it, the new one is still there and begins again, or goes back. The
    // other way round, this one would be there with a journal that it refuses.
    store::take_back(&dir.join("boite.db")).map_err(Error::into_anyhow)?;
    if note.folder.is(&note.release.version) {
        note.folder.trade()?;
    }
    note.write(dir)?;
    Err(become_it())
}

async fn enter(note: &Note, dir: &Path) -> Result<()> {
    note.folder.trade()?;
    let mut trial = tokio::process::Command::new(note.folder.program());
    trial.arg("try").arg(dir);
    let patience = note.patience();
    let ended = host::capture(trial, &[], patience, 4096, || {}).await?;
    match ended.status {
        Some(status) if status.success() => Ok(()),
        Some(status) => match String::from_utf8_lossy(&ended.stderr).trim() {
            "" => bail!("it ended at once ({status})"),
            said => bail!("it ended at once ({status}): {}", said.trim_end_matches('.')),
        },
        None => bail!("{}", late(patience)),
    }
}
