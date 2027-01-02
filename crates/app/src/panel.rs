//! The panel beside a conversation: its agents, its files, its browser, each in a tab, and which of them were open.

mod agents;
mod aim;
pub mod apps;
mod browser;
mod card;
mod changes;
mod coordination;
mod council;
mod cover;
mod design;
mod desk;
mod devices;
mod file;
mod files;
mod float;
mod frame;
mod graph;
mod incidents;
mod layout;
mod letters;
mod lost;
mod offered;
mod page;
mod screens;
mod site;
mod strip;
mod switcher;
pub mod tasks;
mod trace;
mod unsent;
mod window;

pub use agents::{is_live, progress, said::run_error};
pub use aim::{Brought, brings};
use browser::Film;
pub use coordination::{Linked, is_cut};
pub use design::{DESIGN, page as design_page, state as design_state};
pub use file::{SAVE, Saving, Typed, bring, is_in_file, saves};
pub use graph::{Goes, ink, phases};
use layout::Tabs;
pub use layout::{Layout, Wish};
pub use page::{dropped, takes};
pub use screens::{Keys, Played};
pub use strip::front;
use switcher::Switcher;
pub use unsent::Asides;

use crate::{
    incidents::INCIDENTS,
    link::Link,
    store::{News, Store},
    texts::{ACTIVITY, BROWSER, CHANGES, COUNCIL, CREW_OF, TASKS, Text, UNTITLED_PAGE},
    theme::icon,
    words::Words,
};
use api::{Method, PanelAppId, Problem, ThreadId};
use client::Told;
use egui::{Context, Key, Rect, Ui};
use serde::{Deserialize, Serialize};
use std::any::Any;

pub const EXPLORER: Text = Text("Files", "Fichiers");
pub const MESSAGES: Text = Text("Messages", "Messages");
pub const TRACE: Text = Text("Processes", "Processus");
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
    Incidents,
    /// The phones and the emulators.
    Devices,
    /// The program that the agent runs on a screen of its own.
    Screen,
    /// What a mochi does, and what it is.
    Desk,
    Card,
    /// A page of a person's own browser, by the name of its tab. Without a name, a new one.
    Site(String),
    /// A small page that an agent keeps for the person.
    App(PanelAppId),
    /// The canvas of the designs of the project.
    Design,
}

