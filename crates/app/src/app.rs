//! The window: where each surface stands, and what follows from what a person does in it.

mod asking;
mod cold;
mod drafting;
mod early;
mod finding;
mod following;
mod frame;
mod having;
mod hearing;
mod keys;
mod opened;
mod orders;
mod regions;
mod telling;
mod view;
mod welcoming;
mod wishes;

pub use following::With;
pub use orders::Order;
pub use view::View;

use wishes::Leaving;

use crate::{
    composer::Composer,
    conversation::Timeline,
    desk::{Desk, Wish, failure::Watch, hold::Hold, sure::Sure, tray::Tray},
    drafts::Unsent,
    experiments::Experiment,
    find,
    folders::Folders,
    forked::Forked,
    imports::Imports,
    incidents::Register,
    kept::{Kept, Language, Tone, UNREADABLE},
    link::Link,
    mochis::{Here, Sheet},
    notices::{self, Looks, Notices},
    pages::{Page, Pages},
    panel::{Panel, Typed},
    pictures::Viewer,
    search::Search,
    shown::Player,
    sidebar::Sidebar,
    store::{News, Request, Store},
    terminal::Drawer,
    theme::{Theme, Worn},
    toasts::Toasts,
    undo::Offer,
    welcome::{Welcome, ask::Census},
    words::Words,
};
use api::{
    ProjectId, ThreadId,
    composer::Queued,
    questions::Question,
    threads::{Remove, ThreadParams},
};
use egui::Context;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
};

/// How many messages a page has.
const PAGE: usize = 40;
const PAGE_BYTES: usize = 128 << 10;

/// What stands beside the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shown {
    #[default]
    Nothing,
    /// A conversation of this project that begins with its first prompt.
    Draft(ProjectId),
    /// Another one of those, or one of no project.
    Unsent(Unsent),
    Thread(ThreadId),
    /// What happened in all of them.
    Activity,
    /// What went wrong in the projects.
    Incidents,
    Settings(Page),
}

impl Shown {
    pub const fn thread(self) -> Option<ThreadId> {
        if let Self::Thread(thread) = self { Some(thread) } else { None }
    }

    /// The project of a conversation that is not sent yet, which can have none.
    pub const fn draft(self) -> Option<Option<ProjectId>> {
        match self {
            Self::Draft(project) => Some(Some(project)),
            Self::Unsent(draft) => Some(draft.project),
            _ => None,
        }
    }

    /// The first of a project, or of those that have none.
    pub fn draft_of(project: Option<ProjectId>) -> Self {
        project.map_or(Self::Unsent(Unsent::ANYWHERE), Self::Draft)
    }

    /// Nothing of it is kept.
    const fn is_private(self) -> bool {
        matches!(self, Self::Unsent(Unsent { incognito: true, .. }))
    }
}

pub struct App {
    desk: Desk,
    /// Sees that no frame takes too long.
    watch: Option<Watch>,
    /// What is asked again before it is done.
    sure: Option<Sure>,
    /// What the icon beside the clock is told, and what looks at the computer found.
    wishes: (Sender<Wish>, Receiver<Wish>),
    tray: Option<Tray>,
    hold: Hold,
    /// It started by itself, and nobody asked for it yet.
    hidden: bool,
    /// Closing leaves, or no longer asks.
    leaving: Leaving,
    folder: PathBuf,
    link: Link,
    store: Store,
    words: &'static Words,
    /// The language of the system.
    given: &'static Words,
    shown: Shown,
    /// Where the person was before, and where they came back from.
    past: Vec<Shown>,
    future: Vec<Shown>,
    sidebar: Sidebar,
    /// What it keeps for the next time, as it was last written down.
    written: Kept,
    /// Not when what was there could not be read: it would be lost.
    keeps: bool,
    timeline: Timeline,
    composer: Composer,
    panel: Panel,
    drawer: Drawer,
    /// What covers the conversation of a mochi.
    sheet: Option<Sheet>,
    folders: Option<Folders>,
    imports: Option<Imports>,
    search: Option<Search>,
    /// A picture shown large, and its name.
    looked: Option<Viewer>,
    /// The sound that is heard.
    player: Option<Player>,
    pages: Pages,
    /// The tour, beside the conversation.
    welcome: Option<Welcome>,
    /// The question about what is counted.
    census: Census,
    /// What was sent before the core said which agents it has.
    early: Vec<(Shown, Box<Queued>, bool)>,
    /// The conversation being created is not the one to go to.
    stays: bool,
    /// Whether the last frame left the keyboard in a field that is not the box.
    writes: bool,
    regions: regions::Regions,
    notices: Notices,
    looks: Looks,
    toasts: Toasts,
    /// What goes back to the conversation that the one on screen began in.
    forked: Forked,
    /// What finds words in the conversation on screen.
    find: Option<find::Bar>,
    /// The way back from what was done last, until when it is offered, and whether the person wrote since.
    offered: Option<(Offer, f64, bool)>,
}

