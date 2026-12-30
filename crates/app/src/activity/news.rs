//! What the team of Boite has to say, at the end of the page: its messages, what this version changed, and what those
//! before it did.

mod note;

pub use note::is_release;

use crate::{
    app::Order,
    facts::Fact,
    form::{Form, TEXT_HEAD},
    menu,
    sheet::{Look, icon_button, press},
    store::{News, Store},
    texts::{HISTORY, RETURN, Text, UNDO},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    Time,
    announcements::{List, Listed, ListedNote, MarkRead, MarkReadParams, State},
};
use chrono::{Local, NaiveDate, NaiveTime};
use egui::{Id, Rect, Response, pos2, vec2};
use std::collections::HashSet;

const TITLE: Text = Text("News from Boite", "Nouvelles de Boite");
const ONE: Text = Text("News from Boite, 1 unread", "Nouvelles de Boite, 1 non lue");
const MANY: Text = Text("News from Boite, {} unread", "Nouvelles de Boite, {} non lues");
const READ: Text = Text("Mark news as read", "Marquer les actus lues");
const HIDDEN: Text = Text("Note hidden", "Note masquée");
const DISMISS: Text = Text("Dismiss", "Ignorer");
const MORE: Text = Text("Read more", "En savoir plus");
const BLOCKED: Text = Text(
    "Your organization turned off update checks, so Boite does not fetch these messages.",
    "Votre organisation a désactivé les vérifications de mises à jour, donc Boite ne récupère pas ces messages.",
);
const FAILED: Text = Text(
    "Could not check for new messages. The last ones are shown.",
    "Impossible de vérifier les nouveaux messages. Les derniers reçus sont affichés.",
);
const VERSIONS: Text = Text("Version history", "Historique des versions");
const NOTES: Text = Text("Release notes", "Notes de version");
/// How long a note that was hidden can be had back, in seconds.
const BACK: f64 = 8.0;
const PAD: f32 = 12.0;
/// Where the words of a message begin, under the word of its first line.
const INSET: f32 = 31.0;

/// Which of them is on the page.
#[derive(Clone, Default, PartialEq)]
enum Place {
    #[default]
    News,
    Versions,
    Note(String),
}

/// What a person did with them since the page opened.
#[derive(Clone, Default)]
struct Hand {
    place: Place,
    /// Those that are whole.
    open: HashSet<String>,
    /// The version whose note was hidden, and when.
    hidden: Option<(String, f64)>,
    /// The version whose note was to be translated.
    translated: Option<String>,
}

fn known(store: &Store) -> Option<&State> {
    store.facts.known::<List>()
}

/// The note of the version that runs, until it is read.
fn new(state: &State) -> Option<&ListedNote> {
    state.versions.iter().flatten().find(|note| note.current && !note.read)
}

/// How many of them nobody read.
pub fn unread(store: &Store) -> usize {
    known(store)
        .map_or(0, |state| state.items.iter().filter(|item| !item.read).count() + usize::from(new(state).is_some()))
}

/// Whether there is something to show, be it only what was read.
pub(super) fn has(store: &Store) -> bool {
    known(store).is_some_and(|state| {
        state.items.iter().any(|item| !item.read)
            || state.versions.as_ref().is_some_and(|versions| !versions.is_empty())
            || state.blocked.is_some()
    })
}

impl Words {
    pub fn unread(&self, count: usize) -> String {
        if count == 1 { self.say(ONE).into() } else { self.fill(MANY, count) }
    }
}

fn midnight(day: NaiveDate) -> Time {
    let at = day.and_time(NaiveTime::MIN).and_local_timezone(Local).earliest();
    Time(at.map_or(0, |at| at.timestamp_millis()))
}

/// A moment as it is written there: a day, or a day and its time.
fn moment(at: &str) -> Option<Time> {
    let whole = chrono::DateTime::parse_from_rfc3339(at).ok().map(|at| Time(at.timestamp_millis()));
    whole.or_else(|| Some(midnight(NaiveDate::parse_from_str(at.get(..10)?, "%Y-%m-%d").ok()?)))
}

/// Marks some as read, or the note of this version as new again.
fn read(ids: Vec<String>, undo: Option<bool>) -> Order {
    Order::ask::<MarkRead>(MarkReadParams { ids, undo }, |state| News::Learned(Fact::of::<List>(Ok(state))))
}

