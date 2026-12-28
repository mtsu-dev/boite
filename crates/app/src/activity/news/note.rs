//! A version of Boite: its name, and what it changed.

use super::{Hand, Place, card, flip, id, midnight, moment, read};
use crate::{
    app::Order,
    ask::Ask,
    form::Form,
    phone,
    sheet::{Look, icon_button, press},
    texts::Text,
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    times::local,
    words::Words,
};
use api::announcements::{ListedNote, Section, Translate, TranslateParams};
use chrono::NaiveDate;
use egui::{Color32, Galley, Id, Rect, pos2, vec2};
use std::sync::Arc;

const TRANSLATE: Text = Text("Translate", "Traduire");
const TRANSLATING: Text = Text("Translating", "Traduction");
const ORIGINAL: Text = Text("Show original", "Original");
const NO_TRANSLATION: Text = Text(
    "Translation unavailable. Try again or check the title model in Settings.",
    "Traduction indisponible. Réessayez ou vérifiez le modèle des titres dans les réglages.",
);
const NIGHTLY: Text = Text("{} Nightly", "Nightly du {}");
const RELEASE: Text = Text("Release {}", "Release {}");
const VERSION: Text = Text("Version {}", "Version {}");
const HIDE_NOTE: Text = Text("Hide this note", "Masquer cette note");
const LAST: Text = Text("Show the last change", "Voir le dernier changement");
const OTHERS: Text = Text("Show {} more changes", "Voir les {} autres changements");
const LESS: Text = Text("Show less", "Replier");
/// What a mark that opens takes after the words of its button.
const CHEVRON: f32 = 20.0;
/// How many changes a note begins with.
const FIRST: usize = 2;

/// What the card of a note keeps free on its sides, the size of its name, and where the lines of its head are. A phone
/// gives its words more of the card.
struct Air {
    side: f32,
    name: f32,
    mono: f32,
    lines: [f32; 3],
}

const WIDE: Air = Air { side: 24.0, name: 20.0, mono: TEXT_META, lines: [30.0, 58.0, 82.0] };
const PHONE: Air = Air { side: 14.0, name: 18.0, mono: 11.0, lines: [26.0, 50.0, 70.0] };

fn air(form: &Form) -> Air {
    if phone::is_on(form.view.set.ctx) { PHONE } else { WIDE }
}

impl Words {
    /// A version by the day it was built, or by its number. Of two that were built the same day, each has its place.
    fn version(&self, note: &ListedNote, all: &[ListedNote]) -> String {
        let version = &note.note.version;
        let Some((day, nth)) = nightly(version) else {
            return self.fill(if is_release(version) { RELEASE } else { VERSION }, version);
        };
        let title = self.fill(NIGHTLY, self.short_day(midnight(day), false));
        let same = |other: &&ListedNote| nightly(&other.note.version).is_some_and(|(other, _)| other == day);
        if all.iter().filter(same).count() > 1 { format!("{title} · {nth}") } else { title }
    }
}

/// The day of a build of the night, and its place among those of that day.
fn nightly(version: &str) -> Option<(NaiveDate, &str)> {
    let (day, nth) = version.split_once("-nightly.")?.1.split_once('.')?;
    Some((NaiveDate::parse_from_str(day, "%Y%m%d").ok()?, nth))
}

/// Whether a version is one that everybody has, and not one of the night or of who builds it.
pub fn is_release(version: &str) -> bool {
    !version.split('+').next().unwrap_or_default().contains('-')
}

/// A version among all of them.
pub(super) fn version(form: &mut Form, note: &ListedNote, all: &[ListedNote], hand: &mut Hand) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let place = card(form, 58.0);
    let name = set.words.version(note, all);
    let about = note.note.text.en.iter().map(|section| &*section.heading).collect::<Vec<_>>().join(" · ");
    if press(form.ui, Id::unique(("version", &note.note.version)), place, &name, Look::Bare, theme).clicked() {
        hand.place = Place::Note(note.note.version.clone());
        // Whoever opens an old one wants all of it.
        hand.open.insert(note.note.version.clone());
    }
    let wide = place.width() - 60.0;
    let name = set.line(name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), wide);
    let about = set.line(about, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let top = place.center().y - (name.size().y + about.size().y) / 2.0;
    let under = top + name.size().y;
    form.ui.painter().galley(pos2(place.left() + super::PAD, top), name, theme.foreground);
    form.ui.painter().galley(pos2(place.left() + super::PAD, under), about, theme.muted);
    let chevron = set.icon(icon::CHEVRON_RIGHT, 16.0, theme.muted);
    form.ui.painter().galley(place.right_center() - vec2(28.0, chevron.size().y / 2.0), chevron, theme.muted);
}