impl App {
    /// A window on the core whose data folder this is.
    pub fn new(ctx: &Context, folder: PathBuf, words: &'static Words) -> anyhow::Result<Self> {
        Self::on(ctx, Desk::plain(folder), words)
    }

    /// The same with what this window has of its computer.
    pub fn on(ctx: &Context, desk: Desk, words: &'static Words) -> anyhow::Result<Self> {
        Theme::install(ctx);
        let folder = desk.folder.clone();
        let wake = ctx.clone();
        let (kept, unread) = Kept::read(&folder);
        let mut app = Self {
            link: Link::new(&desk, move || wake.request_repaint())?,
            store: Store::default(),
            words,
            shown: Shown::Nothing,
            past: Vec::new(),
            future: Vec::new(),
            sidebar: Sidebar::new(kept),
            keeps: unread.is_none(),
            written: Kept::default(),
            timeline: Timeline::default(),
            composer: Composer::default(),
            panel: Panel::default(),
            drawer: Drawer::default(),
            sheet: None,
            folders: None,
            imports: None,
            search: None,
            looked: None,
            player: None,
            pages: Pages::default(),
            welcome: None,
            census: Census::default(),
            early: Vec::new(),
            stays: false,
            writes: false,
            regions: regions::Regions::new(),
            notices: Notices::default(),
            looks: Looks::default(),
            toasts: Toasts::default(),
            forked: Forked::default(),
            find: None,
            offered: None,
            given: words,
            watch: None,
            sure: None,
            wishes: channel(),
            tray: None,
            hold: Hold::default(),
            hidden: desk.alone,
            leaving: Leaving::default(),
            folder,
            desk,
        };
        app.store.shells = app.link.shells.clone();
        app.store.typed = Typed::new(&app.folder);
        app.wear(ctx);
        unread.into_iter().for_each(|why| app.store.problems.say(app.words.fill(UNREADABLE, why)));
        app.remember();
        app.try_out();
        app.settle(ctx)?;
        Ok(app)
    }

    /// Has it tell its person there of what happens while they look elsewhere. Without this it is silent.
    #[must_use]
    pub fn telling(mut self, desk: notices::Desk) -> Self {
        let tell = self.link.newsman();
        self.notices.show_on(desk, Arc::new(move |heard| tell(News::Notice(heard))));
        self
    }

    /// Has the window show what is on.
    fn try_out(&mut self) {
        self.store.pinned = self.sidebar.kept.pinned;
        self.store.hidden.clone_from(&self.sidebar.kept.habits.hidden);
        let on = |one| self.sidebar.kept.experiments.is_on(one);
        self.timeline.try_out(on(Experiment::Wave), on(Experiment::Score));
        // The rows ask again for what they show, and have a wave where the steps of a turn are known.
        self.store.pulls.clear();
        self.store.steps.clear();
    }

