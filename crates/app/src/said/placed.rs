//! Where the pages stand that an agent published: on the line of its answer that names one, or after all it said.

use super::{AROUND, IN, Scene};
use crate::{
    markdown::cut,
    plan,
    sheet::Sheet,
    shown::{Which, file, live::live},
    store::{Conversation, Message},
};
use api::{
    TurnId,
    messages::{Artifact, Part, Role},
};
use egui::vec2;
use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event, LinkType, Parser, Tag};
use std::{borrow::Cow, ops::Range};

/// A line of an answer that has a page in its place.
pub(super) struct Place {
    /// The part it is written in.
    pub(super) of: Which,
    pub(super) line: Range<usize>,
    pub(super) page: Which,
}

/// The page a message is: each one has a message of its own.
pub(super) fn page(message: &Message) -> Option<&Artifact> {
    match &message.parts[..] {
        [Part::Artifact(file)] if file.view.is_some() && message.head.role == Role::Assistant => Some(file),
        _ => None,
    }
}

/// The file it was published from.
fn source(file: &Artifact) -> &str {
    file.view.as_ref().and_then(|view| view.source.as_deref()).unwrap_or(&file.name)
}

/// The pages of a turn. One that was published again has the place of the first.
pub(super) fn pages(open: &Conversation, turn: TurnId) -> Vec<(Which, &Artifact)> {
    let mut pages: Vec<(Which, &Artifact)> = Vec::new();
    for message in open.messages.iter().filter(|message| message.head.turn_id == turn) {
        let Some(file) = page(message) else { continue };
        let one = ((message.head.id, 0), file);
        match pages.iter_mut().find(|(_, other)| source(other) == source(file)) {
            Some(known) => *known = one,
            None => pages.push(one),
        }
    }
    pages
}

/// The lines of a turn that these pages stand on. Each has one place: a second line that names it is read as words.
pub(super) fn places(open: &Conversation, turn: TurnId, pages: &[(Which, &Artifact)]) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    let its = |message: &&Message| message.head.turn_id == turn && message.head.role == Role::Assistant;
    for message in open.messages.iter().filter(its).filter(|_| !pages.is_empty()) {
        for (index, part) in message.parts.iter().enumerate() {
            let Part::Text(text) = part else { continue };
            if !message.streams() && plan::written(&text.text).is_some() {
                continue;
            }
            for (line, wanted) in lines(&told(message, &text.text), message.streams()) {
                if let Some(page) = named(pages, &wanted).filter(|page| places.iter().all(|one| one.page != *page)) {
                    places.push(Place { of: (message.head.id, index), line, page });
                }
            }
        }
    }
    places
}

/// The words of a message as they are drawn.
pub(super) fn told<'a>(message: &Message, text: &'a str) -> Cow<'a, str> {
    if message.head.role == Role::Assistant && !message.streams() { cut(text).0 } else { text.into() }
}

