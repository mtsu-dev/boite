//! The window: where each surface stands, and what follows from what a person does in it.

mod asking;
mod frame;
mod hearing;
mod keys;
mod orders;

pub use orders::Order;

use crate::{
    composer::Composer,
    conversation::Timeline,
    experiments::Experiment,
    folders::Folders,
    kept::{Kept, Language, Tone},
    link::Link,
    mochis::{Here, Sheet},
    pages::{Page, Pages},
    panel::Panel,
    pictures::Picture,
    search::Search,
    sheet::Setter,
    sidebar::Sidebar,
    store::{Request, Store},
    terminal::Drawer,
    theme::Theme,
    words::Words,
};
use api::{ProjectId, ThreadId, questions::Question, threads::Thread};
use egui::Context;
use std::path::PathBuf;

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
    Thread(ThreadId),
    /// What happened in all of them.
    Activity,
    Settings(Page),
}

impl Shown {
    pub const fn thread(self) -> Option<ThreadId> {
        if let Self::Thread(thread) = self { Some(thread) } else { None }
    }
}

/// What a surface is drawn from.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub set: &'a Setter<'a>,
    pub store: &'a Store,
    pub shown: Shown,
}

impl<'a> View<'a> {
    /// The conversation on screen.
    pub fn thread(&self) -> Option<&'a Thread> {
        self.store.thread(self.shown.thread()?)
    }

    /// The project in view.
    pub fn project(&self) -> Option<ProjectId> {
        match self.shown {
            Shown::Draft(project) => Some(project),
            Shown::Thread(_) => self.thread()?.project_id,
            Shown::Nothing | Shown::Activity | Shown::Settings(_) => Some(self.store.projects.first()?.id),
        }
    }

    /// Where a new conversation begins. The one in view may have no project.
    pub fn next(&self) -> Option<Shown> {
        Some(Shown::Draft(self.project().or_else(|| Some(self.store.projects.first()?.id))?))
    }
}

pub struct App {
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
    timeline: Timeline,
    composer: Composer,
    panel: Panel,
    drawer: Drawer,
    /// What covers the conversation of a mochi.
    sheet: Option<Sheet>,
    folders: Option<Folders>,
    search: Option<Search>,
    /// A picture shown large, and its name.
    looked: Option<(Picture, String)>,
    pages: Pages,
    /// The conversation being created is not the one to go to.
    stays: bool,
    /// Whether the last frame left the keyboard in a field that is not the box.
    writes: bool,
}

impl App {
    /// A window on the core whose data folder this is.
    pub fn new(ctx: &Context, folder: PathBuf, words: &'static Words) -> anyhow::Result<Self> {
        Theme::install(ctx);
        let wake = ctx.clone();
        let mut app = Self {
            link: Link::new(folder.clone(), move || wake.request_repaint())?,
            store: Store::default(),
            words,
            shown: Shown::Nothing,
            past: Vec::new(),
            future: Vec::new(),
            sidebar: Sidebar::new(Kept::read(&folder)),
            written: Kept::default(),
            timeline: Timeline::default(),
            composer: Composer::default(),
            panel: Panel::default(),
            drawer: Drawer::default(),
            sheet: None,
            folders: None,
            search: None,
            looked: None,
            pages: Pages::default(),
            stays: false,
            writes: false,
            given: words,
            folder,
        };
        app.store.shells = app.link.shells.clone();
        app.wear(ctx);
        app.remember();
        app.try_out();
        Ok(app)
    }

    /// Has the conversation show what is on.
    fn try_out(&mut self) {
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
        }
        self.shown = to;
        self.composer.aside.take().into_iter().for_each(|aside| aside.leave(&self.link));
        self.sheet = None;
        self.store.facts.drop_pages();
        self.ask_page();
        self.store.open = None;
        if self.shown.thread().and_then(|thread| Here::of(&self.store, thread)).is_some() {
            self.mochis();
        }
    }

    fn visit(&mut self, to: Shown) {
        if to != self.shown {
            // The settings are one place, whatever page they are on.
            if !matches!((self.shown, to), (Shown::Settings(_), Shown::Settings(_))) {
                self.past.push(self.shown);
            }
            self.future.clear();
            self.go(to);
        }
    }

    fn back(&mut self) {
        if let Some(to) = self.past.pop() {
            self.future.push(self.shown);
            self.go(to);
        }
    }

    fn forward(&mut self) {
        if let Some(to) = self.future.pop() {
            self.past.push(self.shown);
            self.go(to);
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
        if let Err(error) = self.sidebar.kept.write(&self.folder) {
            self.store.problem = Some(error.to_string());
        }
    }

    /// Looks as the person chose.
    fn wear(&mut self, ctx: &Context) {
        let look = &self.sidebar.kept.look;
        self.words = match look.language {
            Language::System => self.given,
            Language::English => Words::of("en"),
            Language::French => Words::of("fr"),
        };
        ctx.set_theme(match look.theme {
            Tone::System => egui::ThemePreference::System,
            Tone::Dark => egui::ThemePreference::Dark,
            Tone::Light => egui::ThemePreference::Light,
        });
        Theme::wear(ctx, look.accent);
        ctx.set_zoom_factor(f32::from(look.zoom) / 100.0);
    }
}
