//! The pictures an answer names, `![](shots/home.png)` alone on a line: published when the turn ends, so that they
//! are shown there as they were.

use super::{artifact, copied, say};
use crate::{
    App,
    error::{Error, Result, log},
    files,
    store::{Db, View},
};
use api::{
    Json, ThreadId, TurnId,
    messages::{File, Part, Text},
};
use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event, LinkType, Parser, Tag};
use std::path::PathBuf;
use tokio::task::spawn_blocking;

/// How many paths of an answer are looked at, how many pictures come of them, and what they weigh together.
const TRIED: usize = 32;
const SHOWN: usize = 16;
const HEAVIEST: u64 = 64 << 20;

/// A turn went well: its answer is there to be read.
pub fn ended(app: &'static App, turn: TurnId) {
    spawn_blocking(move || {
        if let Err(error) = publish(app, turn) {
            log!("artifacts: the pictures of the answer of {turn} could not be shown: {error:?}");
        }
    });
}

fn publish(app: &'static App, turn: TurnId) -> Result<()> {
    let (thread, cwd, mut shown, answer) = app.read(|view| answer(view, turn))?;
    let mut pictures: Vec<(String, Vec<String>)> = vec![];
    for paths in placed(&answer).into_iter().take(TRIED) {
        for path in paths {
            let Ok((found, _)) = files::existing(&cwd, &path) else { continue };
            // A line may name only the end of the path of what the agent published itself.
            if shown.iter().any(|shown| format!("/{shown}").ends_with(&format!("/{}", found.relative))) {
                break;
            }
            match pictures.iter_mut().find(|(source, _)| *source == found.relative) {
                Some((_, paths)) => paths.push(path),
                None => pictures.push((found.relative, vec![path])),
            }
            break;
        }
    }
    let mut room = HEAVIEST;
    for (source, paths) in pictures {
        let extension = source.rsplit('.').next().unwrap_or_default().to_lowercase();
        if shown.len() == SHOWN || !matches!(&*extension, "png" | "jpg" | "jpeg" | "gif" | "webp") {
            continue;
        }
        let Ok((name, source, mime, file)) = copied(app, &cwd, &source, room) else { continue };
        // It has the name of a picture, and is none.
        if file.outline.width.is_none() {
            continue;
        }
        room -= file.bytes();
        shown.push(source.clone());
        let mut part = artifact(file, name, Some(source), mime);
        if let Part::Artifact(artifact) = &mut part {
            artifact.answer_paths = paths;
        }
        app.write(|tx| say(tx, thread, turn, &[part]).map(drop))?;
    }
    Ok(())
}

/// What an agent said after its last call, with the folder it worked in and what it published itself.
fn answer(view: &View, turn: TurnId) -> Result<(ThreadId, PathBuf, Vec<String>, String)> {
    let place = "SELECT turns.thread, threads.data ->> 'cwd' FROM turns JOIN threads ON threads.id = turns.thread
                  WHERE turns.id = ?1";
    let place = view.all(place, [turn], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?.pop();
    let (thread, cwd) = place.ok_or_else(|| Error::missing("turn", turn))?;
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
    Ok((thread, cwd.into(), shown, answer))
}

fn parts(db: &Db, turn: TurnId) -> Result<Vec<Json<Part>>> {
    let sql = "SELECT head FROM messages JOIN parts ON message = messages.seq
                WHERE turn = ?1 AND messages.data ->> 'role' = 'assistant' ORDER BY messages.seq, idx";
    Ok(db.all(sql, [turn], |row| row.get(0))?.into_iter().map(Json::trusted).collect())
}

/// The path of each picture that has a line of the answer for itself, as the page looks for it: with `%20` read, then
/// as it is written.
fn placed(answer: &str) -> Vec<Vec<String>> {
    let mut placed = vec![];
    for (event, at) in Parser::new(answer).into_offset_iter() {
        let Event::Start(Tag::Image { link_type: LinkType::Inline, dest_url, title, .. }) = event else { continue };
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

/// The way the page writes a path, or nothing for the address of something elsewhere.
fn slashes(path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.starts_with("//") || path.split_once(':').is_some_and(|(scheme, _)| scheme.len() > 1) {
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
        ] {
            assert_eq!(placed(answer), wanted, "{answer}");
        }
    }
}
