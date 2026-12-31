//! Where a thing stands that an agent published, a page, a picture, a film or a file: on the line of its answer that
//! names it, or after all it said. What an answer names and nobody has is told on a card, and is never a mere link.

use super::{AROUND, IN, Scene, Shapes};
use crate::{
    markdown::{cut, target},
    plan,
    sheet::{Look, Sheet},
    shown::{Which, file, live::live},
    store::{Conversation, Message},
    texts::{OPEN_IT, Text},
    theme::{Face, RADIUS_LG, TEXT_META, Theme, icon},
};
use api::{
    TurnId,
    messages::{Artifact, Part, Role},
    named::{Named, is_shown, named, slashes},
    turns::unmarked,
};
use egui::{Align2, Pos2, Rect, pos2, vec2};
use std::{borrow::Cow, ops::Range};

const WAITS: Text = Text("Waiting for this file", "En attente de ce fichier");
const LOST: Text = Text(
    "Not kept with this answer. Press to look for the file",
    "Pas gardé avec cette réponse. Appuyer pour chercher le fichier",
);
const AFAR: Text = Text("On the web, not loaded: press to open {}", "Sur le web, non chargé : appuyer pour ouvrir {}");

/// A place in an answer that has something else than words.
#[derive(Hash)]
pub(super) struct Place {
    /// The part it is written in.
    pub(super) of: Which,
    /// The line it takes, or nothing where it comes between two.
    pub(super) line: Range<usize>,
    pub(super) what: What,
}

#[derive(Hash)]
pub(super) enum What {
    /// What was published, with its caption.
    Made(Which, String),
    /// What nobody has here.
    Missing(Named),
}

/// Where all that a turn made stands.
#[derive(Default, Hash)]
pub struct Placing {
    pub(super) places: Vec<Place>,
    /// What no line names, in the order it was made.
    free: Vec<Which>,
    /// What is missing may still come: the turn is at work, or its beginning was not read.
    waits: bool,
    is_over: bool,
}

/// Something that was published, in a message of its own.
struct Made<'a> {
    which: Which,
    /// The path it was published from.
    source: String,
    /// The ways that an answer names it, when it was published for that.
    ways: &'a [String],
    is_page: bool,
    is_picture: bool,
}

/// The page a message is: each one has a message of its own.
pub(super) fn page(message: &Message) -> Option<&Artifact> {
    match &message.parts[..] {
        [Part::Artifact(file)] if file.view.is_some() && message.head.role == Role::Assistant => Some(file),
        _ => None,
    }
}

fn made_of(message: &Message) -> Option<Made<'_>> {
    let which = (message.head.id, 0);
    let is_picture = |kind: &str| kind.starts_with("image/");
    match &message.parts[..] {
        _ if message.head.role != Role::Assistant => None,
        [Part::File(file)] => {
            let source = slashes(file.source.as_ref().or(file.name.as_ref())?);
            Some(Made { which, source, ways: &[], is_page: false, is_picture: is_picture(&file.mime_type) })
        }
        [Part::Artifact(file)] if file.window_capture.is_none() => {
            let page = file.view.as_ref();
            let source = page.map_or(&file.source, |page| &page.source).as_ref().unwrap_or(&file.name);
            let (is_page, ways) = (page.is_some(), if page.is_some() { &[][..] } else { &file.answer_paths[..] });
            Some(Made { which, source: slashes(source), ways, is_page, is_picture: is_picture(&file.mime_type) })
        }
        _ => None,
    }
}

/// Whether a message is something published, and nothing else.
pub(super) fn is_made(message: &Message) -> bool {
    made_of(message).is_some()
}

/// Whether what a message is stands elsewhere: a page always does, and a file once a line names it or its turn is over.
pub(super) fn is_elsewhere(scene: &Scene, message: &Message) -> bool {
    page(message).is_some()
        || is_made(message) && {
            let placing = scene.shapes.placing(scene.open, message.head.turn_id);
            let has = |place: &Place| matches!(place.what, What::Made((id, _), _) if id == message.head.id);
            placing.places.iter().any(has) || placing.is_over && !scene.wave
        }
}

