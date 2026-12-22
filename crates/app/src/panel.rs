//! The panel beside a conversation: its agents, its files, its browser, each in a tab, and which of them were open.

mod agents;
mod browser;
mod card;
mod changes;
mod council;
mod desk;
mod file;
mod files;
mod frame;
mod letters;
mod page;
mod tasks;
mod trace;
mod window;

use crate::{
    link::Link,
    store::{News, Store},
    texts::{ACTIVITY, Text},
    theme::icon,
    words::Words,
};
use api::{Method, ThreadId};
use client::Told;
use egui::{Key, Ui};
use serde::{Deserialize, Serialize};
use std::any::Any;

const WIDE: f32 = 420.0;
/// The narrowest it is, and the narrowest a conversation is beside it: with less, it goes over the conversation.
const LEAST: f32 = 300.0;
const BESIDE: f32 = 360.0;
/// Of how many conversations the tabs are remembered.
const MOST: usize = 100;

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
            Self::Agents => (icon::BOT, words.crew_of(), Key::A),
            Self::Changes => (icon::COMPARE, words.changed_files(), Key::C),
            Self::Files => (icon::TREE, words.explorer(), Key::F),
            Self::File(path) => return (icon::FILE, path.rsplit(['/', '\\']).next().unwrap_or(path).into(), None),
            Self::Browser => (icon::GLOBE, words.browser(), Key::B),
            Self::Tasks => (icon::CIRCLE_CHECK, words.tasks(), Key::K),
            Self::Window => return (icon::MONITOR, words.say(Text("Window", "Fenêtre")).into(), None),
            Self::Messages => (icon::LETTER, words.messages(), Key::M),
            Self::Council => (icon::COUNCIL, words.council(), Key::O),
            Self::Trace => (icon::CPU, words.trace(), Key::T),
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
            Self::Agents | Self::Changes | Self::Files | Self::File(_) | Self::Tasks => {
                let (icon, name, _) = self.card(words);
                (icon, name)
            }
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
        self.link.ask::<M>(params, move |answer| heard(read(answer.map_err(|problem| problem.message))));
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

/// How the panel was left: how wide, and with which tabs in each conversation, the last one shown at the end.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    wide: f32,
    of: Vec<(ThreadId, Tabs)>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Tabs {
    open: bool,
    surfaces: Vec<Surface>,
    /// The one in front. After the last one, the launcher.
    at: usize,
}

impl Default for Layout {
    fn default() -> Self {
        Self { wide: WIDE, of: Vec::new() }
    }
}

impl Layout {
    fn tabs(&self, thread: ThreadId) -> Option<&Tabs> {
        self.of.iter().find(|(of, _)| *of == thread).map(|(_, tabs)| tabs)
    }

    pub fn is_open(&self, thread: ThreadId) -> bool {
        self.tabs(thread).is_some_and(|tabs| tabs.open)
    }

    pub fn shows(&self, thread: ThreadId, surface: &Surface) -> bool {
        self.tabs(thread).is_some_and(|tabs| tabs.open && tabs.front() == Some(surface))
    }

    fn change(&mut self, thread: ThreadId, wish: Wish) {
        let known = self.of.iter().position(|(of, _)| *of == thread).map(|at| self.of.remove(at));
        let (_, mut tabs) = known.unwrap_or_else(|| (thread, Tabs::default()));
        tabs.change(wish);
        self.of.push((thread, tabs));
        self.of.drain(..self.of.len().saturating_sub(MOST));
    }
}

impl Tabs {
    fn front(&self) -> Option<&Surface> {
        self.surfaces.get(self.at)
    }

