//! What a person pointed at in pages of the web, beside the words that name it in a text. One whose name was touched is
//! only words. Places are counted in the letters of JavaScript, as the core and the other clients count them.

mod keywords;

use crate::{numbered, store::Store, texts};
use api::{
    messages::Text,
    references::{Mention, PreviewReference},
};
use egui::{
    Color32, TextFormat,
    text::{LayoutJob, TextWrapping},
};
use serde_json::{Map, Value};
use std::ops::Range;

/// Where they are kept, in what is being written and in what was said.
pub const FIELD: &str = "previewReferences";
/// The most that go with one prompt, without the pins of a design.
pub const MOST: usize = 8;
/// The most pins of designs that go with it.
const PINS: usize = 24;
pub const TOO_MANY: texts::Text = texts::Text(
    "A message can reference at most 8 page elements.",
    "Un message peut référencer au maximum 8 éléments de page.",
);
/// How long the name of one is.
const NAME: usize = 40;

#[derive(Clone, Default)]
pub struct Points {
    all: Vec<PreviewReference>,
    /// The text their places are right in.
    text: String,
    /// The words an agent acts on are in colours.
    lit: bool,
    /// How many pictures go with it: `[Image 1]` is one of them.
    pictures: usize,
}

fn long(text: &str) -> usize {
    text.encode_utf16().count()
}

fn cut(text: &str, most: usize) -> &str {
    let mut left = most;
    let fits = |letter: &char| {
        let is_in = left >= letter.len_utf16();
        left = left.saturating_sub(letter.len_utf16());
        is_in
    };
    let end = text.chars().take_while(fits).map(char::len_utf8).sum();
    text[..end].trim_end()
}

/// What one is called in a text.
pub fn name(of: &PreviewReference) -> String {
    let said = of.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let last = of.selector.rsplit(" > ").next().unwrap_or_default();
    let name = [cut(&said, NAME), cut(last, NAME)].into_iter().find(|name| !name.is_empty());
    format!("@{}", name.unwrap_or("element"))
}

/// Whether it is what somebody said of a place in a design. That goes with a message, and is not named in it.
pub fn is_pin(one: &PreviewReference) -> bool {
    one.design.as_ref().is_some_and(|place| place.pin_id.is_some())
}

/// The frame a pin is in.
pub fn frame(pin: &PreviewReference) -> &str {
    pin.design.as_ref().map_or("", |place| place.frame_title.as_ref().unwrap_or(&place.frame_id))
}

