//! The panel beside a conversation: its agents, its files, its browser, each in a tab, and which of them were open.

mod agents;
mod aim;
mod browser;
mod card;
mod changes;
mod council;
mod desk;
mod file;
mod files;
mod float;
mod frame;
mod layout;
mod letters;
mod offered;
mod page;
mod strip;
mod switcher;
pub mod tasks;
mod trace;
mod window;

pub use aim::brings;
pub use browser::is_in_page;
pub use file::{SAVE, Saving, Typed, is_in_file, saves};
use layout::Tabs;
pub use layout::{Layout, Wish};
pub use page::dropped;
use switcher::Switcher;

use crate::{
    link::Link,
    store::{News, Store},
    texts::{ACTIVITY, BROWSER, CHANGES, COUNCIL, CREW_OF, TASKS, Text},
    theme::icon,
    words::Words,
};
use api::{Method, ThreadId};
use client::Told;
use egui::{Key, Ui};
use serde::{Deserialize, Serialize};
use std::any::Any;

pub const EXPLORER: Text = Text("Files", "Fichiers");
const MESSAGES: Text = Text("Messages", "Messages");
const TRACE: Text = Text("Processes", "Processus");
const WIDE: f32 = 420.0;
/// The narrowest it is, and the narrowest a conversation is beside it: with less, it goes over the conversation.
const LEAST: f32 = 300.0;
const BESIDE: f32 = 452.0;

/// What a tab shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Surface {
    Agents,
    Changes,
    Files,
    /// One of the project, by its path in it.
    File(String),
    Browser,
    Tasks,
    /// The one of the system that an agent opened here.
    Window,
    Messages,
    Council,
    Trace,
    /// What a mochi does, and what it is.
    Desk,
    Card,
}

impl Surface {
    /// Those the launcher offers.
    const OFFERED: [Self; 8] = [
        Self::Changes,
        Self::Files,
        Self::Browser,
        Self::Agents,
        Self::Tasks,
        Self::Messages,
        Self::Council,
        Self::Trace,
    ];

    /// Its icon, its name and the letter that opens it from the launcher.
    pub fn card(&self, words: &Words) -> (char, String, Option<Key>) {
        let (icon, name, key) = match self {
            Self::Agents => (icon::BOT, words.say(CREW_OF), Key::A),
            Self::Changes => (icon::COMPARE, words.say(CHANGES), Key::C),
            Self::Files => (icon::TREE, words.say(EXPLORER), Key::F),
            Self::File(path) => {
                return (icon::FILE, path.rsplit(['/', '\\']).next().unwrap_or(path).into(), None);
            }
            Self::Browser => (icon::GLOBE, words.say(BROWSER), Key::B),
            Self::Tasks => (icon::CIRCLE_CHECK, words.say(TASKS), Key::K),
            Self::Window => {
                return (icon::MONITOR, words.say(Text("Window", "Fenêtre")).into(), None);
            }
            Self::Messages => (icon::LETTER, words.say(MESSAGES), Key::M),
            Self::Council => (icon::COUNCIL, words.say(COUNCIL), Key::O),
            Self::Trace => (icon::CPU, words.say(TRACE), Key::T),
            Self::Desk | Self::Card => {
                let (icon, name) = self.door(words);
                return (icon, name, None);
            }
        };
        (icon, name.into(), Some(key))
    }

    /// Its icon and its name over the conversation of a mochi.
    pub fn door(&self, words: &Words) -> (char, String) {
        match self {
            Self::Desk => (icon::CLOCK, words.say(ACTIVITY).into()),
            Self::Card => (icon::SLIDERS, words.say(Text("Info", "Sa fiche")).into()),
            Self::Browser => (icon::MONITOR, words.say(Text("Screen", "Son écran")).into()),
            _ => {
                let (icon, name, _) = self.card(words);
                (icon, name)
            }
        }
    }

    /// The one of the list it belongs to: a file is one of the files.
    fn listed(&self) -> Self {
        if let Self::File(_) = self { Self::Files } else { self.clone() }
    }

    fn pane(&self) -> Box<dyn Pane> {
        match self {
            Self::Agents => Box::<agents::Agents>::default(),
            Self::Changes => Box::<changes::Changes>::default(),
            Self::Files => Box::<files::Files>::default(),
            Self::File(path) => Box::new(file::File::of(path.clone())),
            Self::Browser => Box::<browser::Browser>::default(),
            Self::Tasks => Box::<tasks::Tasks>::default(),
            Self::Window => Box::<window::Window>::default(),
            Self::Messages => Box::<letters::Letters>::default(),
            Self::Council => Box::<council::Councils>::default(),
            Self::Trace => Box::<trace::Trace>::default(),
            Self::Desk => Box::<desk::Desk>::default(),
            Self::Card => Box::<card::Card>::default(),
        }
    }
}