fn id(version: &str) -> String {
    format!("version:{version}")
}

pub(super) fn show(form: &mut Form) {
    let view = form.view;
    let Some(state) = known(view.store).filter(|_| has(view.store)) else { return };
    let kept = Id::unique("news of boite");
    let mut hand = if menu::opens(form.ui, "news") {
        Hand::default()
    } else {
        form.ui.data(|data| data.get_temp::<Hand>(kept)).unwrap_or_default()
    };
    let all = state.versions.as_deref().unwrap_or_default();
    let note = |version: &String| all.iter().find(|note| note.note.version == *version);
    let at = hand.place.clone();
    head(form, state, &mut hand);
    match &at {
        Place::Versions => all.iter().for_each(|note| note::version(form, note, all, &mut hand)),
        Place::Note(version) if let Some(note) = note(version) => note::changes(form, note, all, &mut hand),
        Place::Note(_) => hand.place = Place::News,
        Place::News => news(form, state, all, &mut hand),
    }
    form.ui.data_mut(|data| data.insert_temp(kept, hand));
}

/// A button at the end of the head, without its word where there is no room for all of them.
fn end(form: &mut Form, right: &mut f32, middle: f32, (sign, name, whole): (char, Text, bool)) -> Response {
    let (set, name) = (form.view.set, form.view.set.words.say(name));
    if whole {
        return form.end(right, middle, (Some(sign), name), Look::Bare);
    }
    *right -= 40.0;
    menu::small(form.ui, set, Id::unique(("news", name)), pos2(*right + 22.0, middle), sign, name)
}

/// Its name, and the ways to and from what came before.
fn head(form: &mut Form, state: &State, hand: &mut Hand) {
    let (view, theme, words) = (form.view, form.view.set.theme, form.view.set.words);
    let place =
        form.ui.allocate_space(vec2(form.ui.available_width(), 58.0)).1.with_min_y(form.ui.cursor().top() - 40.0);
    let name = words.say(match hand.place {
        Place::News => TITLE,
        Place::Versions => VERSIONS,
        Place::Note(_) => NOTES,
    });
    let name = view.set.line(name, Theme::text(Face::Title, TEXT_META, theme.foreground), 260.0);
    let (mut right, middle) = (place.right(), place.center().y);
    let left = place.left() + 10.0 + name.size().x;
    form.read(pos2(place.left() + 10.0, middle - name.size().y / 2.0), name, theme.foreground);
    if hand.place != Place::News {
        if form.end(&mut right, middle, (Some(icon::ARROW_LEFT), words.say(RETURN)), Look::Bare).clicked() {
            hand.place = if matches!(hand.place, Place::Note(_)) { Place::Versions } else { Place::News };
        }
        return;
    }
    let wide = |name| view.set.line(words.say(name), Theme::text(Face::Text, TEXT_META, theme.muted), 260.0).size().x;
    let whole = right - left > wide(HISTORY) + wide(READ) + 86.0;
    if state.versions.as_ref().is_some_and(|versions| !versions.is_empty())
        && end(form, &mut right, middle, (icon::HISTORY, HISTORY, whole)).clicked()
    {
        hand.place = Place::Versions;
    }
    if unread(view.store) > 0 && end(form, &mut right, middle, (icon::CHECKS, READ, whole)).clicked() {
        let items = state.items.iter().filter(|item| !item.read).map(|item| item.item.id.clone());
        let ids = items.chain(new(state).map(|note| id(&note.note.version))).collect();
        form.orders.push(read(ids, None));
    }
}

/// What nobody read yet.
fn news(form: &mut Form, state: &State, all: &[ListedNote], hand: &mut Hand) {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    if state.blocked.is_some() {
        form.remark(words.say(BLOCKED), theme.muted);
    } else if state.error.is_some() {
        form.remark(words.say(FAILED), theme.muted);
    }
    let now = form.ui.input(|input| input.time);
    if let Some(note) = new(state) {
        // It is new again, or the core did not hear yet that it was hidden.
        if hand.hidden.as_ref().is_none_or(|(hidden, since)| *hidden != note.note.version || now - since > 1.0) {
            hand.hidden = None;
            note::changes(form, note, all, hand);
        }
    }
    if let Some((version, since)) = hand.hidden.clone() {
        if now - since < BACK {
            form.ui.ctx().request_repaint_after_secs((BACK - (now - since)) as f32);
            let place = card(form, 44.0);
            let said = form.view.set.line(words.say(HIDDEN), Theme::text(Face::Text, TEXT_BODY, theme.muted), 300.0);
            form.read(pos2(place.left() + PAD, place.center().y - said.size().y / 2.0), said, theme.muted);
            let mut right = place.right() - 6.0;
            if form.end(&mut right, place.center().y, (None, words.say(UNDO)), Look::Bare).clicked() {
                form.orders.push(read(vec![id(&version)], Some(true)));
                hand.hidden = None;
            }
        } else {
            hand.hidden = None;
        }
    }
    state.items.iter().filter(|item| !item.read).for_each(|item| message(form, item, hand));
}

