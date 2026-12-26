//! Where this Boite is, which says who brings the next one.

use super::{debug, phone::Phone, release::Release, sign};
use crate::{
    error::{self, log, refuse},
    providers::{Archive, Format, InstallFile, bring, names, unpack},
    web,
};
use anyhow::{Context, Result, ensure};
use api::update::Mode;
use host::task::spawn_blocking;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

/// The program in the folder of a server.
const PROGRAM: &str = "boite-core";
/// What an archive says of itself, which stays beside the program.
const ABOUT: &str = "server-release.json";
/// No archive is larger, packed or unpacked.
const LARGEST: u64 = 160 << 20;
const LARGEST_UNPACKED: u64 = 400 << 20;

pub enum Place {
    /// A folder of its own on a server, which another one takes the place of as a whole.
    Folder(Folder),
    /// Beside the Boite Server app of a phone, which has the releases.
    Phone(Phone),
    /// In an image: whoever runs it pulls the next.
    Image,
    /// The desktop app, or a person, put it there.
    Elsewhere,
}

impl Place {
    /// Where `program` is, with its data in `dir`. An error is a phone that has something wrong.
    pub fn of(program: &Path, dir: &Path) -> Result<Self> {
        if let Some(phone) = Phone::of(dir)? {
            return Ok(Self::Phone(phone));
        }
        Ok(match Folder::of(program) {
            Some(folder) => Self::Folder(folder),
            None if Path::new("/.dockerenv").exists() => Self::Image,
            None => Self::Elsewhere,
        })
    }

    pub fn mode(&self) -> Mode {
        match self {
            Self::Folder(_) => Mode::Systemd,
            Self::Phone(_) => Mode::Android,
            Self::Image => Mode::Docker,
            Self::Elsewhere => Mode::Manual,
        }
    }
}

/// The program, `boite` and `ui`, and beside them what is on its way. The desktop app says where its own parts are, and
/// updates them; only a service keeps a server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Folder(PathBuf);

#[derive(Deserialize)]
pub struct About {
    pub version: String,
    /// How it talks to the host. Agents outlive an update to one that says the same.
    pub host: Option<u32>,
}

impl About {
    pub fn read(folder: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(folder.join(ABOUT)).ok()?).ok()
    }
}

impl Folder {
    fn of(program: &Path) -> Option<Self> {
        let is_set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
        // What systemd tells a service.
        if !is_set("INVOCATION_ID") || is_set("BOITE_UI_DIR") || is_set("BOITE_CLI_DIR") {
            return None;
        }
        let folder = program.parent()?;
        // A link belongs to whoever turns it.
        let is_whole = program.ends_with(PROGRAM)
            && host::real(program).is_ok_and(|real| real == program)
            && ["boite", "ui/index.html"].iter().all(|file| folder.join(file).is_file());
        let can_go = || host::can_write(folder) && folder.parent().is_some_and(host::can_write);
        (is_whole && can_go()).then(|| Self(folder.into()))
    }

    pub fn program(&self) -> PathBuf {
        self.0.join(PROGRAM)
    }

    /// Where the next one is made, and where the one before it is until the next one stays.
    fn bench(&self) -> PathBuf {
        let name = self.0.file_name().unwrap_or_default().to_string_lossy();
        self.0.with_file_name(format!(".{name}-next"))
    }

    pub fn other(&self) -> PathBuf {
        self.bench().join("stage")
    }

    pub fn is(&self, version: &str) -> bool {
        About::read(&self.0).is_some_and(|about| about.version == version)
    }

    /// One takes the place of the other, whichever is there.
    pub fn trade(&self) -> io::Result<()> {
        host::trade(&self.0, &self.other())
    }