    fn change(&mut self, wish: Wish) {
        match wish {
            Wish::Toggle => self.open = !self.open,
            Wish::Key(surface) if self.open && self.front() == Some(&surface) => self.open = false,
            Wish::Key(surface) | Wish::Show(surface) => {
                self.open = true;
                self.at = self.surfaces.iter().position(|one| *one == surface).unwrap_or_else(|| {
                    self.surfaces.push(surface);
                    self.surfaces.len() - 1
                });
            }
            Wish::Launch => (self.open, self.at) = (true, self.surfaces.len()),
            Wish::Close(tab) if tab < self.surfaces.len() => {
                self.surfaces.remove(tab);
                if self.at > tab || self.at == self.surfaces.len() {
                    self.at = self.at.saturating_sub(1);
                }
                self.open = !self.surfaces.is_empty();
            }
            Wish::Shut if self.at < self.surfaces.len() => self.change(Wish::Close(self.at)),
            Wish::Close(_) | Wish::Shut => self.open = false,
            Wish::Grow | Wish::Flip(_) => {}
        }
    }
}

/// What a person wants of the panel.
#[derive(Clone, Debug)]
pub enum Wish {
    Toggle,
    Show(Surface),
    /// The same by its key, which puts away what is in front already.
    Key(Surface),
    Launch,
    Close(usize),
    /// Closes the one in front.
    Shut,
    /// All of the page for it, or its own side again.
    Grow,
    /// Opens or closes a part of what is in front.
    Flip(String),
}

#[derive(Default)]
pub struct Panel {
    thread: Option<ThreadId>,
    panes: Vec<(Surface, Box<dyn Pane>)>,
    /// The surface in front that asked for its data.
    asked: Option<Surface>,
    grown: bool,
    /// The launcher was asked for, so it takes the keyboard: its letters are not for the box.
    called: bool,
    /// It lies over the conversation, for want of room.
    pub over: bool,
}

impl Panel {
    pub fn grant(&mut self, wish: Wish, layout: &mut Layout, on: (&Link, &Store), thread: ThreadId) {
        match &wish {
            Wish::Grow => self.grown = !self.grown,
            Wish::Launch | Wish::Toggle => self.called = true,
            Wish::Flip(key) => self.front(on, |pane, asks| pane.flip(key, asks)),
            _ => {}
        }
        layout.change(thread, wish);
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
        let (Some(front), Some(thread)) = (&self.asked, self.thread) else { return };
        if let Some((of, pane)) = self.panes.iter_mut().find(|(surface, _)| surface == front) {
            what(&mut **pane, &Asks { link, store, thread, of });
        }
    }
}

/// Whether a surface follows this event, which nothing else in the window does.
pub fn follows(told: &Told) -> bool {
    told.is::<api::workflows::Changed>()
        || told.is::<api::todos::Updated>()
        || told.is::<api::browser::Changed>()
        || told.is::<api::windows::Changed>()
        || told.is::<api::talk::Changed>()
        || told.is::<api::council::Changed>()
        || told.is::<api::trace::Started>()
        || told.is::<api::trace::Exited>()
}

/// The surface that an agent wants a person to see with this event, and where.
pub fn brings(told: &Told) -> Option<(ThreadId, Surface)> {
    let changed = told.is::<api::windows::Changed>().then(|| told.read::<api::windows::Changed>().ok()).flatten()?;
    changed.watch.map(|_| (changed.thread_id, Surface::Window))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_opens_a_surface_and_puts_it_away() {
        let mut tabs = Tabs::default();
        for wish in [Wish::Key(Surface::Files), Wish::Key(Surface::Changes), Wish::Key(Surface::Files)] {
            tabs.change(wish);
        }
        assert_eq!((tabs.open, tabs.at, tabs.surfaces.len()), (true, 0, 2), "a surface has one tab");
        tabs.change(Wish::Key(Surface::Files));
        assert!(!tabs.open);
        tabs.change(Wish::Toggle);
        assert_eq!((tabs.open, tabs.front()), (true, Some(&Surface::Files)), "it opens as it was left");
        tabs.change(Wish::Show(Surface::Changes));
        tabs.change(Wish::Close(1));
        assert_eq!(tabs.front(), Some(&Surface::Files), "the one before the one that closes comes in front");
        tabs.change(Wish::Close(0));
        assert!(!tabs.open);
    }
}
