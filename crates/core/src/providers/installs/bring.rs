//! What it takes to bring a release from its publisher: room for it, the download, and the checks. `name` is what a
//! person calls it.

use super::{super::file::Install, Shelf, unpack};
use crate::{
    error::{Error, Result, log, refuse},
    web,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::Path,
    time::{Duration, Instant},
};
use tokio::{task::spawn_blocking, time::sleep};

/// How long a server may say nothing.
const SILENCE: Duration = Duration::from_secs(30);
/// How many seconds to wait before each new try of a download that broke. One that got further starts over with them.
const AGAIN: [u64; 5] = [1, 2, 4, 8, 16];
/// How often the clients hear how far a download is, at most.
const PACE: Duration = Duration::from_millis(250);
/// What has to be left of a disk once the release is on it.
const MARGIN: u64 = 256 << 20;

/// Refuses what the disk cannot hold. `part` is where it is downloaded to, and may have some of it already.
pub fn check_room(name: &str, install: &Install, part: &Path) -> Result<()> {
    let there = fs::metadata(part).map_or(0, |part| part.len());
    let unpacked: u64 = install.files.iter().map(|file| file.bytes).sum();
    let needed = (install.archive_bytes + unpacked + MARGIN).saturating_sub(there);
    match part.parent().and_then(host::room) {
        Some(room) if room < needed => refuse!(
            "{name} needs {} MB on this disk, and {} are free. Make some room, then try again.",
            needed / 1_000_000,
            room / 1_000_000
        ),
        _ => Ok(()),
    }
}

/// `heard` is told now and then how far it is. What came stays in `part` for the next try, unless that is hopeless.
pub async fn download(name: &str, install: &Install, part: &Path, heard: impl Fn(u64)) -> Result<()> {
    let whole = install.archive_bytes;
    let (mut far, mut told, mut waits) = (0, None::<Instant>, AGAIN.iter());
    loop {
        let before = far;
        let step = |received| {
            far = received;
            if told.is_none_or(|told| told.elapsed() >= PACE) {
                told = Some(Instant::now());
                heard(received);
            }
        };
        let error = match web::download(&install.url, part, whole, SILENCE, step).await {
            Ok(()) => return Ok(()),
            Err(Error::Internal(error)) if is_full(&error) => refuse!(
                "This disk is full, with {} of the {} MB of {name}. Make some room, then try again to go on from there.",
                far / 1_000_000,
                whole / 1_000_000
            ),
            Err(Error::Internal(error)) => error,
            Err(refused) => {
                fs::remove_file(part)?;
                let why = refused.problem().message;
                refuse!("{name} {} cannot be downloaded: {why}. Install it yourself, or try later.", install.version)
            }
        };
        if far > before {
            waits = AGAIN.iter();
        }
        log!("{name}: {error:#}, after {far} of {whole} bytes");
        match waits.next() {
            Some(wait) => sleep(Duration::from_secs(*wait)).await,
            None => refuse!(
                "The download of {name} stopped at {} of {} MB: {error:#}. Check the connection, then try again to go \
                 on from there.",
                far / 1_000_000,
                whole / 1_000_000
            ),
        }
    }
}

fn is_full(error: &anyhow::Error) -> bool {
    error.downcast_ref::<io::Error>().is_some_and(|error| error.kind() == ErrorKind::StorageFull)
}

/// Refuses what is not the very file that was announced.
pub async fn check(name: &str, install: &Install, part: &Path) -> Result<()> {
    let file = part.to_path_buf();
    if spawn_blocking(move || digest(&file)).await?? != install.sha256.to_lowercase() {
        fs::remove_file(part)?;
        refuse!(
            "What was downloaded is not {name} {}: its digest is another one. Try again to download it once more.",
            install.version
        );
    }
    Ok(())
}

/// Makes a release of what was checked. It has its name on the shelf once it is whole.
pub async fn shelve(shelf: Shelf, install: Install, part: &Path) -> Result<()> {
    let part = part.to_path_buf();
    spawn_blocking(move || {
        let bench = shelf.bench()?;
        let done = unpack::unpack(&part, install.format, &install.files, &bench);
        // What cannot be unpacked now never will be.
        if part.exists() {
            fs::remove_file(part)?;
        }
        if done.is_err() {
            fs::remove_dir_all(&bench)?;
        }
        Ok(fs::rename(bench, done.map(|()| shelf.folder(&install.version))?)?)
    })
    .await?
}

fn digest(file: &Path) -> io::Result<String> {
    let (mut file, mut hash, mut block) = (File::open(file)?, Sha256::new(), vec![0; 1 << 20]);
    loop {
        match file.read(&mut block)? {
            0 => return Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()),
            read => hash.update(&block[..read]),
        }
    }
}
