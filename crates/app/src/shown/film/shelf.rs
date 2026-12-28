//! The films that came, in files of the window: what decodes them reads a file. They go once they are old or too many.
//! `browser/shelf.rs` leaves them where they are.

use crate::shown::{Source, Which, saved::fill};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Once,
    time::{Duration, SystemTime},
};

/// The most they weigh together.
const HEAVIEST: u64 = 512 << 20;
/// What a window before this one left goes after so long.
const OLD: Duration = Duration::from_secs(24 * 3600);

/// The folder of the films of the window whose data folder this is.
pub fn folder(data: &Path) -> PathBuf {
    static CLEAN: Once = Once::new();
    let folder = data.join("films");
    CLEAN.call_once(|| clear(&folder, SystemTime::now().checked_sub(OLD)));
    folder
}

fn path(folder: &Path, (message, part): Which, kind: &str) -> PathBuf {
    // Some systems know what is in a file by its ending.
    let ending = match kind {
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "video/x-msvideo" => "avi",
        "video/mpeg" => "mpg",
        "video/ogg" => "ogv",
        _ => "mp4",
    };
    folder.join(format!("{message}-{part}.{ending}"))
}

/// The one that came before.
pub fn there(folder: &Path, of: Which, kind: &str) -> Option<PathBuf> {
    Some(path(folder, of, kind)).filter(|path| path.is_file())
}

/// Their conversation is left: what came is read again from its file.
pub const fn leave() {}

/// Has one of the core there.
pub async fn brought(
    folder: &Path,
    of: (Which, &str),
    (core, source): (&str, &Source),
    told: &dyn Fn(u64),
) -> io::Result<PathBuf> {
    put(folder, of, |file| fill(core, source, file, told))
}

/// Puts one there. It has its name once all of it came.
fn put(
    folder: &Path,
    (of, kind): (Which, &str),
    fill: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let path = path(folder, of, kind);
    let part = path.with_extension("part");
    let filled = fs::File::create(&part).and_then(|mut file| fill(&mut file));
    filled.and_then(|()| fs::rename(&part, &path)).inspect_err(|_| drop(fs::remove_file(&part)))?;
    bound(folder, &path, HEAVIEST);
    Ok(path)
}

/// Lets the oldest go until the others weigh no more than this. The one that just came stays.
fn bound(folder: &Path, last: &Path, most: u64) {
    let mut all = all(folder);
    all.sort_by_key(|(since, ..)| std::cmp::Reverse(*since));
    let mut weight = all.iter().find(|(.., path)| path == last).map_or(0, |(_, bytes, _)| *bytes);
    for (_, bytes, path) in all.iter().filter(|(.., path)| path != last) {
        weight += bytes;
        if weight > most {
            // One that is being read stays on some systems, until the next time.
            let _ = fs::remove_file(path);
        }
    }
}

/// Lets go of those from before then, or of all.
pub fn clear(folder: &Path, before: Option<SystemTime>) {
    for (since, _, path) in all(folder) {
        if before.is_none_or(|before| since < before) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Since when each is there, its weight and its path.
fn all(folder: &Path) -> Vec<(SystemTime, u64, PathBuf)> {
    let one = |one: fs::DirEntry| {
        let about = one.metadata().ok().filter(fs::Metadata::is_file)?;
        Some((about.modified().ok()?, about.len(), one.path()))
    };
    fs::read_dir(folder).into_iter().flatten().filter_map(|entry| one(entry.ok()?)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn the_films_that_came_stay_within_their_room() {
        let folder = std::env::temp_dir().join(format!("boite-app-films-{}", std::process::id()));
        let message = api::MessageId::new();
        let of = |part| ((message, part), "video/mp4");
        let mut paths = Vec::new();
        for part in 0..3 {
            let path = put(&folder, of(part), |file| file.write_all(&[0; 100])).unwrap();
            let since = SystemTime::now() - Duration::from_secs(60 * (3 - part as u64));
            fs::File::options().append(true).open(&path).unwrap().set_modified(since).unwrap();
            paths.push(path);
        }
        assert_eq!(there(&folder, (message, 2), "video/mp4").as_ref(), Some(&paths[2]));
        bound(&folder, &paths[0], 250);
        assert_eq!(paths.iter().map(|path| path.is_file()).collect::<Vec<_>>(), [true, false, true]);

        // What was cut short is no film, and leaves nothing.
        let cut = put(&folder, of(7), |file| {
            file.write_all(b"ele")?;
            Err(io::ErrorKind::UnexpectedEof.into())
        });
        assert!(cut.is_err() && there(&folder, (message, 7), "video/mp4").is_none());
        assert_eq!(all(&folder).len(), 2);
        clear(&folder, SystemTime::now().checked_sub(Duration::from_secs(120)));
        assert_eq!((paths[0].is_file(), paths[2].is_file()), (false, true));
        clear(&folder, None);
        assert!(all(&folder).is_empty());
        fs::remove_dir(&folder).unwrap();
    }
}