    fn go(&mut self, to: Shown) {
        if to == self.shown {
            return;
        }
        if let Shown::Thread(thread) = to {
            self.open(thread, self.shown.thread());
            let unread = self.store.thread(thread).filter(|thread| thread.unread);
            self.timeline.opens(thread, unread.and_then(|thread| thread.first_unread_message_id));
        }
        let left = std::mem::replace(&mut self.shown, to);
        self.forget(left);
        self.composer.part(&self.link, Some(to));
        self.pages.voice.leave(&self.link);
        self.composer.aside.take().into_iter().for_each(|aside| aside.leave(&self.link));
        self.composer.leave();
        self.sheet = None;
        self.player = None;
        self.store.facts.drop_pages();
        self.store.incidents = Register::default();
        self.ask_page();
        self.store.open = None;
        if self.shown.thread().and_then(|thread| Here::of(&self.store, thread)).is_some() {
            self.mochis();
        }
    }

    fn visit(&mut self, to: Shown) {
        if to != self.shown {
            // The settings are one place, whatever page they are on.
            if !matches!((self.shown, to), (Shown::Settings(_), Shown::Settings(_))) && !self.is_private(self.shown) {
                self.past.push(self.shown);
            }
            self.future.clear();
            self.go(to);
        }
    }

    fn back(&mut self) {
        if let Some(to) = self.past.pop() {
            self.future.extend((!self.is_private(self.shown)).then_some(self.shown));
            self.go(to);
        }
    }

    fn forward(&mut self) {
        if let Some(to) = self.future.pop() {
            self.past.extend((!self.is_private(self.shown)).then_some(self.shown));
            self.go(to);
        }
    }

    /// Whether what is there goes once it is left.
    fn is_private(&self, shown: Shown) -> bool {
        let root = shown.thread().and_then(|thread| self.store.thread(self.store.root(thread)));
        shown.is_private() || root.is_some_and(|thread| thread.incognito)
    }

    /// An incognito conversation is erased when it is left, unless for one of its subagents.
    fn forget(&mut self, left: Shown) {
        if !self.is_private(left) {
            return;
        }
        self.composer.drafts.forget(left);
        let root = |shown: Shown| shown.thread().map(|thread| self.store.root(thread));
        if let Some(thread_id) = root(left).filter(|root_id| root(self.shown) != Some(*root_id)) {
            self.tell::<Remove>(ThreadParams { thread_id });
        }
    }

    /// The question the conversation in view waits on.
    fn question(&self) -> Option<&Question> {
        self.store.request(self.shown.thread()?).and_then(Request::question)
    }

    /// Writes down how the window is, for the next time.
    fn remember(&mut self) {
        self.written.clone_from(&self.sidebar.kept);
        self.store.settings.insert("window".into(), serde_json::to_value(&self.sidebar.kept).unwrap_or_default());
        if self.keeps
            && let Err(error) = self.sidebar.kept.write(&self.folder)
        {
            self.store.problems.say(error.to_string());
        }
    }

    /// Looks as the person chose.
    fn wear(&mut self, ctx: &Context) {
        let look = &self.sidebar.kept.look;
        let words = match look.language {
            Language::System => self.given,
            Language::English => Words::of("en"),
            Language::French => Words::of("fr"),
        };
        self.words = words.with(look.hours);
        self.link.speak(self.words);
        ctx.set_theme(match look.theme {
            Tone::System => egui::ThemePreference::System,
            Tone::Dark => egui::ThemePreference::Dark,
            Tone::Light => egui::ThemePreference::Light,
        });
        let worn = |colours, dark| Theme::chosen(colours, dark, look.accent);
        Theme::wear(
            ctx,
            Worn { dark: worn(look.dark, true), light: worn(look.light, false), column: look.width.points() },
        );
        ctx.set_zoom_factor(f32::from(look.zoom) / 100.0);
    }
}