/// The lines that hold a picture and nothing else, with the paths each may mean.
fn lines(text: &str, streams: bool) -> Vec<(Range<usize>, Vec<String>)> {
    if !text.contains("![") {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for (event, at) in Parser::new(text).into_offset_iter() {
        let Event::Start(Tag::Image { link_type: LinkType::Inline, dest_url, title, .. }) = event else { continue };
        let start = text[..at.start].rfind('\n').map_or(0, |end| end + 1);
        let end = text[at.end..].find('\n').map(|end| at.end + end + 1);
        // The end of a line that still comes may be more words.
        if end.is_none() && streams {
            continue;
        }
        let end = end.unwrap_or(text.len());
        let (before, after) = (&text[start..at.start], &text[at.end..end]);
        if title.is_empty() && before.len() <= 3 && before.trim().is_empty() && after.trim().is_empty() {
            lines.push((start..end, wanted(&dest_url)));
        }
    }
    lines
}

/// The paths that are meant: with its `%20` read, then as it is written. None for an address.
fn wanted(path: &str) -> Vec<String> {
    let is_scheme = |scheme: &str| {
        let mut signs = scheme.chars();
        scheme.len() > 1
            && signs.next().is_some_and(|sign| sign.is_ascii_alphabetic())
            && signs.all(|sign| sign.is_ascii_alphanumeric() || "+.-".contains(sign))
    };
    if path.starts_with("//") || path.split_once(':').is_some_and(|(scheme, _)| is_scheme(scheme)) {
        return Vec::new();
    }
    let read = percent_decode_str(path).decode_utf8().unwrap_or(path.into());
    let mut paths = [&*read, path].map(slashes).to_vec();
    paths.dedup();
    paths.retain(|path| !path.is_empty());
    paths
}

fn slashes(path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.starts_with("//") {
        return String::new();
    }
    let pieces = path.split('/').enumerate().filter(|(at, piece)| *piece != "." && (*at == 0 || !piece.is_empty()));
    pieces.map(|(_, piece)| piece).collect::<Vec<_>>().join("/")
}

/// The page such a line means: that of the very path, or of one with more or fewer folders before it.
fn named(pages: &[(Which, &Artifact)], wanted: &[String]) -> Option<Which> {
    let ends = |whole: &str, end: &str| whole.strip_suffix(end).is_some_and(|before| before.ends_with('/'));
    let rank = |file: &Artifact| {
        let source = slashes(source(file));
        if source.is_empty() {
            return None;
        }
        let exact = wanted.iter().position(|want| *want == source);
        let longer = wanted.iter().any(|want| ends(want, &source));
        let near = longer || wanted.iter().any(|want| ends(&source, want));
        // Of two that end a whole path, the longer one says more.
        let more = if longer { source.len() } else { 0 };
        exact.or(near.then_some(2)).map(|rank| (rank, usize::MAX - more))
    };
    pages.iter().filter_map(|(which, file)| Some((rank(file)?, *which))).min_by_key(|(rank, _)| *rank).map(|(_, at)| at)
}

/// What an agent made, as it stands in the answer: a page live, where the system draws them, and a card or a picture.
pub(super) fn made(scene: &Scene, of: Which, part: &Part) -> Option<Sheet> {
    let width = scene.width - IN;
    let page = if let Part::Artifact(file) = part { live(scene, of, file, width) } else { None };
    let made = page.or_else(|| file(scene, of.0, of.1, part, vec2(width.min(560.0), 480.0)))?;
    let mut sheet = Sheet::default();
    sheet.place(&made, vec2(0.0, AROUND));
    sheet.size.y += AROUND;
    Some(sheet)
}

/// The pages that no line names, once the turn is over: they stand under its last message.
pub(super) fn others(scene: &Scene, message: &Message) -> Vec<Sheet> {
    let (open, turn) = (scene.open, message.head.turn_id);
    let last = open.messages.iter().rfind(|other| other.head.turn_id == turn);
    let ends = last.is_some_and(|last| last.head.id == message.head.id) && !message.streams();
    if !ends || open.running().is_some_and(|running| running.id == turn) {
        return Vec::new();
    }
    let pages = pages(open, turn);
    let places = places(open, turn, &pages);
    let free = pages.iter().filter(|(which, _)| places.iter().all(|place| place.page != *which));
    free.filter_map(|(which, _)| made(scene, *which, open.part(which.0, which.1)?)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{
        Json, MessageId, ThreadId, Time,
        messages::{self, Head, MessageState},
    };
    use serde_json::json;

    fn message(turn_id: TurnId, state: MessageState, part: Part) -> Message {
        let (id, thread_id) = (MessageId::new(), ThreadId::new());
        let head = Head { id, thread_id, turn_id, role: Role::Assistant, state, created_at: Time(0) };
        messages::Message { head, parts: vec![Json::new(&part)] }.into()
    }

    fn view(source: &str) -> Part {
        let view = json!({ "title": "A page", "height": 300, "source": source });
        let file = json!({ "type": "artifact", "id": MessageId::new(), "name": "page.html",
            "mimeType": "text/html", "createdAt": 0, "view": view });
        serde_json::from_value(file).unwrap()
    }

    /// Which of the pages, by the order they came in, stands on which line.
    fn found(sources: &[&str], text: &str, state: MessageState) -> Vec<(usize, String)> {
        let turn = TurnId::new();
        let mut messages: Vec<Message> =
            sources.iter().map(|source| message(turn, MessageState::Complete, view(source))).collect();
        let ids: Vec<_> = messages.iter().map(|message| message.head.id).collect();
        messages.push(message(turn, state, text.to_string().into()));
        let open = Conversation::holding(ThreadId::new(), messages, Vec::new());
        let places = places(&open, turn, &pages(&open, turn));
        let of = |place: Place| {
            (ids.iter().position(|id| *id == place.page.0).unwrap(), text[place.line].trim().to_string())
        };
        places.into_iter().map(of).collect()
    }

    #[test]
    fn a_page_stands_on_the_line_that_names_it() {
        let one = |sources: &[&str], text: &str| {
            found(sources, text, MessageState::Complete).into_iter().map(|(page, _)| page).collect::<Vec<_>>()
        };
        for (sources, text, wanted) in [
            (&["out/a.html"][..], "See:\n\n![A](out/a.html)\n\nDone.", vec![0]),
            // More folders before it, or fewer.
            (&["out/a.html"], "![](/home/me/out/a.html)", vec![0]),
            (&["out/a.html"], "![](a.html)", vec![0]),
            (&["out/a.html"], r"![](.\out\a.html)", vec![0]),
            (&["out/a.html"], "![](ta.html)", vec![]),
            (&["a.html", "out/a.html"], "![](/me/out/a.html)", vec![1]),
            (&["out/a.html", "a.html"], "![](a.html)", vec![1]),
            (&["a b.html"], "![](a%20b.html)", vec![0]),
            // The one that was published again, and only once.
            (&["a.html", "a.html"], "![](a.html)\n\n![](a.html)", vec![1]),
            (&["a.html"], "Look at ![](a.html)", vec![]),
            (&["a.html"], "```\n![](a.html)\n```", vec![]),
            (&["a.html"], "`x\n![](a.html)\ny`", vec![]),
            (&["a.html"], "![](https://example.com/a.html)", vec![]),
            (&["a.html", "b.html"], "![](b.html)\n![](a.html)", vec![1, 0]),
        ] {
            assert_eq!(one(sources, text), wanted, "{text:?}");
        }
    }

    #[test]
    fn a_line_that_still_comes_has_no_page_yet() {
        let coming = |text| found(&["a.html"], text, MessageState::Streaming).len();
        assert_eq!((coming("![](a.html)"), coming("![](a.html)\nand")), (0, 1));
    }
}
