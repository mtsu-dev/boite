//! What it takes to bring a release from its publisher: room for it, the download, and the checks. `name` is what the
//! log and a refusal call it.

pub use super::shelf::drop_part;
use super::{super::file::Install, Shelf, shelf, unpack};
use crate::{
    error::{Error, Result, log, refuse},
    token,
    web::{self, Heard},
};
use host::task::spawn_blocking;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::Path,
    time::{Duration, Instant},
};
use tokio::time::sleep;

/// How long a server may say nothing.
const SILENCE: Duration = Duration::from_secs(30);
/// How many seconds to wait before each new try of a download that broke. One that got further starts over with them.
const AGAIN: [u64; 5] = [1, 2, 4, 8, 16];
/// How often the clients hear how far a download is, at most.
const PACE: Duration = Duration::from_millis(250);
/// What has to be left of a disk once the release is on it.
const MARGIN: u64 = 256 << 20;

/// As a person reads a size, in the megabytes that the settings count in too.
fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes + 500_000) / 1_000_000)
}

/// Refuses what the disk cannot hold. `part` is where it is downloaded to, and may have some of it already.
pub fn check_room(name: &str, install: &Install, part: &Path) -> Result<()> {
    let there = shelf::came(part, install)?;
    // A program that is no archive is not there twice.
    let unpacked = if install.is_program() { 0 } else { install.files.iter().map(|file| file.bytes).sum() };
    let needed = install.archive_bytes.saturating_sub(there) + unpacked + MARGIN;
    match part.parent().and_then(host::room) {
        Some((free, _)) if free < needed => refuse!(
            { "providerId": name, "neededBytes": needed, "freeBytes": free },
            "not enough free space for {name}: {} needed, {} free",
            megabytes(needed),
            megabytes(free)
        ),
        _ => Ok(()),
    }
}

/// `heard` is told now and then how far it is. What came stays in `part` for the next try, unless that is hopeless.
pub async fn download(name: &str, install: &Install, part: &Path, heard: impl Fn(u64)) -> Result<()> {
    let whole = install.archive_bytes;
    let mut far = shelf::came(part, install)?;
    let (mut told, mut waits, mut same) = (None::<Instant>, AGAIN.iter(), shelf::same(part, install));
    if far > 0 {
        log!(Info, "resuming the download of {name} at {} of {}", megabytes(far), megabytes(whole));
    }
    heard(far);
    loop {
        let (before, known) = (far, same.clone());
        let step = |said: Heard| match said {
            Heard::Begins(named) => {
                same = named.map(String::from);
                shelf::note(part, install, named);
            }
            Heard::Has(received) => {
                far = received;
                if told.is_none_or(|told| told.elapsed() >= PACE) {
                    told = Some(Instant::now());
                    heard(received);
                }
            }
        };
        let error = match web::download(&install.url, part, whole, SILENCE, known.as_deref(), step).await {
            Ok(()) => return Ok(()),
            Err(Error::Internal(error)) => error,
            Err(refused) => {
                drop_part(part)?;
                return Err(refused);
            }
        };
        let at = format!("{} of {}", megabytes(far), megabytes(whole));
        if is_full(&error) {
            refuse!("the disk is full at {at} of {name}; make some room, then install again to resume");
        }
        if far > before {
            waits = AGAIN.iter();
        }
        let Some(wait) = waits.next() else {
            let tries = AGAIN.len();
            log!("downloading {name}: {error:#} at {at}, given up");
            refuse!("{error} at {at} of {name}, and {tries} retries did not get past it; install again to resume");
        };
        log!("downloading {name}: {error:#} at {at}, retrying in {wait} s");
        sleep(Duration::from_secs(*wait)).await;
    }
}

fn is_full(error: &anyhow::Error) -> bool {
    error.downcast_ref::<io::Error>().is_some_and(|error| error.kind() == ErrorKind::StorageFull)
}

/// Refuses what is not the very file that was announced.
pub async fn check(install: &Install, part: &Path) -> Result<()> {
    let (file, announced) = (part.to_path_buf(), install.sha256.to_lowercase());
    let found = spawn_blocking(move || digest(&file)).await??;
    if found != announced {
        drop_part(part)?;
        refuse!("{} hashes to {found}, the descriptor expected {announced}", install.url);
    }
    Ok(())
}

/// Makes a release of what was checked. It has its name on the shelf once it is whole.
pub async fn shelve(shelf: Shelf, install: Install, part: &Path) -> Result<()> {
    let part = part.to_path_buf();
    spawn_blocking(move || {
        let (folder, bench) = (shelf.folder(&install.version), shelf.bench()?);
        let done = unpack(&part, install.format, &install.files, &bench);
        // What cannot be unpacked now never will be.
        drop_part(&part)?;
        if let Err(error) = done {
            shelf::remove(&bench)?;
            return Err(Error::Refused(format!("{error:#}")));
        }
        // What is there is of a release that did not get so far.
        shelf::remove(&folder)?;
        Ok(fs::rename(bench, folder)?)
    })
    .await?
}

fn digest(file: &Path) -> io::Result<String> {
    let (mut file, mut hash, mut block) = (File::open(file)?, Sha256::new(), vec![0; 1 << 20]);
    loop {
        match file.read(&mut block)? {
            0 => return Ok(token::hex(hash.finalize())),
            read => hash.update(&block[..read]),
        }
    }
}