/// Whether something stands among the words of a part.
pub(super) fn is_within(scene: &Scene, message: &Message, index: usize) -> bool {
    let placing = scene.shapes.placing(scene.open, message.head.turn_id);
    placing.places.iter().any(|place| place.of == (message.head.id, index))
}

impl Placing {
    /// Finds where all that a turn made stands.
    pub(super) fn of(open: &Conversation, shapes: &Shapes, turn: TurnId) -> Self {
        let its = || {
            let its = open.messages.iter().enumerate();
            its.filter(|(_, message)| message.head.turn_id == turn && message.head.role == Role::Assistant)
        };
        let mut all: Vec<Made> = Vec::new();
        for made in its().filter(|(item, _)| shapes.draws(open, *item, 0)).filter_map(|(_, message)| made_of(message)) {
            // A page that was published again has the place of the first.
            match all.iter_mut().find(|one| one.is_page && made.is_page && one.source == made.source) {
                Some(known) => *known = made,
                None => all.push(made),
            }
        }
        let is_over = open.running().is_none_or(|running| running.id != turn);
        let is_cut = open.before.is_some() && open.messages.first().is_some_and(|first| first.head.turn_id == turn);
        let mut placing = Self { is_over, waits: !is_over || is_cut, ..Self::default() };
        let mut later = Vec::new();
        for (item, message) in its().filter(|(_, message)| !is_made(message)) {
            let parts = message.parts.iter().enumerate();
            for (index, part) in parts.filter(|(index, _)| shapes.draws(open, item, *index)) {
                let Part::Text(text) = part else { continue };
                if !message.streams() && plan::written(&text.text).is_some() {
                    continue;
                }
                let (text, of) = (told(shapes, message, &text.text), (message.head.id, index));
                let grows = message.streams() && index + 1 == message.parts.len();
                for one in named(&text) {
                    // The end of what still comes may be more words.
                    if grows
                        && (one.at.end == text.len() && one.at.start == one.at.end
                            || !text[..one.at.end].ends_with('\n'))
                    {
                        continue;
                    }
                    let is_linked = one.is_picture || one.alone && text[one.at.clone()].contains("](");
                    placing.put(&all, of, one, is_linked, &mut later);
                }
            }
        }
        // What is spoken of among words has its place there, unless it has one already.
        for (of, line, which) in later {
            if !placing.has(which) {
                placing.places.push(Place { of, line, what: What::Made(which, String::new()) });
            }
        }
        placing.places.sort_by_key(|place| (place.of, place.line.start, place.line.end));
        placing.free = all.iter().map(|made| made.which).filter(|which| !placing.has(*which)).collect();
        placing
    }

    fn put(
        &mut self,
        all: &[Made],
        of: Which,
        one: Named,
        is_linked: bool,
        later: &mut Vec<(Which, Range<usize>, Which)>,
    ) {
        let line = one.at.clone();
        match meant(all, &one.paths) {
            Some(made) if !one.alone => later.push((of, line, made.which)),
            // A page runs in one place only.
            Some(made) if made.is_page && self.has(made.which) => {}
            Some(made) => {
                let name = made.source.rsplit('/').next().unwrap_or_default();
                let caption = if made.is_page || one.caption == name { String::new() } else { one.caption };
                self.places.push(Place { of, line, what: What::Made(made.which, caption) });
            }
            None if is_linked && (is_shown(&one.target) || one.address().is_some()) => {
                self.places.push(Place { of, line, what: What::Missing(one) });
            }
            None => {}
        }
    }

    pub(super) const fn waits(&self) -> bool {
        self.waits
    }

    fn has(&self, which: Which) -> bool {
        self.places.iter().any(|place| matches!(place.what, What::Made(made, _) if made == which))
    }

    /// Whether what a line names may be on a page of the conversation that was not read.
    pub fn lacks(&self) -> bool {
        self.is_over
            && self.waits
            && self.places.iter().any(|place| matches!(&place.what, What::Missing(one) if one.address().is_none()))
    }
}

