//! What an answer names to be seen, `![](shots/home.png)`: a picture, a film or a sound, copied as soon as its line is
//! whole, and shown there as it was. What did not go then is tried again when the turn ends.

use super::{artifact, copied, say};
use crate::{
    App, attachments,
    error::{Error, Result, log},
    files, protected,
    store::{Db, Tx, View},
    team::{self, far},
    turns::Run,
    words,
};
use agents::Event;
use api::{
    Json, ThreadId, TurnId,
    messages::{Artifact, File, Part, Text},
    named::{Named, may_name, named},
    threads::Thread,
};
use host::task::spawn_blocking;
use std::{
    env, fs,
    io::Read,
    mem::take,
    path::{Component, Path, PathBuf, Prefix},
};

/// How many files of a turn are looked at, how many are copied, and what they weigh together.
const TRIED: usize = 128;
const SHOWN: usize = 40;
const HEAVIEST: u64 = 256 << 20;

/// What the answer of a turn names and nobody published yet, once these events are told: after each of its lines, and
/// once the turn `ends`, however it does.
pub async fn pictures(app: &'static App, run: &Run, events: &[Event], ends: bool) -> Vec<Artifact> {
    let Some(turn) = run.turn else { return vec![] };
    // What the journal does not have yet: the text that still grew, and what came with the end.
    let (mut last, mut closed) = (run.grows().unwrap_or_default().to_string(), vec![]);
    let mut fresh = last.rfind('\n').map_or(0, |end| end + 1);
    let mut is_due = false;
    for event in events {
        let closes = match event {
            Event::Text(text) => {
                last += text;
                false
            }
            Event::Thinking(_) => {
                last += "\n\n";
                false
            }
            Event::Tool(_) => true,
            Event::Part(part) => matches!(part.0, Part::Compaction { .. }),
            _ => false,
        };
        if closes {
            is_due |= may_name(&last[fresh..]);
            closed.push(take(&mut last));
            fresh = 0;
        }
    }
    let end = if ends { last.len() } else { last.rfind('\n').map_or(0, |end| end + 1) };
    is_due |= end > fresh && may_name(&last[fresh..end]);
    if !ends && !is_due {
        return vec![];
    }
    last.truncate(end);
    closed.push(last);
    let found = spawn_blocking(move || {
        let Some(mut said) = app.read(|view| said(view, turn))? else { return Ok(vec![]) };
        let mut closed = closed.into_iter();
        // The first of it goes on with what the journal has.
        if let (Some(open), Some(more)) = (said.answers.last_mut(), closed.next()) {
            *open += &more;
        }
        said.answers.extend(closed);
        if said.answers.iter().any(|answer| may_name(answer)) { kept(app, said) } else { Ok(vec![]) }
    });
    found.await.map_err(Error::from).flatten().unwrap_or_else(|error| {
        log!("artifacts: the pictures of the answer of {turn} could not be kept: {error:?}");
        vec![]
    })
}

/// Shows them in the turn, each in a message of its own.
pub fn show(tx: &mut Tx, thread: ThreadId, turn: TurnId, pictures: Vec<Artifact>) -> Result<()> {
    if !pictures.is_empty() && !tx.get::<Thread>(thread)?.archived {
        for picture in pictures {
            say(tx, thread, turn, &[Part::Artifact(picture)])?;
        }
    }
    Ok(())
}

/// What an agent said, cut at its calls, with the folder it worked in and what is shown of it already.
struct Said {
    cwd: PathBuf,
    /// The source of each, with the ways an answer names it when it was published for that.
    shown: Vec<(String, Vec<String>)>,
    /// What those published for that weigh.
    weight: u64,
    answers: Vec<String>,
    /// The person whose machine this is reads it: what lies elsewhere on it can be shown to them.
    is_own: bool,
}

/// None where nobody but an agent reads the answer, and where nothing is to be left behind.
fn said(view: &View, turn: TurnId) -> Result<Option<Said>> {
    let thread = view.one::<ThreadId>("SELECT thread FROM turns WHERE id = ?1", [turn])?;
    let thread = view.get::<Thread>(thread.ok_or_else(|| Error::missing("turn", turn))?)?;
    if team::is_child(view, &thread)? || thread.is_private() || thread.council_id.is_some() || thread.archived {
        return Ok(None);
    }
    let is_own = far::guest(view, thread.id)?.is_none() && !protected::is_bound(view, thread.id)?;
    let (mut shown, mut weight, mut answers) = (vec![], 0, vec![String::new()]);
    for part in parts(view, turn)? {
        match part.read() {
            Ok(Part::Tool(_) | Part::Compaction { .. }) => answers.push(String::new()),
            Ok(Part::Text(Text { text, more, .. })) if !more.contains_key("proof") => {
                answers.last_mut().into_iter().for_each(|answer| *answer += &format!("{text}\n\n"));
            }
            Ok(Part::File(File { source: Some(source), .. })) => shown.push((source, vec![])),
            Ok(Part::Artifact(Artifact { source: Some(source), answer_paths, outline, .. })) => {
                weight += outline.bytes.filter(|_| !answer_paths.is_empty()).unwrap_or_default();
                shown.push((source, answer_paths));
            }
            _ => {}
        }
    }
    Ok(Some(Said { cwd: thread.cwd.into(), shown, weight, answers, is_own }))
}