impl Surface {
    /// Those the launcher offers.
    const OFFERED: &'static [Self] = &[
        Self::Agents,
        Self::Messages,
        Self::Browser,
        Self::Design,
        Self::Devices,
        Self::Screen,
        Self::Changes,
        Self::Files,
        Self::Tasks,
        Self::Incidents,
        Self::Trace,
        Self::Council,
    ];

    /// Its icon, its name and the letter that opens it from the launcher.
    pub fn card(&self, words: &Words) -> (char, String, Option<Key>) {
        let (icon, name, key) = match self {
            Self::Agents => (icon::CREW, words.say(CREW_OF), Key::A),
            Self::Changes => (icon::COMPARE, words.say(CHANGES), Key::C),
            Self::Files => (icon::TREE, words.say(EXPLORER), Key::F),
            Self::File(path) => {
                return (icon::FILE, path.rsplit(['/', '\\']).next().unwrap_or(path).into(), None);
            }
            Self::Browser => (icon::GLOBE, words.say(BROWSER), Key::B),
            Self::Tasks => (icon::LIST_CHECKS, words.say(TASKS), Key::K),
            Self::Window => {
                return (icon::MONITOR, words.say(Text("Window", "Fenêtre")).into(), None);
            }
            Self::Messages => (icon::LETTER, words.say(MESSAGES), Key::M),
            Self::Council => (icon::COUNCIL, words.say(COUNCIL), Key::O),
            Self::Incidents => (icon::SIREN, words.say(INCIDENTS), Key::I),
            Self::Trace => (icon::CPU, words.say(TRACE), Key::T),
            Self::Devices => (icon::PHONE, words.say(Text("Device", "Appareil")), Key::D),
            Self::Screen => (icon::MONITOR, words.say(Text("Screen", "Écran")), Key::S),
            Self::Desk | Self::Card => return (icon::LAMP, words.say(Text("Desk", "Bureau")).into(), None),
            Self::App(_) => return (icon::BLOCKS, words.say(apps::APP).into(), None),
            Self::Design => return (icon::PALETTE, words.say(DESIGN).into(), None),
            Self::Site(page) => {
                let name = if page.is_empty() { site::OWN } else { UNTITLED_PAGE };
                return (icon::GLOBE, words.say(name).into(), None);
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

    /// Whether it is what a mochi does, or what it is.
    fn is_desk(&self) -> bool {
        matches!(self, Self::Desk | Self::Card)
    }

    /// The one of the list it belongs to: a file is one of the files.
    fn listed(&self) -> Self {
        match self {
            Self::Card => Self::Desk,
            Self::File(_) => Self::Files,
            Self::Site(_) => Self::Site(String::new()),
            _ => self.clone(),
        }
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
            Self::Incidents => Box::<incidents::Incidents>::default(),
            Self::Trace => Box::<trace::Trace>::default(),
            Self::Devices => Box::<devices::Devices>::default(),
            Self::Screen => Box::<screens::Screens>::default(),
            Self::Desk => Box::<desk::Desk>::default(),
            Self::Card => Box::<card::Card>::default(),
            Self::Site(page) => Box::new(site::Own::of(page.clone())),
            Self::App(id) => Box::new(apps::App::of(*id)),
            Self::Design => Box::<design::Design>::default(),
        }
    }
}

/// Whether the keyboard is in a page, on a device or on a screen, which has every key.
pub fn is_in_page(ctx: &Context) -> bool {
    browser::is_in_page(ctx) || devices::is_in_screen(ctx) || screens::is_on_screen(ctx)
}

/// What a surface does: it asks for its data once it is in view, and draws what came.
trait Pane: Any {
    /// Asks for all it shows: when it comes in view, and when the core was away.
    fn ask(&mut self, asks: &Asks);
    /// An event that one of the surfaces follows.
    fn told(&mut self, _: &Told, _: &Asks) {}
    /// Goes to this place in it.
    fn aim(&mut self, _: &str, _: &Asks) {}
    /// The page of ours that it has the system draw.
    fn page(&self) -> Option<String> {
        None
    }
    /// Whether its answers come to it behind another one too, where its page waits for them.
    fn is_patient(&self) -> bool {
        false
    }
    /// What that page said.
    fn said(&mut self, _: &str, _: &Asks) {}
    /// How the panel was left, before each frame.
    fn heed(&mut self, _: &Layout) {}
    /// It is behind another, or nobody sees the window: what comes by itself stops until it asks again.
    fn leave(&mut self) {}
    /// Whether it has a line of its own in the strip, under the tabs or beside them.
    fn has_head(&self, _: &crate::app::View) -> bool {
        false
    }
    /// Draws that line, in the room the strip leaves it.
    fn head(&mut self, _: &mut Ui, _: &crate::app::View, _: Rect, _: &mut Vec<crate::app::Order>) {}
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

    /// The same for what is asked again whenever it changes, about `what` here: see [`Link::latest`].
    fn latest<P: Pane, M: Method>(
        &self,
        what: impl std::fmt::Display,
        params: M::Params,
        then: impl FnOnce(&mut P, Result<M::Answer, String>, &Asks) + Send + 'static,
    ) {
        let heard = self.heard(then);
        let answered = move |answer: Result<_, Problem>| heard(answer.map_err(|problem| problem.message));
        self.link.latest::<M>(format!("{} {what}", self.thread), params, answered);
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

    /// Does what waits for somebody or something else.
    fn later<P: Pane, T: Send + 'static, F: Future<Output = T>>(
        &self,
        job: impl FnOnce() -> F + crate::tasks::Goes,
        then: impl FnOnce(&mut P, T, &Asks) + Send + 'static,
    ) {
        let heard = self.heard(then);
        self.link.later(move || async move { heard(job().await) });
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
    turned: Option<frame::Turned>,
    grown: bool,
    /// The width it showed when the room beside it last grew: the conversation has what the window gained.
    hold: Option<f32>,
    /// The most it could be in the last frame it stood beside the page.
    room: Option<f32>,
    float: float::Float,
    /// The launcher was asked for, so it takes the keyboard: its letters are not for the box.
    called: bool,
    switcher: Switcher,
    /// How many tabs there were and which was in front, once that one was brought in view.
    brought: Option<(usize, usize)>,
    /// Nobody sees the window.
    rests: bool,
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
        // The other side of the tab of a mochi is as it was when a person comes back to it.
        let has_desk = tabs.iter().any(Surface::is_desk);
        self.panes.retain(|(surface, _)| tabs.contains(surface) || has_desk && surface.is_desk());
    }

    /// What brings the box in view when the panel lies over it.
    pub fn steps_aside(&self) -> Option<Wish> {
        if self.over { Some(Wish::Toggle) } else { self.grown.then_some(Wish::Grow) }
    }

    /// Has what is in front ask for its data again.
    pub fn again(&mut self) {
        self.asked = None;
    }

    /// Has what is in front stop while nobody sees the window, and ask anew once somebody does.
    pub fn rest(&mut self, rests: bool) {
        if rests && !self.rests {
            self.leave();
        }
        self.rests = rests;
    }

    /// What was in front is no longer.
    fn leave(&mut self) {
        let was = self.asked.take();
        let was = self.panes.iter_mut().find(|(surface, _)| Some(surface) == was.as_ref());
        was.into_iter().for_each(|(_, pane)| pane.leave());
    }

    pub fn hear(&mut self, (link, store): (&Link, &Store), Heard { thread, of, then }: Heard) {
        // One that went behind another asks again when it comes back.
        let (is_here, front) = (Some(thread) == self.thread, self.asked.as_ref() == Some(&of));
        let waits = |pane: &dyn Pane| is_here && (front || pane.is_patient());
        if let Some((of, pane)) = self.panes.iter_mut().find(|(surface, pane)| *surface == of && waits(&**pane)) {
            let pane: &mut dyn Any = &mut **pane;
            then(pane, &Asks { link, store, thread, of });
        }
    }

    /// Whether a tab here has this page.
    pub fn has_page(&self, layout: &Layout, page: &str) -> bool {
        let tabs = self.thread.and_then(|thread| layout.tabs(thread));
        let has = |surface: &Surface| tabs.is_some_and(|tabs| tabs.surfaces.contains(surface));
        self.panes.iter().any(|(surface, pane)| pane.page().is_some_and(|own| own == page) && has(surface))
    }

    pub fn said(&mut self, (link, store): (&Link, &Store), page: &str, said: &str) {
        let Some(thread) = self.thread else { return };
        let mut panes = self.panes.iter_mut();
        if let Some((of, pane)) = panes.find(|(_, pane)| pane.page().is_some_and(|own| own == page)) {
            pane.said(said, &Asks { link, store, thread, of });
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
