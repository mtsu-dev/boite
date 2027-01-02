//! What this agent and those of other conversations wrote to each other: a part for each of them, the last that wrote
//! first. Over them, whom it is linked with.

use super::{
    Asks, Pane, Wish,
    coordination::{self, Asked, LINKED, Linked, UNLINKED},
    page::{self, Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, Shown, View},
    menu,
    texts::{PAUSED, RECEIVED, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    letters::{End, Letter, Mode},
    talk::{Changed, Config, Configure, ConfigureParams, Directory, DirectoryParams, Get, ListContacts, Talk},
    threads::ThreadParams,
};
use client::Told;
use egui::{Id, Rect, Ui, UiBuilder, pos2};

const NO_LETTERS: Text = Text(
    "No message with another agent yet. When agents of other conversations write to this one, it shows here.",
    "Aucun message avec un autre agent pour le moment. Quand des agents d'autres conversations écrivent à celle-ci, cela s'affiche ici.",
);
const UNREACHED: Text = Text(
    "Linked conversations is Off for this conversation: other agents cannot find, read or write to it.",
    "Les Conversations liées sont désactivées pour cette conversation : les autres agents ne peuvent ni la trouver, ni la lire, ni lui écrire.",
);
const SENT_TO: Text = Text("Sent to", "Envoyé à");
const ONE_OTHER: Text = Text("1 discussion", "1 discussion");
const OTHERS: Text = Text("{} discussions", "{} discussions");
const SALON: Text = Text("Council \u{b7} {}", "Conseil \u{b7} {}");
/// What the page has done by a name, beside what it opens.
const KEEP: &str = "keep who it is linked with";
const CONTACTS: &str = "read the contacts";
const SET: &str = "set who it is linked with";

/// A conversation this one writes with, and what went between them: true for what was sent.
struct Other<'a> {
    thread: &'a End,
    title: &'a str,
    letters: Vec<(&'a Letter, bool)>,
}

/// Those it writes with, the last that wrote first.
fn others(talk: &Talk) -> Vec<Other<'_>> {
    let mut others: Vec<Other> = Vec::new();
    for letter in talk.messages.iter().rev().map(|seen| &seen.letter) {
        let mine = letter.from.thread_id == talk.own.thread_id;
        let (other, title) =
            if mine { (&letter.to.thread_id, &letter.to_title) } else { (&letter.from.thread_id, &letter.from.title) };
        match others.iter_mut().find(|known| known.thread == other) {
            Some(known) => known.letters.push((letter, mine)),
            None => others.push(Other { thread: other, title, letters: vec![(letter, mine)] }),
        }
    }
    others
}

/// The title of the other, in the language of the window: the core has the one of a council in English.
fn called(words: &Words, title: &str, mut ids: impl Iterator<Item = impl AsRef<str>>) -> String {
    match title.strip_prefix("Council \u{b7} ").filter(|_| ids.any(|id| id.as_ref().starts_with("council:"))) {
        Some(topic) => words.fill(SALON, topic),
        None => title.into(),
    }
}

#[derive(Default)]
pub struct Letters {
    page: Page,
    revision: u64,
    talk: Option<Result<Talk, String>>,
    /// How many it writes with.
    others: usize,
    /// The settings as the core has them, which are not yet those that show while it is told.
    known: Option<Config>,
    /// Changes that the core has not answered.
    kept: usize,
    contacts: Option<Result<Directory, String>>,
    /// The contacts are on their way.
    is_reading: bool,
    /// Why the core did not take the last change.
    refused: Option<String>,
    /// A line of the page asked for the settings.
    opens: bool,
}

impl Letters {
    fn read(asks: &Asks) {
        asks.latest::<Self, Get>("", ThreadParams { thread_id: asks.thread }, |pane, talk, _| {
            pane.hear(talk);
        });
    }

    fn hear(&mut self, talk: Result<Talk, String>) {
        self.known = talk.as_ref().ok().map(|talk| talk.config.clone());
        self.others = talk.as_ref().map_or(0, |talk| others(talk).len());
        self.talk = Some(talk);
        self.revision += 1;
    }

