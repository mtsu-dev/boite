//! The pictures an answer names, `![](shots/home.png)` alone on a line: copied when the turn is about to end, and shown
//! with its end, as they were.

use super::{artifact, copied, say};
use crate::{
    App,
    error::{Error, Result, log},
    files,
    store::{Db, Tx, View},
    team::far,
    turns::Run,
    words,
};
use agents::{Event, Outcome};
use api::{
    Json, ThreadId, TurnId,
    messages::{Artifact, File, Part, Text},
    threads::Thread,
};
use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event as Mark, LinkType, Parser, Tag};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use tokio::task::spawn_blocking;

/// How many paths of an answer are looked at, how many pictures come of them, and what they weigh together.
const TRIED: usize = 32;
const SHOWN: usize = 16;
const HEAVIEST: u64 = 64 << 20;

/// The pictures of the answer of a turn that these events end well.
pub async fn pictures(app: &'static App, run: &Run, events: &[Event]) -> Vec<Artifact> {
    let ends = events.iter().any(|event| matches!(event, Event::Done(Outcome::Done)));
    let Some(turn) = run.turn.filter(|_| ends && !run.interrupted) else { return vec![] };
    // What the journal does not have yet: the text that still grew, and what came with the end.
    let mut last = run.grows().unwrap_or_default().to_string();
    let mut goes_on = true;
    for event in events {
        match event {
            Event::Text(text) => last += text,
            Event::Tool(_) => (goes_on, last) = (false, String::new()),
            Event::Part(part) if matches!(part.0, Part::Compaction { .. }) => (goes_on, last) = (false, String::new()),
            Event::Thinking(_) => last += "\n\n",
            _ => {}
        }
    }
    let found = spawn_blocking(move || {
        let Some(mut said) = app.read(|view| said(view, turn))? else { return Ok(vec![]) };
        said.answer = if goes_on { said.answer + &last } else { last };
        if said.answer.contains("![") { kept(app, said) } else { Ok(vec![]) }
    });
    found.await.map_err(Error::from).flatten().unwrap_or_else(|error| {
        log!("artifacts: the pictures of the answer of {turn} could not be kept: {error:?}");
        vec![]
    })
}

/// Shows them after the answer, each in a message of its own.
pub fn show(tx: &mut Tx, thread: ThreadId, turn: TurnId, pictures: Vec<Artifact>) -> Result<()> {
    if !pictures.is_empty() && !tx.get::<Thread>(thread)?.archived {
        for picture in pictures {
            say(tx, thread, turn, &[Part::Artifact(picture)])?;
        }
    }
    Ok(())
}

/// What an agent said after its last call, with the folder it worked in and what it published itself.
struct Said {
    cwd: PathBuf,
    shown: Vec<String>,
    answer: String,
}

/// None where nobody but an agent reads the answer, and where nothing is to be left behind.
fn said(view: &View, turn: TurnId) -> Result<Option<Said>> {
    let thread = view.one::<ThreadId>("SELECT thread FROM turns WHERE id = ?1", [turn])?;
    let thread = view.get::<Thread>(thread.ok_or_else(|| Error::missing("turn", turn))?)?;
    let is_child = thread.parent_thread_id.is_some() || far::guest(view, thread.id)?.is_some();
    if is_child || thread.is_private() || thread.council_id.is_some() {
        return Ok(None);
    }
    let (mut shown, mut answer) = (vec![], String::new());
    for part in parts(view, turn)? {
        match part.read() {
            Ok(Part::Tool(_) | Part::Compaction { .. }) => answer.clear(),
            Ok(Part::Text(Text { text, more, .. })) if !more.contains_key("proof") => answer += &format!("{text}\n\n"),
            Ok(Part::File(File { source, .. })) => shown.extend(source),
            Ok(Part::Artifact(artifact)) => shown.extend(artifact.source),
            _ => {}
        }
    }
    Ok(Some(Said { cwd: thread.cwd.into(), shown, answer }))
}