/// Where a pin is: its frame, and what is under it there.
pub fn place(pin: &PreviewReference) -> String {
    let side = |side: &serde_json::Number| side.as_f64().unwrap_or_default().round();
    let at = match &*pin.selector {
        "" => format!("({}, {})", side(&pin.bounds.x), side(&pin.bounds.y)),
        selector => selector.into(),
    };
    [frame(pin), &at].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The room of the sign that something was drawn there too.
pub fn sign(pin: &PreviewReference) -> f32 {
    let is_drawn = pin.design.as_ref().and_then(|place| place.has_stroke) == Some(true);
    if is_drawn { 14.0 } else { 0.0 }
}

/// Those of a message or of a draft that this build understands.
pub fn read(more: &Map<String, Value>) -> Vec<PreviewReference> {
    given(more.get(FIELD).and_then(Value::as_array).map_or(&[], |all| all))
}

pub fn given(all: &[Value]) -> Vec<PreviewReference> {
    all.iter().filter_map(|one| serde_json::from_value(one.clone()).ok()).collect()
}

pub fn values(all: &[PreviewReference]) -> Vec<Value> {
    all.iter().filter_map(|one| serde_json::to_value(one).ok()).collect()
}

/// What a person wrote, without what only the agent reads.
pub fn shown(text: &Text) -> &str {
    text.more.get("displayText").and_then(Value::as_str).unwrap_or(&text.text)
}

/// The text, with the names of what it points at in another ink, and the words its agent acts on in theirs.
pub fn paint(text: &str, points: &Points, format: &TextFormat, ink: Color32, width: f32) -> LayoutJob {
    let byte = |place: u32| {
        let mut left = place as usize;
        let is_before = |letter: &char| {
            let is_before = left > 0;
            left = left.saturating_sub(letter.len_utf16());
            is_before
        };
        text.chars().take_while(is_before).map(char::len_utf8).sum::<usize>()
    };
    let add = |job: &mut LayoutJob, text: &str| {
        if points.lit { keywords::add(job, text, format, ink) } else { job.append(text, 0.0, format.clone()) }
    };
    let places = points.all.iter().filter_map(|one| one.mention).map(|place| byte(place.start)..byte(place.end));
    let mut places: Vec<Range<usize>> = places.filter(|place| text[place.start..].starts_with('@')).collect();
    places.extend(numbered::tokens(text, points.pictures).into_iter().map(|token| token.at));
    places.sort_by_key(|place| place.start);
    let wrap = TextWrapping::wrap_at_width(width);
    let mut from = command(text).map_or(0, str::len);
    let mut job = LayoutJob { wrap, ..LayoutJob::default() };
    if from > 0 {
        job.append(&text[..from], 0.0, TextFormat { color: ink, ..format.clone() });
    }
    for Range { start, end } in places {
        if start >= from {
            add(&mut job, &text[from..start]);
            job.append(&text[start..end], 0.0, TextFormat { color: ink, ..format.clone() });
            from = end;
        }
    }
    add(&mut job, &text[from..]);
    job
}

/// The goal or the loop that a prompt opens with.
pub fn command(text: &str) -> Option<&str> {
    let said = text.split(char::is_whitespace).next()?;
    matches!(said, "/goal" | "/loop").then_some(said)
}

/// The text with other numbers in the names of its pictures: `to` has the new one of each, and the name of one that it has
/// nothing for goes. What the text names of pages stays among its words, which move when a number is longer.
pub fn renumber(all: &mut [PreviewReference], text: &str, count: usize, to: impl Fn(usize) -> Option<usize>) -> String {
    let mut whole = text.to_string();
    for numbered::Token { at, number } in numbered::tokens(text, count).into_iter().rev() {
        let (start, end) = (long(&text[..at.start]) as u32, long(&text[..at.end]) as u32);
        // What a page says is not the name of a picture.
        if all.iter().filter_map(|one| one.mention).any(|place| place.start < end && start < place.end) {
            continue;
        }
        let now = to(number).map(numbered::name).unwrap_or_default();
        let (new, old) = (now.len() as u32, at.len() as u32);
        for place in all.iter_mut().filter_map(|one| one.mention.as_mut()).filter(|place| place.start >= end) {
            *place = Mention { start: place.start + new - old, end: place.end + new - old };
        }
        whole.replace_range(at, &now);
    }
    whole
}

impl Points {
    pub fn of(all: Vec<PreviewReference>) -> Self {
        Self { all, ..Self::default() }
    }

    /// Those of a prompt that this agent has on this model.
    pub fn read_by(mut self, store: &Store, provider: &str, model: Option<&str>) -> Self {
        self.lit = keywords::work(store, provider, model);
        self
    }

    /// Those of a prompt that goes with so many pictures.
    pub const fn with(mut self, pictures: usize) -> Self {
        self.pictures = pictures;
        self
    }

    pub fn all(&self) -> &[PreviewReference] {
        &self.all
    }

    pub fn pins(&self) -> impl Iterator<Item = &PreviewReference> {
        self.all.iter().filter(|one| is_pin(one))
    }

    /// Puts the pins of a design in the place of those of it that were here. Says how many there was room for.
    pub fn pin(&mut self, slug: &str, pins: Vec<PreviewReference>) -> usize {
        self.all.retain(|one| !is_pin(one) || one.design.as_ref().is_some_and(|place| place.slug != slug));
        let room = PINS.saturating_sub(self.pins().count());
        let before = self.all.len();
        self.all.extend(pins.into_iter().take(room));
        self.all.len() - before
    }

    pub fn unpin(&mut self, id: &str) {
        self.all.retain(|one| !is_pin(one) || one.id != id);
    }

    /// Follows what was written since.
    pub fn follow(&mut self, text: &str) {
        if self.all.is_empty() || self.text == text {
            return;
        }
        let same = |(one, other): &(char, char)| one == other;
        let tall = |(letter, _): (char, char)| letter.len_utf8();
        let start: usize = self.text.chars().zip(text.chars()).take_while(same).map(tall).sum();
        let ends = self.text[start..].chars().rev().zip(text[start..].chars().rev());
        let end: usize = ends.take_while(same).map(tall).sum();
        let (from, old) = (long(&text[..start]), long(&self.text[start..self.text.len() - end]));
        self.moved(from..from + old, long(&text[start..text.len() - end]));
        self.text = text.into();
    }

    /// Follows the text as [`renumber`] leaves it.
    pub fn renumbered(&mut self, text: &str, count: usize, to: impl Fn(usize) -> Option<usize>) -> String {
        self.follow(text);
        self.text = renumber(&mut self.all, text, count, to);
        self.text.clone()
    }

    /// Something this long came in the place of these letters.
    fn moved(&mut self, Range { start, end }: Range<usize>, new: usize) {
        self.all.retain_mut(|one| match &mut one.mention {
            Some(place) if place.start as usize >= end => {
                let by = |at: u32| (at as usize + new + start - end) as u32;
                *place = Mention { start: by(place.start), end: by(place.end) };
                true
            }
            Some(place) => place.end as usize <= start,
            None => true,
        });
    }

    /// Names one in the text, at this letter of it. Returns the letter to go on from, unless there are too many.
    pub fn put(&mut self, text: &mut String, at: usize, mut one: PreviewReference) -> Option<usize> {
        self.follow(text);
        if self.all.iter().filter(|one| one.mention.is_some()).count() >= MOST {
            return None;
        }
        let byte = text.char_indices().nth(at).map_or(text.len(), |(byte, _)| byte);
        let (before, after) = text.split_at(byte);
        let is_apart = before.is_empty() || before.ends_with(char::is_whitespace);
        let (lead, name) = (if is_apart { "" } else { " " }, name(&one));
        let tail = if after.starts_with(char::is_whitespace) { "" } else { " " };
        let (from, letters) = (long(before), before.chars().count());
        let named = format!("{lead}{name}{tail}");
        self.moved(from..from, long(&named));
        let start = from + lead.len();
        one.mention = Some(Mention { start: start as u32, end: (start + long(&name)) as u32 });
        self.all.push(one);
        text.insert_str(byte, &named);
        self.text.clone_from(text);
        Some(letters + named.chars().count())
    }

    /// Takes those of a text that came before this one, which is now `whole`.
    pub fn before(&mut self, more: Vec<PreviewReference>, whole: &str) {
        if self.all.is_empty() {
            self.all = more;
        } else {
            self.moved(0..0, long(whole) - long(&self.text));
            for one in more.into_iter().rev() {
                self.all.retain(|own| own.id != one.id);
                self.all.insert(0, one);
            }
            self.fit();
        }
        self.text = whole.into();
    }

    /// The same when both had what is `known`: a pin of it that either let go of since is gone.
    pub fn since(&mut self, mut more: Vec<PreviewReference>, whole: &str, known: &[PreviewReference]) {
        let has = |all: &[PreviewReference], one: &PreviewReference| all.iter().any(|other| other.id == one.id);
        let stays = |one: &PreviewReference| !is_pin(one) || !has(known, one);
        let own = self.all.clone();
        self.all.retain(|one| stays(one) || has(&more, one));
        more.retain(|one| stays(one) || has(&own, one));
        self.before(more, whole);
    }

    /// Follows a text that was put together with another one, and takes what that one names. What it had before, `known`,
    /// and that is no more here was taken out here.
    pub fn join(
        &mut self,
        ours: &str,
        (more, theirs): (Vec<PreviewReference>, &str),
        known: &[PreviewReference],
        whole: &str,
    ) {
        self.follow(ours);
        let has = |all: &[PreviewReference], one: &PreviewReference| all.iter().any(|other| other.id == one.id);
        let mut others = Self { text: theirs.into(), ..Self::of(more) };
        others.follow(whole);
        self.follow(whole);
        self.all.retain(|one| has(&others.all, one) || !has(known, one));
        let mut new = others.all;
        new.retain(|one| !has(&self.all, one) && !has(known, one));
        self.all.splice(0..0, new);
        self.text = whole.into();
        self.fit();
    }

    /// No more of them than go with one prompt. The words of the others stay.
    fn fit(&mut self) {
        let (mut count, mut pins) = (0, 0);
        self.all.retain(|one| {
            count += usize::from(one.mention.is_some());
            pins += usize::from(is_pin(one));
            if is_pin(one) { pins <= PINS } else { one.mention.is_none() || count <= MOST }
        });
    }

    /// Gives those of a text that leaves without the blanks around it.
    pub fn leave(&mut self, text: &str) -> Vec<PreviewReference> {
        self.follow(text);
        let blank = long(text) - long(text.trim_start());
        self.moved(0..blank, 0);
        std::mem::take(self).all
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(id: &str, text: &str) -> PreviewReference {
        let bounds = json!({ "x": 1, "y": 2.5, "width": 3, "height": 4 });
        let one = json!({ "id": id, "url": "https://a.b/", "selector": "main > a", "text": text, "bounds": bounds });
        serde_json::from_value(one).unwrap()
    }

    fn named(points: &Points, text: &str) -> Vec<String> {
        let letters: Vec<_> = text.encode_utf16().collect();
        let places = points.all().iter().filter_map(|one| one.mention);
        places.map(|at| String::from_utf16(&letters[at.start as usize..at.end as usize]).unwrap()).collect()
    }

    #[test]
    fn a_name_stays_with_what_it_names_until_it_is_touched() {
        let (mut points, mut text) = (Points::default(), String::from("🚲 make bigger"));
        assert_eq!(points.put(&mut text, 6, one("a", " Buy\n now ")), Some(15));
        assert_eq!(text, "🚲 make @Buy now bigger");
        points.put(&mut text, 0, one("b", "")).unwrap();
        assert_eq!(text, "@a 🚲 make @Buy now bigger");
        assert_eq!(named(&points, &text), ["@Buy now", "@a"]);

        text = text.replace("🚲", "🚲 please 🚲");
        points.follow(&text);
        assert_eq!(named(&points, &text), ["@Buy now", "@a"]);
        text = text.replace("Buy", "Bury");
        points.follow(&text);
        assert_eq!(named(&points, &text), ["@a"]);

        text = format!("  {text}");
        points.follow(&text);
        let mut first = Points { all: points.leave(&text), text: text.trim().into(), lit: false, pictures: 0 };
        assert_eq!(named(&first, text.trim()), ["@a"]);
        let whole = format!("@a that\n{}", text.trim());
        let mut before = one("c", "a");
        before.mention = Some(Mention { start: 0, end: 2 });
        first.before(vec![before], &whole);
        assert_eq!(named(&first, &whole), ["@a", "@a"]);
        assert!(first.all()[1].mention.unwrap().start == 8);
    }

    #[test]
    fn a_name_from_another_device_stays_with_what_it_names() {
        let mut other = one("a", "Buy");
        other.mention = Some(Mention { start: 0, end: 4 });
        let mut points = Points::default();
        points.join("bigger", (vec![other], "@Buy "), &[], "@Buy bigger");
        points.follow("make @Buy bigger");
        assert_eq!(named(&points, "make @Buy bigger"), ["@Buy"]);
    }

    #[test]
    fn a_name_follows_the_numbers_of_the_pictures_before_it() {
        let mut points = Points::default();
        let mut text = String::from("[Image 9] and");
        points.put(&mut text, 10, one("a", "Buy")).unwrap();
        assert_eq!(text, "[Image 9] @Buy and");
        let now = points.renumbered(&text, 9, |number| Some(number + 1));
        assert_eq!((&*now, named(&points, &now)), ("[Image 10] @Buy and", vec!["@Buy".into()]));
        let now = points.renumbered(&now, 10, |_| None);
        assert_eq!((&*now, named(&points, &now)), (" @Buy and", vec!["@Buy".into()]));
        // What is written on a page may look like the name of a picture.
        let (mut points, mut text) = (Points::default(), String::from("[Image 9] and"));
        points.put(&mut text, 10, one("a", "[Image 9]")).unwrap();
        let now = points.renumbered(&text, 9, |number| Some(number + 1));
        assert_eq!((&*now, named(&points, &now)), ("[Image 10] @[Image 9] and", vec!["@[Image 9]".into()]));
    }

    #[test]
    fn no_more_go_than_the_core_takes() {
        let (mut points, mut text) = (Points::default(), String::new());
        for nth in 0..MOST {
            assert!(points.put(&mut text, usize::MAX, one(&nth.to_string(), "Buy")).is_some());
        }
        let before = text.clone();
        assert!(points.put(&mut text, 0, one("more", "Buy")).is_none());
        assert_eq!(text, before);
    }
}