    fn contacts(&mut self, asks: &Asks) {
        self.is_reading = true;
        let params = DirectoryParams { thread_id: asks.thread, address: None };
        asks.ask::<Self, ListContacts>(params, |pane, contacts, _| {
            (pane.contacts, pane.is_reading) = (Some(contacts), false);
        });
    }

    /// Has the core keep the settings as they are shown. When it refuses, they show again as it has them.
    fn keep(&mut self, asks: &Asks) {
        let Some(Ok(Talk { config, .. })) = &self.talk else { return };
        let params = ConfigureParams { thread_id: asks.thread, config: config.clone() };
        self.refused = None;
        self.kept += 1;
        asks.ask::<Self, Configure>(params, |pane, talk, asks| {
            pane.kept = pane.kept.saturating_sub(1);
            pane.revision += 1;
            match talk {
                // The answer to an earlier change does not undo the one after it.
                Ok(talk) if pane.kept == 0 => {
                    pane.hear(Ok(talk));
                    pane.contacts(asks);
                }
                Ok(talk) => pane.known = Some(talk.config),
                Err(problem) => {
                    pane.refused = Some(problem);
                    if let (Some(Ok(talk)), Some(known)) = (&mut pane.talk, &pane.known) {
                        talk.config = known.clone();
                    }
                }
            }
        });
    }

    /// How many it writes with, how it is linked, and the way to its settings.
    fn top(&self, ui: &Ui, view: &View, place: Rect, linked: &mut Linked) {
        let (set, words, theme) = (view.set, view.set.words, view.set.theme);
        let Some(Ok(talk)) = &self.talk else { return };
        let (middle, mut right) = (place.center().y, place.right() - 16.0);
        let id = Id::unique("settings of the letters");
        let pressed = menu::small(ui, set, id, pos2(right, middle), icon::GEAR, words.say(LINKED));
        ui.ctx().accesskit_node_builder(id, |node| node.set_expanded(linked.is_open));
        linked.is_open ^= pressed.clicked();
        right -= 24.0;
        let is_off = talk.config.mode == Mode::Off;
        let state = if is_off { Some(UNLINKED) } else { coordination::is_cut(talk).then_some(PAUSED) };
        if let Some(state) = state {
            right = page::chip(ui, set, pos2(right, middle), words.say(state)) - 8.0;
        }
        let said = match self.others {
            0 => return,
            1 => words.say(ONE_OTHER).to_owned(),
            count => words.fill(OTHERS, count),
        };
        let said = set.line(said, Theme::text(Face::Text, TEXT_META, theme.muted), right - place.left() - 8.0);
        ui.painter().galley(pos2(place.left(), middle - said.size().y / 2.0), said, theme.muted);
    }

    /// The settings, when they are open. Gives where they end.
    fn settings(&mut self, ui: &mut Ui, view: &View, place: Rect, linked: &mut Linked, orders: &mut Vec<Order>) -> f32 {
        let Some(Ok(talk)) = self.talk.as_mut().filter(|_| linked.is_open) else { return place.top() };
        if talk.config.mode != Mode::Off && self.contacts.is_none() && !self.is_reading {
            orders.push(Order::Panel(Wish::Flip(CONTACTS.into())));
        }
        let told = coordination::Told {
            talk,
            contacts: self.contacts.as_ref().filter(|_| !self.is_reading),
            refused: self.refused.as_deref(),
            is_asked: self.kept > 0,
        };
        let (bottom, asked) = linked.show(ui, view, place, &told, orders);
        match asked {
            Some(Asked::Keep(config)) => {
                talk.config = config;
                self.revision += 1;
                orders.push(Order::Panel(Wish::Flip(KEEP.into())));
            }
            Some(Asked::Contacts) => orders.push(Order::Panel(Wish::Flip(CONTACTS.into()))),
            None => {}
        }
        bottom
    }
}