/// Where the translation of a note stands, once it was asked for.
enum Told<'a> {
    Not,
    Soon,
    Failed,
    Done(&'a [Section]),
}

/// What a version changed: its first changes, or all of them.
pub(super) fn changes(form: &mut Form, note: &ListedNote, all: &[ListedNote], hand: &mut Hand) {
    let (set, theme, words, store) = (form.view.set, form.view.set.theme, form.view.set.words, form.view.store);
    let version = &note.note.version;
    let told = match store.facts.of::<Translate>().filter(|_| hand.translated.as_ref() == Some(version)) {
        Some(Ok(sections)) => Told::Done(sections),
        Some(Err(_)) => Told::Failed,
        None if hand.translated.as_ref() == Some(version) => Told::Soon,
        None => Told::Not,
    };
    let sections = if let Told::Done(sections) = told { sections } else { &note.note.text.en };
    let open = hand.open.contains(version);
    let count: usize = sections.iter().map(|section| section.changes.len()).sum();
    let mut left = if open { usize::MAX } else { FIRST };

    // All that is said, from the top of the card.
    let Air { side, lines: [first, _, rule], .. } = air(form);
    let wide = form.ui.available_width() - side * 2.0;
    let mut lines: Vec<(f32, f32, Arc<Galley>, Color32)> = Vec::new();
    let mut top = rule;
    for section in sections.iter().take(if open { usize::MAX } else { 1 }) {
        let heading = format!("[ {} ]", section.heading.to_uppercase());
        let heading = set.line(heading, Theme::text(Face::Title, TEXT_META, theme.foreground), wide);
        lines.push((0.0, top + 14.0, heading, theme.foreground));
        top += 40.0;
        for change in section.changes.iter().take(left) {
            let change = set.text(change, Theme::text(Face::Text, TEXT_BODY, theme.foreground), wide - 16.0);
            let dash = set.line("-", Theme::text(Face::Text, TEXT_BODY, theme.muted), 16.0);
            lines.push((0.0, top, dash, theme.muted));
            let tall = change.size().y;
            lines.push((16.0, top, change, theme.foreground));
            top += tall + 4.0;
        }
        left = left.saturating_sub(section.changes.len());
    }
    let shown = sections.first().map_or(0, |section| section.changes.len().min(FIRST));
    let more = count - shown;
    let place = card(form, top + if more > 0 { 44.0 } else { 14.0 });
    let at = place.min + vec2(side, 0.0);
    title(form, note, all, place);
    if words.french {
        translate(form, version, &told, place, hand);
    }
    form.ui.painter().hline(at.x..=place.right() - side, at.y + rule, Theme::hairline(theme.border));
    for (left, top, galley, ink) in lines {
        form.read(at + vec2(left, top), galley, ink);
    }
    if note.current && !note.read && hand.place == Place::News {
        let center = place.right_top() + vec2(-24.0, first - 4.0);
        if icon_button(form.ui, set, center, icon::CLOSE, 16.0, words.say(HIDE_NOTE), true) {
            hand.hidden = Some((version.clone(), form.ui.input(|input| input.time)));
            form.orders.push(read(vec![id(version)], None));
        }
    }
    if more > 0 {
        let name = match (open, more) {
            (true, _) => words.say(LESS).into(),
            (false, 1) => words.say(LAST).into(),
            (false, more) => words.fill(OTHERS, more),
        };
        let wide = crate::form::button_wide(set, &name) + CHEVRON;
        let button = Rect::from_min_size(place.left_bottom() + vec2(side - 12.0, -40.0), vec2(wide, 30.0));
        if press(form.ui, Id::unique((version, "more")), button, &name, Look::Bare, theme).clicked() {
            flip(&mut hand.open, version);
        }
        let name = set.line(&*name, Theme::text(Face::Medium, TEXT_META, theme.muted), wide);
        let at = button.left_center() + vec2(12.0, 0.0);
        let mark = set.icon(if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 14.0, theme.muted);
        form.ui.painter().galley(pos2(at.x + name.size().x + 6.0, at.y - mark.size().y / 2.0), mark, theme.muted);
        form.ui.painter().galley(at - vec2(0.0, name.size().y / 2.0), name, theme.muted);
    }
}