/// The words of a message as they are drawn.
pub(super) fn told<'a>(shapes: &Shapes, message: &Message, text: &'a str) -> Cow<'a, str> {
    let is_answer = message.head.role == Role::Assistant;
    let text = if is_answer && shapes.is_of_mochi() { unmarked(text) } else { text.into() };
    match text {
        text if !is_answer || message.streams() => text,
        Cow::Borrowed(text) => cut(text).0,
        Cow::Owned(text) => cut(&text).0.into_owned().into(),
    }
}

/// What some paths mean: what was published from the very path, or from one with more or fewer folders before it. A
/// page comes before a file, and what was published last before the same of earlier.
fn meant<'a, 'b>(all: &'a [Made<'b>], wanted: &[String]) -> Option<&'a Made<'b>> {
    let ends = |whole: &str, end: &str| whole.strip_suffix(end).is_some_and(|before| before.ends_with('/'));
    let is_whole = |path: &str| path.starts_with('/') || path.as_bytes().get(1..3) == Some(b":/");
    let rank = |made: &Made| {
        let source = &*made.source;
        // What was copied for an answer never stands for another file of that name.
        if !made.ways.is_empty() {
            let exact = wanted.iter().position(|want| made.ways.contains(want));
            return exact.map(|exact| (exact, !made.is_page, 0));
        }
        if source.is_empty() {
            return None;
        }
        let exact = wanted.iter().position(|want| *want == source);
        // A longer path that begins nowhere is that of another picture.
        let longer = wanted.iter().any(|want| (!made.is_picture || is_whole(want)) && ends(want, source));
        let near = longer || wanted.iter().any(|want| ends(source, want));
        // Of two that end a whole path, the longer one says more.
        let more = if longer { source.len() } else { 0 };
        exact.or(near.then_some(2)).map(|rank| (rank, !made.is_page, usize::MAX - more))
    };
    let mut best: Option<((usize, bool, usize), &Made)> = None;
    for made in all {
        let Some(rank) = rank(made) else { continue };
        if best.is_none_or(|(least, one)| rank < least || rank == least && one.source == made.source) {
            best = Some((rank, made));
        }
    }
    best.map(|(_, made)| made)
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

/// What stands at a place of an answer.
pub(super) fn stand(scene: &Scene, place: &Place, waits: bool) -> Option<Sheet> {
    let (which, caption) = match &place.what {
        What::Made(which, caption) => (*which, caption),
        What::Missing(one) => return Some(missing(scene, one, waits)),
    };
    let mut sheet = made(scene, which, scene.open.part(which.0, which.1)?)?;
    if !caption.is_empty() {
        let format = Theme::text(Face::Text, TEXT_META, scene.set.theme.muted);
        let said = scene.set.text(&**caption, format, (scene.width - IN).min(560.0));
        let top = sheet.size.y - AROUND + 14.0;
        sheet.text(pos2(0.0, top), said.clone());
        sheet.size.y = top + said.size().y + AROUND - 2.0;
    }
    Some(sheet)
}

/// The card of what an answer names and nobody has here: its name, why it does not show, and the way to it.
fn missing(scene: &Scene, one: &Named, waits: bool) -> Sheet {
    let (set, width) = (scene.set, (scene.width - IN).min(480.0));
    let mut sheet = Sheet::default();
    let place = Rect::from_min_size(Pos2::ZERO, vec2(width, 60.0));
    sheet.fill(place, RADIUS_LG, set.theme.card, set.theme.edge);
    let path = one.paths.first().unwrap_or(&one.target);
    let name = path.split('?').next().and_then(|path| path.trim_end_matches('/').rsplit('/').next());
    let name = if one.caption.is_empty() { name.unwrap_or(path) } else { &one.caption };
    let why = match one.address() {
        Some(address) => set.words.fill(AFAR, address.split('/').nth(2).unwrap_or_default()),
        None if waits => set.words.say(WAITS).into(),
        None => set.words.say(LOST).into(),
    };
    if let Some(target) = target(&one.target) {
        sheet.press(place.shrink(6.0), set.words.fill(OPEN_IT, name), Look::Bare, target.order());
    }
    sheet.mark(Align2::CENTER_CENTER, pos2(21.0, 30.0), set.icon(icon::IMAGE, 18.0, set.theme.muted));
    let line = |text: &str, color| set.line(text, Theme::text(Face::Text, TEXT_META, color), width - 56.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, 20.0), line(name, set.theme.foreground));
    sheet.mark(Align2::LEFT_CENTER, pos2(40.0, 40.0), line(&why, set.theme.muted));
    sheet
}

