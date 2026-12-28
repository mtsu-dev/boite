//! Where the package of the next Boite waits: a folder with what it is, the bytes that came, and the whole once its
//! signature was checked. A download that was cut goes on from there.

use super::{
    Source, Why, channel,
    release::Offer,
    seal,
    web::{Rest, Web, stopped},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
use web_time::{Duration, Instant};

const ABOUT: &str = "offer.json";
const PART: &str = "part";
/// The version that an installer was started for.
const STARTED: &str = "started.json";
const MOST: u64 = 512 << 20;
/// How often a download says how far it is.
const TELLS: Duration = Duration::from_millis(150);

#[derive(Clone, Serialize, Deserialize)]
struct About {
    offer: Offer,
    /// What the server called it.
    name: Option<String>,
}

pub struct Shelf(PathBuf);

impl Shelf {
    pub fn of(folder: &Path) -> Self {
        Self(folder.join("app-update"))
    }

    pub fn package(&self, source: &Source) -> PathBuf {
        self.0.join(source.package.file())
    }

    fn about(&self) -> Option<About> {
        serde_json::from_slice(&fs::read(self.0.join(ABOUT)).ok()?).ok()
    }

    /// How many bytes the package of this offer has, when all of it is here and signed.
    pub fn has(&self, source: &Source, offer: &Offer) -> Option<u64> {
        let package = self.package(source);
        self.about().filter(|about| about.offer == *offer)?;
        seal::check(&package, offer, &source.version, &source.key).ok()?;
        Some(package.metadata().ok()?.len())
    }

    /// What was brought before this start, when it is still newer. What is not is thrown away. Also why the installer
    /// that ran since did not do its work, which is said once.
    pub fn find(&self, source: &Source) -> (Option<(Offer, u64)>, Option<Why>) {
        let started: Option<String> =
            fs::read(self.0.join(STARTED)).ok().and_then(|text| serde_json::from_slice(&text).ok());
        let _ = fs::remove_file(self.0.join(STARTED));
        let is_ours = |offer: &Offer| offer.version == source.version;
        let about = self.about().filter(|about| !is_ours(&about.offer));
        if about.is_none() {
            self.clear();
        }
        let ready = about.and_then(|About { offer, .. }| Some((self.has(source, &offer)?, offer)));
        let ready = ready.map(|(size, offer)| (offer, size));
        (ready, started.filter(|version| *version != source.version).map(Why::Unfinished))
    }

    pub fn starts(&self, offer: &Offer) -> Result<(), Why> {
        Ok(channel::write(&self.0, STARTED, &offer.version)?)
    }

    /// It did not start after all, and says so itself.
    pub fn stays(&self) {
        let _ = fs::remove_file(self.0.join(STARTED));
    }

    pub fn clear(&self) {
        let _ = fs::remove_dir_all(&self.0);
    }

    /// Brings the package and checks who made it. `says` hears how much is here, of how much. Gives what it weighs.
    pub fn bring(&self, source: &Source, offer: &Offer, says: &dyn Fn(u64, Option<u64>)) -> Result<u64, Why> {
        if let Some(size) = self.has(source, offer) {
            return Ok(size);
        }
        let before = self.about().filter(|about| about.offer == *offer);
        if before.is_none() {
            self.clear();
        }
        fs::create_dir_all(&self.0)?;
        let part = self.0.join(PART);
        let name = before.and_then(|about| about.name);
        let have = if name.is_some() { part.metadata().map_or(0, |about| about.len()) } else { 0 };
        let Rest { mut body, at, total, name } = Web::new(source).package(&offer.address, have, name.as_deref())?;
        if total.is_some_and(|total| total > MOST) {
            return Err(Why::Odd("its package is too large".into()));
        }
        channel::write(&self.0, ABOUT, &About { offer: offer.clone(), name })?;
        // Windows lets nobody cut a file that was opened to be added to.
        let mut file = File::options().create(true).write(true).truncate(false).open(&part)?;
        file.set_len(at)?;
        file.seek(SeekFrom::Start(at))?;
        let (mut here, mut told, mut piece) = (at, Instant::now(), vec![0; 128 << 10]);
        says(here, total);
        loop {
            let size = body.read(&mut piece).map_err(|error| stopped(&error))?;
            if size == 0 {
                break;
            }
            file.write_all(&piece[..size])?;
            here += size as u64;
            if here > MOST {
                self.clear();
                return Err(Why::Odd("its package is too large".into()));
            }
            if told.elapsed() > TELLS {
                told = Instant::now();
                says(here, total);
            }
        }
        if total.is_some_and(|total| here < total) {
            return Err(Why::Cut);
        }
        says(here, total);
        file.sync_all()?;
        #[cfg_attr(target_arch = "wasm32", expect(clippy::drop_non_drop, reason = "a page has no file there"))]
        drop(file);
        if let Err(why) = seal::check(&part, offer, &source.version, &source.key) {
            // The rest of it would not make it right.
            self.clear();
            return Err(why);
        }
        fs::rename(part, self.package(source))?;
        Ok(here)
    }
}
