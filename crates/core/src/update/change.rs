//! One Boite takes the place of another.
//!
//! The old core writes down which release follows, and ends. Its process becomes `boite change`, which turns the link,
//! starts the new core and waits for it. The new one takes that note away once nothing can stop it any more: until
//! then it gave the host no order and [the journal](crate::store::take_back) can be what it was. If that never comes,
//! the link turns back, and the old one starts again with the reason in the note.

use super::{Place, debug, release::Release};
use crate::{disk::write_whole, store};
use anyhow::{Context, Error, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    time::timeout,
};

/// How long the new one has. A journal of many years takes a while to change.
const PATIENCE: Duration = Duration::from_secs(60);
const PATIENCE_TO_CHANGE: Duration = Duration::from_secs(20 * 60);

#[derive(Serialize, Deserialize)]
pub struct Note {
    pub release: Release,
    /// Why it did not start.
    pub failed: Option<String>,
}

impl Note {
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
        Ok(write_whole(&Self::path(dir), serde_json::to_vec(self)?)?)
    }

    /// Nothing leads back from here on.
    pub fn take(dir: &Path) -> Result<()> {
        if Self::path(dir).exists() { Ok(fs::remove_file(Self::path(dir))?) } else { Ok(()) }
    }
}

/// A core cannot start. When another one waits for it, that one hears why.
pub fn explain(dir: &Path, error: &Error) {
    if let Ok(Some(note @ Note { failed: None, .. })) = Note::read(dir) {
        let _ = Note { failed: Some(format!("{error:#}")), ..note }.write(dir);
    }
}

/// Goes on as the release of the note, or as `program` again. Comes back only when it is the first, or when neither
/// can be. `args` are those of the core.
pub async fn run(dir: &Path, program: &Path, args: &[&str]) -> Result<()> {
    let place = Place::of(program).context("this Boite was not installed by `boite install`")?;
    let note = Note::read(dir)?.context("no other Boite is to follow this one")?;
    let mut core = std::process::Command::new(place.program());
    core.arg("core").args(args);
    let Err(error) = start(&place, &note.release, Command::from(core)).await else { return Ok(()) };
    // It may have come far enough to be the one there is, and ended after that.
    if let Some(Note { release, failed }) = Note::read(dir)? {
        place.turn_to(&place.version)?;
        store::take_back(&dir.join("boite.db")).map_err(crate::error::Error::into_anyhow)?;
        Note { release, failed: Some(failed.unwrap_or(format!("{error:#}"))) }.write(dir)?;
    }
    let mut core = std::process::Command::new(place.program());
    Err(host::turn_into(core.arg("core").args(args)).into())
}

/// Starts the new core, and waits until it says it is ready. One that does not is gone afterwards.
async fn start(place: &Place, release: &Release, mut core: Command) -> Result<()> {
    place.turn_to(&release.install.version)?;
    let mut core = core.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let pid = core.id().unwrap_or_default();
    let mut said = BufReader::new(core.stdout.take().context("it has an output")?).lines();
    let usual = if release.journal.1 > store::VERSION { PATIENCE_TO_CHANGE } else { PATIENCE };
    let patience = debug("BOITE_UPDATE_PATIENCE").and_then(|ms| ms.parse().ok()).map_or(usual, Duration::from_millis);
    let ready = timeout(patience, said.next_line()).await;
    if let Ok(Ok(Some(_))) = ready {
        return Ok(host::succeeded_by(pid)?);
    }
    core.start_kill()?;
    let ended = core.wait().await?;
    match ready {
        Ok(_) => bail!("it ended at once ({ended})"),
        Err(_) => bail!("it did not answer within {} s", patience.as_secs_f32()),
    }
}