/// The ground of one of them, apart from the next.
fn card(form: &mut Form, tall: f32) -> Rect {
    let place = form.ui.allocate_space(vec2(form.ui.available_width(), tall + 4.0)).1;
    let place = place.with_max_y(place.top() + tall);
    form.ui.painter().rect_filled(place, RADIUS_LG, form.view.set.theme.card);
    place
}

/// A message: its title and a line of it, or all of it once it is pressed.
fn message(form: &mut Form, item: &Listed, hand: &mut Hand) {
    let (view, set, theme, words) = (form.view, form.view.set, form.view.set.theme, form.view.set.words);
    let said = item.item.text.get(if words.french { "fr" } else { "en" }).or(item.item.text.get("en"));
    let Some(said) = said else { return };
    let open = hand.open.contains(&item.item.id);
    let wide = form.ui.available_width() - INSET - PAD;
    let title = set.text(&said.title, Theme::text(Face::Title, TEXT_HEAD, theme.foreground), wide - 20.0);
    let body = Theme::text(Face::Text, TEXT_BODY, if open { theme.foreground } else { theme.muted });
    let body = if open {
        set.text(&said.body, body, wide)
    } else {
        set.line(said.body.lines().collect::<Vec<_>>().join(" "), body, wide)
    };
    let url = item.item.url.as_ref().filter(|url| open && url.starts_with("https://"));
    let tall = PAD * 2.0 + 28.0 + title.size().y + 6.0 + body.size().y + if url.is_some() { 36.0 } else { 0.0 };
    let place = card(form, tall);
    let ground = Id::unique(("message", &item.item.id));
    let pressed = press(form.ui, ground, place, &said.title, Look::Bare, theme);
    form.ui.ctx().accesskit_node_builder(pressed.id, |node| {
        node.set_description(&*said.body);
        node.set_expanded(open);
    });
    if pressed.clicked() {
        flip(&mut hand.open, &item.item.id);
    }
    let kind = moment(&item.item.at).map(|at| words.ago(at)).unwrap_or_default();
    let kind = set.line(format!("Boite  {kind}"), Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let mark = set.icon(icon::BELL, 13.0, theme.muted);
    let line = place.top() + PAD + 8.0;
    form.ui.painter().galley(pos2(place.left() + PAD, line - mark.size().y / 2.0), mark, theme.muted);
    form.ui.painter().galley(pos2(place.left() + INSET, line - kind.size().y / 2.0), kind, theme.muted);
    let name = format!("{}: {}", words.say(DISMISS), said.title);
    if icon_button(form.ui, view.set, pos2(place.right() - 20.0, line), icon::CLOSE, 14.0, &name, true) {
        form.orders.push(read(vec![item.item.id.clone()], None));
    }
    let top = place.top() + PAD + 28.0;
    let under = top + title.size().y + 6.0;
    form.ui.painter().galley(pos2(place.left() + INSET, top), title, theme.foreground);
    let end = under + body.size().y;
    form.ui.painter().galley(pos2(place.left() + INSET, under), body, theme.foreground);
    if let Some(url) = url {
        let wide = crate::form::button_wide(set, words.say(MORE));
        let button = Rect::from_min_size(pos2(place.left() + INSET, end + 8.0), vec2(wide, 28.0));
        if crate::form::button(form.ui, set, button, (&item.item.id, words.say(MORE)), Look::Outline) {
            form.orders.push(Order::Visit(url.clone()));
        }
    }
}

fn flip(set: &mut HashSet<String>, id: &str) {
    if !set.remove(id) {
        set.insert(id.into());
    }
}