fn parts(db: &Db, turn: TurnId) -> Result<Vec<Json<Part>>> {
    let sql = "SELECT head FROM messages JOIN parts ON message = messages.seq
                WHERE turn = ?1 AND messages.data ->> 'role' = 'assistant' ORDER BY messages.seq, idx";
    Ok(db.all(sql, [turn], |row| row.get(0))?.into_iter().map(Json::trusted).collect())
}

fn kept(app: &'static App, said: Said) -> Result<Vec<Artifact>> {
    let (mut pictures, mut room) = (vec![], HEAVIEST);
    for (source, answer_paths) in wanted(&said) {
        if pictures.len() == SHOWN {
            break;
        }
        let whole = files::existing(&said.cwd, &source).is_ok_and(|(found, _)| is_picture(&found.absolute, &source));
        if !whole {
            continue;
        }
        let Ok((name, source, mime, file)) = copied(app, &said.cwd, &source, room) else { continue };
        room -= file.bytes();
        pictures.push(Artifact { answer_paths, ..artifact(file, name, Some(source), mime) });
    }
    Ok(pictures)
}

/// The files the lines of an answer show, each with every way it is written there.
fn wanted(Said { cwd, shown, answer }: &Said) -> Vec<(String, Vec<String>)> {
    let mut pictures: Vec<(String, Vec<String>)> = vec![];
    let (mut left, mut read) = (TRIED, vec![]);
    for paths in placed(answer) {
        if read.contains(&paths) {
            continue;
        }
        for path in paths.iter().filter(|path| kind(path).is_some()) {
            let found = files::inside(cwd, path).map(|found| found.relative);
            // A line may name only the end of the path of what the agent published itself.
            let is_shown =
                |found: &String| shown.iter().any(|shown| format!("/{shown}").ends_with(&format!("/{found}")));
            if found.as_ref().is_ok_and(is_shown) {
                break;
            }
            if left == 0 {
                return pictures;
            }
            left -= 1;
            let Ok(found) = found else { continue };
            if files::existing(cwd, &found).is_err() {
                continue;
            }
            match pictures.iter_mut().find(|(source, _)| *source == found) {
                Some((_, paths)) => paths.push(path.clone()),
                None => pictures.push((found, vec![path.clone()])),
            }
            break;
        }
        read.push(paths);
    }
    pictures
}

/// The kind of picture a page draws, by its name.
fn kind(path: &str) -> Option<&'static str> {
    let kind = files::mime(&words::extension(path)).strip_prefix("image/")?;
    ["png", "jpeg", "gif", "webp", "avif", "bmp"].contains(&kind).then_some(kind)
}

/// A name makes nothing a picture: its first bytes do.
fn is_picture(file: &Path, name: &str) -> bool {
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
        "png" => start.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpeg" => start.starts_with(b"\xff\xd8\xff"),
        "gif" => start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a"),
        "webp" => start.starts_with(b"RIFF") && &four(8) == b"WEBP",
        "avif" => {
            // The kind of file it is, a version, then those it can be read as.
            let end = u64::from(u32::from_be_bytes(four(0)));
            let brands = (8..end.min(4096) as usize).step_by(4).filter(|at| *at != 12);
            &four(4) == b"ftyp"
                && (16..=size).contains(&end)
                && end % 4 == 0
                && brands.map(four).any(|brand| matches!(&brand, b"avif" | b"avis"))
        }
        "bmp" => {
            let (pixels, head) = (number(10), number(14));
            start.starts_with(b"BM") && number(2) == size && head >= 12 && (14 + head..size).contains(&pixels)
        }
        _ => false,
    }
}

/// The path of each picture that has a line of the answer for itself, as the page looks for it: with `%20` read, then
/// as it is written.
fn placed(answer: &str) -> Vec<Vec<String>> {
    let answer = &without_formulas(answer);
    let mut placed = vec![];
    for (event, at) in Parser::new(answer).into_offset_iter() {
        let Mark::Start(Tag::Image { link_type: LinkType::Inline, dest_url, title, .. }) = event else { continue };
        let line = answer[..at.start].rfind('\n').map_or(0, |end| end + 1);
        let before = &answer[line..at.start];
        let after = answer[at.end..].lines().next().unwrap_or_default();
        if !title.is_empty() || before.len() > 3 || !before.trim().is_empty() || !after.trim().is_empty() {
            continue;
        }
        let read = percent_decode_str(&dest_url).decode_utf8().unwrap_or_default();
        let mut paths = [&read, &*dest_url].map(slashes).to_vec();
        paths.dedup();
        paths.retain(|path| !path.is_empty());
        placed.push(paths);
    }
    placed
}