fn parts(db: &Db, turn: TurnId) -> Result<Vec<Json<Part>>> {
    let sql = "SELECT head FROM messages JOIN parts ON message = messages.seq
                WHERE turn = ?1 AND messages.data ->> 'role' = 'assistant' ORDER BY messages.seq, idx";
    Ok(db.all(sql, [turn], |row| row.get(0))?.into_iter().map(Json::trusted).collect())
}

fn kept(app: &'static App, said: Said) -> Result<Vec<Artifact>> {
    // Each line that names a file comes here, and all of them share what one turn may copy.
    let mut room = HEAVIEST.saturating_sub(said.weight);
    let mut pictures: Vec<Artifact> = vec![];
    let before = said.shown.iter().filter(|(_, paths)| !paths.is_empty()).count();
    for wanted in wanted(&said) {
        if before + pictures.len() == SHOWN {
            break;
        }
        let kept = match &wanted.place {
            Place::Inside(source) => copied(app, &said.cwd, source, room),
            Place::Outside(file) => {
                let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
                let mime = files::mime(&words::extension(&name));
                attachments::copy(app, file, &name, mime, room).map(|kept| (name, wanted.source(), mime.into(), kept))
            }
        };
        let Ok((name, source, mime, file)) = kept else { continue };
        room -= file.bytes();
        pictures.push(Artifact { answer_paths: wanted.paths, ..artifact(file, name, Some(source), mime) });
    }
    Ok(pictures)
}

/// A file that an answer names, with every way it is written there.
struct Wanted {
    place: Place,
    paths: Vec<String>,
}

#[derive(PartialEq)]
enum Place {
    /// In the folder of the conversation, from there.
    Inside(String),
    /// Elsewhere on this machine, once every link on the way is followed.
    Outside(PathBuf),
}

impl Wanted {
    fn source(&self) -> String {
        match &self.place {
            Place::Inside(source) => source.clone(),
            Place::Outside(file) => api::named::slashes(&file.to_string_lossy()),
        }
    }
}

/// The files that the lines of the answers of a turn show.
fn wanted(Said { cwd, shown, answers, is_own, .. }: &Said) -> Vec<Wanted> {
    let mut all: Vec<Wanted> = vec![];
    let (mut left, mut read) = (TRIED, vec![]);
    for Named { paths, .. } in answers.iter().flat_map(|answer| named(answer)) {
        if read.contains(&paths) {
            continue;
        }
        for path in paths.iter().filter(|path| kind(path).is_some()) {
            let found = files::inside(cwd, path).map(|found| found.relative);
            // A line may name only the end of the path of what the agent published itself.
            let is_shown = shown.iter().any(|(shown, ways)| match &ways[..] {
                [] => found.as_ref().is_ok_and(|found| format!("/{shown}").ends_with(&format!("/{found}"))),
                ways => ways.contains(path),
            });
            if is_shown {
                break;
            }
            if left == 0 {
                return all;
            }
            left -= 1;
            let place = found.ok().and_then(|found| {
                let file = files::a_file(cwd, &found).ok()?.0.absolute;
                is_what_it_says(&file, &found).then_some(Place::Inside(found))
            });
            let elsewhere = || is_own.then(|| outside(cwd, path)).flatten().map(Place::Outside);
            let Some(place) = place.or_else(elsewhere) else { continue };
            match all.iter_mut().find(|one| one.place == place) {
                Some(one) => one.paths.push(path.clone()),
                None => all.push(Wanted { place, paths: vec![path.clone()] }),
            }
            break;
        }
        read.push(paths);
    }
    all
}