    /// Has a release beside this one, whole and checked. `heard` is told how much of how much there is.
    pub async fn bring(&self, release: &Release, heard: impl Fn(u64, u64)) -> error::Result<About> {
        let bench = self.bench();
        host::private_folder(&bench)?;
        let part = bench.join(format!("{}.zip", release.version));
        // What came of this one goes on. The rest is of others.
        for path in fs::read_dir(&bench)?.map(|entry| Ok(entry?.path())).collect::<io::Result<Vec<_>>>()? {
            match path {
                path if path == part || path == part.with_added_extension("json") => {}
                path if path.is_dir() => fs::remove_dir_all(path)?,
                path => fs::remove_file(path)?,
            }
        }
        let archive_bytes = web::length(&release.url).await?;
        if archive_bytes > LARGEST {
            refuse!(
                { "says": "update-large", "version": release.version },
                "Boite {} is larger than any Boite ever was, so it is not downloaded.",
                release.version
            );
        }
        let mut archive = Archive {
            version: release.version.clone(),
            arch: None,
            format: Format::Zip,
            url: release.url.clone(),
            sha256: String::new(),
            archive_bytes,
            files: vec![],
            latest: None,
        };
        bring::check_room("Boite", &archive, &part)?;
        bring::download("Boite", &archive, &part, |received| heard(received, archive_bytes)).await?;
        let (stage, signature) = (self.other(), release.signature.clone());
        spawn_blocking(move || {
            let done = signed(&part, &signature).and_then(|files| {
                archive.files = files;
                fs::create_dir(&stage)?;
                unpack(&part, archive.format, &archive.files, &stage)?;
                let about = About::read(&stage).context("the archive does not say what it is")?;
                ensure!(about.version == archive.version, "the archive is that of Boite {}", about.version);
                Ok(about)
            });
            // Whatever is wrong with it now stays wrong.
            bring::drop_part(&part)?;
            Ok(done?)
        })
        .await?
    }

    /// This one stays, so what it came from goes.
    pub fn clear(&self) {
        remove(&self.bench());
    }

    /// The Boite of before this program made a copy of all the data for each update.
    pub fn drop_copies(&self) {
        let folder = self.0.clone();
        spawn_blocking(move || {
            let Some(beside) = folder.parent().and_then(|parent| fs::read_dir(parent).ok()) else { return };
            for path in beside.flatten().map(|entry| entry.path()) {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let Some(id) = name.strip_prefix(".boite-backup-") else { continue };
                // Until it is done with that update, it goes back to this when it does not like what it sees.
                let work = path.with_file_name(format!(".boite-update-{id}"));
                if work.exists() && !work.join("finished").exists() {
                    continue;
                }
                let said = fs::read(path.join("backup.json")).ok();
                let said = said.and_then(|text| serde_json::from_slice::<Value>(&text).ok()).unwrap_or_default();
                if said["installation"].as_str().is_some_and(|of| Path::new(of) == folder) {
                    remove(&path);
                }
            }
        });
    }
}

fn remove(folder: &Path) {
    if folder.exists()
        && let Err(error) = fs::remove_dir_all(folder)
    {
        log!("{} stays for now: {error}", folder.display());
    }
}

/// The files of an archive that Boite signed, if they are those of a server.
fn signed(archive: &Path, signature: &str) -> Result<Vec<InstallFile>> {
    sign::check(archive, signature, &debug("BOITE_UPDATE_KEY").map_or_else(sign::key, Ok)?)?;
    let files = names(archive)?;
    for InstallFile { path, .. } in &files {
        let is_known = [PROGRAM, "boite", ABOUT].contains(&path.as_str()) || path.starts_with("ui/");
        let is_safe = !path.contains('\\') && path.split('/').all(|part| !["", ".", ".."].contains(&part));
        ensure!(is_known && is_safe, "the archive has {path}, which is no part of a server");
    }
    let has = |name: &str| files.iter().any(|file| file.path == name && file.bytes > 0);
    ensure!([PROGRAM, "boite", ABOUT, "ui/index.html"].into_iter().all(has), "the archive is not a whole server");
    ensure!(files.iter().map(|file| file.bytes).sum::<u64>() <= LARGEST_UNPACKED, "the archive holds too much");
    Ok(files)
}