/// The name of a version, over its exact number.
fn title(form: &mut Form, note: &ListedNote, all: &[ListedNote], place: Rect) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let version = &note.note.version;
    let Air { side, name, mono, lines: [first, second, _] } = air(form);
    let at = place.min + vec2(side, 0.0);
    let mark = set.icon(if is_release(version) { icon::TAG } else { icon::MOON }, 20.0, theme.accent_text);
    form.ui.painter().galley(at + vec2(0.0, first - mark.size().y / 2.0), mark, theme.accent_text);
    let name = Theme::text(Face::Title, name, theme.foreground);
    let name = set.line(words.version(note, all), name, place.width() - 130.0);
    form.read(at + vec2(30.0, first - name.size().y / 2.0), name, theme.foreground);
    let line = match moment(&note.note.at).filter(|_| is_release(version)) {
        Some(at) => format!("Boite · {}", words.date(local(at))),
        None => format!("Boite {version}"),
    };
    let line = set.line(
        line,
        Theme::text(Face::Mono, mono, theme.muted),
        place.width() - if words.french { 200.0 } else { 2.0 * side },
    );
    form.read(at + vec2(0.0, second - line.size().y / 2.0), line, theme.muted);
}

/// The way to read it in the language of the interface, and why there is none.
fn translate(form: &mut Form, version: &str, told: &Told, place: Rect, hand: &mut Hand) {
    let words = form.view.set.words;
    let name = words.say(match told {
        Told::Not | Told::Failed => TRANSLATE,
        Told::Soon => TRANSLATING,
        Told::Done(_) => ORIGINAL,
    });
    let (mut right, middle) = (place.right() - super::PAD, place.top() + air(form).lines[1]);
    let button = form.end(&mut right, middle, (Some(icon::TRANSLATE), name), Look::Bare);
    let button = if matches!(told, Told::Failed) { button.on_hover_text(words.say(NO_TRANSLATION)) } else { button };
    if matches!(told, Told::Failed) {
        let mark = form.view.set.icon(icon::ALERT, 14.0, form.view.set.theme.danger);
        form.read(pos2(right - 16.0, middle - mark.size().y / 2.0), mark, form.view.set.theme.danger);
    }
    if !button.clicked() {
        return;
    }
    form.orders.push(Order::Unlearn(|facts| facts.forget::<Translate>()));
    match told {
        Told::Soon => {}
        Told::Done(_) => hand.translated = None,
        Told::Not | Told::Failed => {
            hand.translated = Some(version.into());
            let params = TranslateParams { version: version.into(), locale: "fr".into() };
            form.orders.push(Order::Ask(Ask::learn::<Translate>(params)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_version_is_named_by_its_day_or_its_number() {
        let note = |version: &str| -> ListedNote {
            let text = json!({ "en": [] });
            serde_json::from_value(
                json!({ "version": version, "at": "2026-12-11", "text": text, "current": false, "read": true }),
            )
            .unwrap()
        };
        let all =
            ["2.0.0-nightly.20261211.2", "2.0.0-nightly.20261211.1", "2.0.0-nightly.20261210.1", "2.0.0", "2.0.0-rc.1"]
                .map(note);
        let named = |words: &Words| all.iter().map(|note| words.version(note, &all)).collect::<Vec<_>>();
        assert_eq!(
            named(Words::of("en")),
            ["Dec 11 Nightly · 2", "Dec 11 Nightly · 1", "Dec 10 Nightly", "Release 2.0.0", "Version 2.0.0-rc.1"]
        );
        assert_eq!(named(Words::of("fr"))[2], "Nightly du 10 déc.");
        assert!(moment("2026-12-11T10:00:00Z") > moment("2026-12-10") && moment("soon").is_none());
    }
}