/// The letters, by who they went to or came from.
fn list(rows: &mut Rows, view: &View, talk: &Talk) {
    let (words, theme) = (view.set.words, view.set.theme);
    for Other { thread, title, letters } in others(talk) {
        let title = called(words, title, letters.iter().map(|(letter, _)| &letter.id));
        if !rows.section(&title, letters.len()) {
            continue;
        }
        let here = thread.thread().filter(|id| view.store.thread(*id).is_some());
        for (letter, mine) in letters {
            let (mark, way) =
                if mine { (icon::ARROW_UP, words.say(SENT_TO)) } else { (icon::ARROW_DOWN, words.say(RECEIVED)) };
            rows.row(Row {
                mark: Some(Mark::Icon(mark, theme.muted)),
                title: way.into(),
                after: title.clone(),
                end: words.ago(letter.created_at),
                order: here.map(|id| Order::Show(Shown::Thread(id))),
                tip: format!("{way} {title}, {}", words.moment(letter.created_at)),
                ..Row::default()
            });
            rows.quote(&letter.id, way, &letter.text);
        }
    }
}

impl Pane for Letters {
    fn ask(&mut self, asks: &Asks) {
        // What was asked while another surface was in front has no answer here.
        (self.kept, self.is_reading) = (0, false);
        Self::read(asks);
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if told.read::<Changed>().is_ok_and(|changed| changed.thread_id == asks.thread) {
            // The answer to a change says all of it.
            if self.kept == 0 {
                Self::read(asks);
            }
        }
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        match key {
            KEEP => self.keep(asks),
            CONTACTS => self.contacts(asks),
            SET => self.opens = true,
            _ => self.page.flip(key),
        }
    }

    fn has_head(&self, view: &View) -> bool {
        view.mochi().is_none()
    }

    fn head(&mut self, ui: &mut Ui, view: &View, room: Rect, _: &mut Vec<Order>) {
        let Some(thread) = view.shown.thread() else { return };
        let mut linked = Linked::of(ui, thread);
        self.top(ui, view, room, &mut linked);
        linked.stay(ui, thread);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let mut below = ui.max_rect();
        // A mochi is reached by its own rules.
        if let Some(thread) = view.shown.thread().filter(|_| view.mochi().is_none()) {
            let mut linked = Linked::of(ui, thread);
            linked.is_open |= std::mem::take(&mut self.opens);
            below.min.y = self.settings(ui, view, below, &mut linked, orders);
            linked.stay(ui, thread);
        }
        if let Some(Ok(talk)) =
            self.talk.as_ref().filter(|talk| talk.as_ref().is_ok_and(|talk| talk.messages.is_empty()))
        {
            let (words, is_off) = (view.set.words, talk.config.mode == Mode::Off);
            let said = words.say(if is_off { UNREACHED } else { NO_LETTERS });
            if page::nothing(ui, view.set, below, (icon::MESSAGES, said), is_off.then(|| words.say(LINKED))) {
                orders.push(Order::Panel(Wish::Flip(SET.into())));
            }
            return;
        }
        ui.scope_builder(UiBuilder::new().max_rect(below), |ui| {
            self.page.show(ui, view, self.revision, orders, |rows| match &self.talk {
                Some(Ok(talk)) => list(rows, view, talk),
                other => rows.missing(other.as_ref().and_then(|talk| talk.as_ref().err())),
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_council_is_called_so_in_the_language_of_the_window() {
        let called = |locale: &str, title: &str, id: &str| called(Words::of(locale), title, [id].iter());
        assert_eq!(called("fr", "Council \u{b7} Review the plan", "council:1"), "Conseil \u{b7} Review the plan");
        assert_eq!(called("en", "Council \u{b7} Review the plan", "council:1"), "Council \u{b7} Review the plan");
        // A person called that one so.
        assert_eq!(called("fr", "Council \u{b7} Review the plan", "ltr_1"), "Council \u{b7} Review the plan");
    }
}