/// The page draws what is between two lines of `$$`: no fence begins there.
fn without_formulas(answer: &str) -> String {
    let mut lines: Vec<_> = answer.lines().collect();
    let (mut fence, mut at) = (None, 0);
    while at < lines.len() {
        let line =
            lines[at].trim_start_matches(|c: char| c.is_whitespace() || c.is_ascii_digit() || "-*+>.)".contains(c));
        let mark = ['`', '~'].map(|mark| (mark, line.len() - line.trim_start_matches(mark).len()));
        let mark = mark.into_iter().find(|(_, long)| *long >= 3);
        match (fence, mark) {
            (None, Some(_)) => fence = mark,
            (Some((mark, long)), Some((same, more)))
                if mark == same && more >= long && line.trim_end().len() == more =>
            {
                fence = None;
            }
            (None, None) => {
                let close = if line.starts_with("$$") { "$$" } else { "\\]" };
                let opens = line.starts_with("$$") || line.starts_with("\\[");
                if opens
                    && !line[2..].contains(close)
                    && let Some(more) = lines[at + 1..].iter().position(|line| line.contains(close))
                    && lines[at + 1 + more].trim_end().find(close) == Some(lines[at + 1 + more].trim_end().len() - 2)
                {
                    lines[at..=at + 1 + more].fill("");
                    at += 1 + more;
                }
            }
            _ => {}
        }
        at += 1;
    }
    lines.join("\n")
}

/// The way the page writes a path, or nothing for the address of something elsewhere.
fn slashes(path: &str) -> String {
    let path = path.replace('\\', "/");
    // `12:30.png` is a file, and `C:/` a disk.
    let is_scheme = |scheme: &str| scheme.len() > 1 && scheme.starts_with(|c: char| c.is_ascii_alphabetic());
    if path.starts_with("//")
        || path.split_once(':').is_some_and(|(scheme, _)| is_scheme(scheme) && !scheme.contains('/'))
    {
        return String::new();
    }
    let pieces = path.split('/').enumerate().filter(|(at, piece)| *piece != "." && (*at == 0 || !piece.is_empty()));
    pieces.map(|(_, piece)| piece).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_a_line_for_itself() {
        for (answer, wanted) in [
            ("Here:\n![home](./shots/home.png)\nand more", vec![vec!["shots/home.png"]]),
            ("![](a%20b.png)", vec![vec!["a b.png", "a%20b.png"]]),
            ("![](<a (b).png>)  \n\n  ![](/abs//c.png)", vec![vec!["a (b).png"], vec!["/abs/c.png"]]),
            (r"![](ui\a.png)", vec![vec!["ui/a.png"]]),
            ("Look at ![](a.png)", vec![]),
            ("```md\n![](a.png)\n```", vec![]),
            ("    ![](a.png)", vec![]),
            ("`a\n![](a.png)\nb`", vec![]),
            ("![](https://example.com/a.png)", vec![vec![]]),
            ("![](//host/a.png)", vec![vec![]]),
            ("![](12:30.png)", vec![vec!["12:30.png"]]),
            ("- ```md\n  ![](a.png)\n  ```\n\n![](b.png)", vec![vec!["b.png"]]),
            ("$$\na\n~~~+b\n$$\n~~~\n![](a.png)\n~~~\n\n![](b.png)", vec![vec!["b.png"]]),
            ("```\n$$\n```\n![](a.png)\n$$", vec![vec!["a.png"]]),
        ] {
            assert_eq!(placed(answer), wanted, "{answer}");
        }
    }
}