/// What no line names, once the turn is over: it stands under the last message of the agent, the pages after the rest.
pub(super) fn others(scene: &Scene, message: &Message) -> Vec<Sheet> {
    let (open, turn) = (scene.open, message.head.turn_id);
    let its = |other: &Message| other.head.turn_id == turn && other.head.role == Role::Assistant;
    let last = open.messages.iter().enumerate().rfind(|(item, other)| its(other) && scene.shapes.shows(*item));
    let ends = last.is_some_and(|(_, last)| last.head.id == message.head.id) && !message.streams();
    if !ends || open.running().is_some_and(|running| running.id == turn) {
        return Vec::new();
    }
    let placing = scene.shapes.placing(open, turn);
    let is_page = |which: &&Which| matches!(open.part(which.0, 0), Some(Part::Artifact(file)) if file.view.is_some());
    let (pages, files): (Vec<&Which>, Vec<&Which>) = placing.free.iter().partition(is_page);
    let files = files.into_iter().filter(|_| !scene.wave);
    files.chain(pages).filter_map(|which| made(scene, *which, open.part(which.0, which.1)?)).collect()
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

    /// What stands for something that nobody has.
    const MISSING: usize = 99;

    /// What an agent published: a page, or a file.
    fn view(source: &str) -> Part {
        if !source.ends_with(".html") {
            let name = source.rsplit('/').next();
            let kind = if source.ends_with(".mp4") { "video/mp4" } else { "image/png" };
            let file = json!({ "type": "file", "mimeType": kind, "data": "", "name": name, "source": source });
            return serde_json::from_value(file).unwrap();
        }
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
        let placing = Placing::of(&open, &Shapes::default(), turn);
        let of = |place: Place| match place.what {
            What::Made((id, _), _) => {
                (ids.iter().position(|one| *one == id).unwrap(), text[place.line].trim().to_string())
            }
            What::Missing(one) => (MISSING, one.target),
        };
        placing.places.into_iter().map(of).collect()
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
            (&["a.html"], "![](https://example.com/a.html)", vec![MISSING]),
            (&["a.html", "b.html"], "![](b.html)\n![](a.html)", vec![1, 0]),
            // A file that was published before the answer, and one that is named twice.
            (
                &["shots/1-home.png", "a.mp4"],
                "Done.\n\n![Avant : l'accueil](shots/1-home.png)\n\n![](a.mp4)",
                vec![0, 1],
            ),
            (&["a.png"], "![](a.png)\n\n![](a.png)", vec![0, 0]),
            (&["a.png"], "See [it](a.png), and [again](a.png).\n\nDone.", vec![0]),
            (&["a.png"], "See [it](a.png).\n\n![](a.png)", vec![0]),
            (&["a.png"], "[![](a.png) ![](b.svg)](https://example.com)", vec![0, MISSING]),
            (&["a.png", "a.png"], "![](/me/a.png)", vec![1]),
            // A longer path that begins nowhere names another picture.
            (&["a.png"], "![](ui/a.png)", vec![MISSING]),
            (&[], "![](a.png)\n\n![](https://example.com/a)\n\n[so](b.png)", vec![MISSING; 3]),
            (&[], "`src/a.png`\n\nIn [the code](src/map.ts) of [it](a.png).", vec![]),
        ] {
            assert_eq!(one(sources, text), wanted, "{text:?}");
        }
    }

    #[test]
    fn a_line_that_still_comes_has_no_page_yet() {
        let coming = |text| found(&["a.html"], text, MessageState::Streaming).len();
        assert_eq!((coming("![](a.html)"), coming("![](a.html)\nand")), (0, 1));
        assert_eq!((coming("See ![](b.png)\n"), coming("See ![](b.png)\n\nand")), (0, 1));
    }
}