/// What a surface does: it asks for its data once it is in view, and draws what came.
trait Pane: Any {
    /// Asks for all it shows: when it comes in view, and when the core was away.
    fn ask(&mut self, asks: &Asks);
    /// An event that one of the surfaces follows.
    fn told(&mut self, _: &Told, _: &Asks) {}
    /// Goes to this place in it.
    fn aim(&mut self, _: &str, _: &Asks) {}
    /// How the panel was left, before each frame.
    fn heed(&mut self, _: &Layout) {}
    /// Opens or closes what has this name in it.
    fn flip(&mut self, key: &str, asks: &Asks);
    fn show(&mut self, ui: &mut Ui, view: &crate::app::View, orders: &mut Vec<crate::app::Order>);
}

/// How a surface asks the core about its conversation.
struct Asks<'a> {
    link: &'a Link,
    store: &'a Store,
    thread: ThreadId,
    of: &'a Surface,
}

/// An answer for a surface, which may have closed since it asked.
pub struct Heard {
    thread: ThreadId,
    of: Surface,
    then: Then,
}

type Then = Box<dyn FnOnce(&mut dyn Any, &Asks) + Send>;

impl Asks<'_> {
    fn ask<P: Pane, M: Method>(
        &self,
        params: M::Params,
        then: impl FnOnce(&mut P, Result<M::Answer, String>, &Asks) + Send + 'static,
    ) {
        self.read::<P, M, _>(params, |answer| answer, then);
    }

    /// The same for an answer that takes a while to read, which `read` does away from the window.
    fn read<P: Pane, M: Method, T: Send + 'static>(
        &self,
        params: M::Params,
        read: impl FnOnce(Result<M::Answer, String>) -> T + Send + 'static,
        then: impl FnOnce(&mut P, T, &Asks) + Send + 'static,
    ) {
        let heard = self.heard(then);
        self.link.try_ask::<M>(params, move |answer| heard(read(answer.map_err(|problem| problem.message))));
    }

    /// Does what takes a while on this machine.
    fn aside<P: Pane, T: Send + 'static>(
        &self,
        job: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut P, T, &Asks) + Send + 'static,
    ) {
        let heard = self.heard(then);
        self.link.aside(move || heard(job()));
    }

    fn heard<P: Pane, T: Send + 'static>(
        &self,
        then: impl FnOnce(&mut P, T, &Asks) + Send + 'static,
    ) -> impl FnOnce(T) -> News + Send + 'static {
        let (thread, of) = (self.thread, self.of.clone());
        move |found| {
            let then: Then = Box::new(move |pane, asks| {
                if let Some(pane) = pane.downcast_mut::<P>() {
                    then(pane, found, asks);
                }
            });
            News::Panel(Heard { thread, of, then })
        }
    }
}

#[derive(Default)]
pub struct Panel {
    thread: Option<ThreadId>,
    panes: Vec<(Surface, Box<dyn Pane>)>,
    /// The surface in front that asked for its data.
    asked: Option<Surface>,
    grown: bool,
    float: float::Float,
    /// The launcher was asked for, so it takes the keyboard: its letters are not for the box.
    called: bool,
    switcher: Switcher,
    /// It lies over the conversation, for want of room.
    pub over: bool,
}

impl Panel {
    pub fn grant(&mut self, wish: Wish, layout: &mut Layout, on: (&Link, &Store), thread: ThreadId) {
        let (wish, line) = aim::at_line(wish);
        match &wish {
            Wish::Grow => self.grown = !self.grown,
            Wish::Float => (self.float.on, self.grown) = (!self.float.on, false),
            Wish::Toggle => self.called = true,
            Wish::Flip(key) => self.front(on, |pane, asks| pane.flip(key, asks)),
            _ => {}
        }
        let held = layout.tabs(thread).and_then(|tabs| tabs.holds(&wish, on.1, thread));
        layout.go(thread, held.map_or(wish, Wish::Show), line);
        let tabs = layout.tabs(thread).map(|tabs| &*tabs.surfaces).unwrap_or_default();
        self.panes.retain(|(surface, _)| tabs.contains(surface));
    }

    /// Has what is in front ask for its data again.
    pub fn again(&mut self) {
        self.asked = None;
    }

    pub fn hear(&mut self, (link, store): (&Link, &Store), Heard { thread, of, then }: Heard) {
        // One that went behind another asks again when it comes back.
        let waits = Some(thread) == self.thread && self.asked.as_ref() == Some(&of);
        if let Some((of, pane)) = self.panes.iter_mut().find(|(surface, _)| waits && *surface == of) {
            let pane: &mut dyn Any = &mut **pane;
            then(pane, &Asks { link, store, thread, of });
        }
    }

    pub fn told(&mut self, on: (&Link, &Store), told: &Told) {
        self.front(on, |pane, asks| pane.told(told, asks));
    }

    fn front(&mut self, (link, store): (&Link, &Store), what: impl FnOnce(&mut dyn Pane, &Asks)) {
        let (Some(front), Some(thread)) = (&self.asked, self.thread) else {
            return;
        };
        if let Some((of, pane)) = self.panes.iter_mut().find(|(surface, _)| surface == front) {
            what(&mut **pane, &Asks { link, store, thread, of });
        }
    }
}