/// A picture, a film or a sound that is out of the folder of its conversation: a file of a disk of this machine, by
/// where its links lead and by what is in it. Nothing of a share, of a device or of the system itself.
fn outside(cwd: &Path, path: &str) -> Option<PathBuf> {
    let path = match path.strip_prefix("~/") {
        Some(path) => env::home_dir()?.join(path),
        None => cwd.join(path),
    };
    let is_near = |path: &Path| {
        let is_disk = !matches!(path.components().next(),
            Some(Component::Prefix(start)) if !matches!(start.kind(), Prefix::Disk(_)));
        is_disk && path.is_absolute() && !["/proc", "/sys", "/dev"].iter().any(|system| path.starts_with(system))
    };
    let file = Some(path).filter(|path| is_near(path)).and_then(|path| host::real(path).ok())?;
    let name = file.file_name()?.to_str()?;
    (is_near(&file) && fs::metadata(&file).ok()?.is_file() && is_what_it_says(&file, name)).then(|| file.clone())
}

/// What a file is by its name, when it can be seen or heard in a conversation.
fn kind(path: &str) -> Option<&'static str> {
    let kind = files::mime(&words::extension(path));
    ["image/", "video/", "audio/"].iter().any(|what| kind.starts_with(what)).then_some(kind)
}

/// A name makes nothing a picture: its first bytes do.
fn is_what_it_says(file: &Path, name: &str) -> bool {
    let mut start = vec![];
    let opened = fs::File::open(file).and_then(|file| {
        let size = file.metadata()?.len();
        file.take(4096).read_to_end(&mut start)?;
        Ok(size)
    });
    opened.is_ok_and(|size| kind(name).is_some_and(|kind| begins(kind, &start, size)))
}

fn begins(kind: &str, start: &[u8], size: u64) -> bool {
    let four = |at: usize| start.get(at..at + 4).and_then(|four| <[u8; 4]>::try_from(four).ok()).unwrap_or_default();
    let number = |at: usize| u64::from(u32::from_le_bytes(four(at)));
    match kind {
        "image/png" => start.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => start.starts_with(b"\xff\xd8\xff"),
        "image/gif" => start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a"),
        "image/webp" => start.starts_with(b"RIFF") && &four(8) == b"WEBP",
        "image/avif" => {
            // The kind of file it is, a version, then those it can be read as.
            let end = u64::from(u32::from_be_bytes(four(0)));
            let brands = (8..end.min(4096) as usize).step_by(4).filter(|at| *at != 12);
            &four(4) == b"ftyp"
                && (16..=size).contains(&end)
                && end % 4 == 0
                && brands.map(four).any(|brand| matches!(&brand, b"avif" | b"avis"))
        }
        "image/bmp" => {
            let (pixels, head) = (number(10), number(14));
            start.starts_with(b"BM") && number(2) == size && head >= 12 && (14 + head..size).contains(&pixels)
        }
        // A drawing is text, which may begin with what is said of it.
        "image/svg+xml" => String::from_utf8_lossy(start).contains("<svg"),
        "video/mp4" | "video/x-m4v" | "audio/mp4" => &four(4) == b"ftyp",
        "video/quicktime" => [b"ftyp", b"moov", b"mdat", b"wide", b"free"].contains(&&four(4)),
        "video/webm" => start.starts_with(b"\x1a\x45\xdf\xa3"),
        "audio/wav" => start.starts_with(b"RIFF") && &four(8) == b"WAVE",
        "audio/ogg" => start.starts_with(b"OggS"),
        "audio/flac" => start.starts_with(b"fLaC"),
        "audio/mpeg" => start.starts_with(b"ID3") || matches!(start, [0xff, second, ..] if second & 0xe0 == 0xe0),
        "audio/aac" => start.starts_with(b"ADIF") || matches!(start, [0xff, second, ..] if second & 0xf6 == 0xf0),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_from_elsewhere_is_a_file_of_a_disk() {
        let folder = env::temp_dir().join(format!("boite-answers-{}", std::process::id()));
        let cwd = folder.join("project");
        fs::create_dir_all(&cwd).unwrap();
        fs::write(folder.join("a.gif"), "GIF89a").unwrap();
        fs::write(folder.join("fake.gif"), "words").unwrap();
        fs::write(folder.join("key.txt"), "GIF89a").unwrap();
        fs::create_dir(folder.join("folder.gif")).unwrap();
        let real = host::real(folder.join("a.gif")).unwrap();
        let whole = folder.join("a.gif").to_string_lossy().replace('\\', "/");
        assert_eq!((outside(&cwd, &whole), outside(&cwd, "../a.gif")), (Some(real.clone()), Some(real)));
        for path in ["../fake.gif", "../key.txt", "../folder.gif", "../gone.gif", "/dev/null", "//host/share/a.gif"] {
            assert_eq!(outside(&cwd, path), None, "{path}");
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
