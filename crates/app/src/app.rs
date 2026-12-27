//! The window: where each surface stands, and what follows from what a person does in it.

mod asking;
mod carried;
mod cold;
mod designing;
mod drafting;
mod early;
mod finding;
mod following;
mod frame;
mod having;
mod hearing;
mod hub;
mod keeping;
mod keys;
pub mod late;
mod living;
mod machines;
mod meeting;
mod opened;
mod orders;
mod regions;
mod start;
mod surfing;
mod tabbed;
mod telling;
mod updating;
mod view;
mod welcoming;
mod wishes;

pub use designing::Canvas;
pub use following::With;
pub use hub::{HOME, Seat};
pub use machines::{Machines, Reached};
pub use orders::Order;
pub use view::View;

use wishes::Leaving;

use crate::{
    backdrop::Backdrop,
    composer::Composer,
    conversation::Timeline,
    desk::{Desk, Wish, failure::Watch, hold::Hold, opening::Place, sure::Sure, tray::Tray, update::Updater},
    drafts::{Drafts, Unsent},
    experiments::Experiment,
    find,
    folders::Folders,
    forked::Forked,
    glance::Glance,
    imports::Imports,
    kept::{Kept, Language, Tone, UNREADABLE},
    link::Link,
    mochis::{Here, Sheet, afresh::Afresh, merge::Merging},
    notices::{self, Looks, Notices},
    pages::{Page, Pages},
    panel::{Asides, Panel, Surface, Typed},
    pictures::Viewer,
    search::Search,
    shown::{Player, Which},
    sidebar::Sidebar,
    store::{News, Request, Store},
    terminal::Drawer,
    theme::{Theme, Worn},
    toasts::Toasts,
    undo::Offer,
    web::{self, Webs},
    welcome::{Welcome, ask::Census},
    whip::Whip,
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
    collections::HashSet,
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
    /// Those whose Boite is linked to this one.
    People,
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
    /// What is left of each account, over that icon.
    glance: Glance,
    /// It started by itself, and nobody asked for it yet.
    hidden: bool,
    /// Closing leaves, or no longer asks.
    leaving: Leaving,
    /// What brings the next Boite.
    updater: Option<Updater>,
    folder: PathBuf,
    link: Link,
    store: Store,
    words: &'static Words,
    /// The language of the system.
    given: &'static Words,
    shown: Shown,
    /// Where the person was before, and where they came back from.
    past: Vec<(Seat, Shown)>,
    future: Vec<(Seat, Shown)>,
    /// The machine in front, and those beside it.
    hub: hub::Hub,
    sidebar: Sidebar,
    /// What it keeps for the next time, as it was last written down.
    written: Kept,
    /// Not when what was there could not be read: it would be lost.
    keeps: bool,
    timeline: Timeline,
    composer: Composer,
    backdrop: Backdrop,
    whip: Whip,
    panel: Panel,
    drawer: Drawer,
    /// What covers the conversation of a mochi.
    sheet: Option<Sheet>,
    folders: Option<Folders>,
    imports: Option<Imports>,
    merging: Option<Merging>,
    /// The mochi whose session begins again.
    afresh: Option<Afresh>,
    search: Option<Search>,
    /// A picture shown large, and its name.
    looked: Option<Viewer>,
    /// A page that an agent published, over all of the window.
    large: Option<Which>,
    /// The sound that is heard.
    player: Option<Player>,
    pages: Pages,
    /// The tour, beside the conversation.
    welcome: Option<Welcome>,
    /// The question about what is counted.
    census: Census,
    /// What was sent before the core said which agents it has.
    early: Vec<(Shown, Box<Queued>, bool)>,
    /// The prompts whose conversations, being created, are not to be gone to.
    stays: HashSet<String>,
    late: late::Late,
    regions: regions::Regions,
    notices: Notices,
    looks: Looks,
    place: Option<Place>,
    toasts: Toasts,
    /// What goes back to the conversation that the one on screen began in.
    forked: Forked,
    /// What finds words in the conversation on screen.
    find: Option<find::Bar>,
    /// The pages of the person's own browser that are open.
    webs: Webs,
    /// The way back from what was done last, until when it is offered, and whether the person wrote since.
    offered: Option<(Offer, f64, bool)>,
    offers: Seat,
    /// The machine that what covers the window is about.
    asks: Seat,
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
            hub: hub::Hub::default(),
            place: kept.place,
            sidebar: Sidebar::new(kept),
            keeps: unread.is_none(),
            written: Kept::default(),
            timeline: Timeline::default(),
            composer: Composer::default(),
            backdrop: Backdrop::default(),
            whip: Whip::default(),
            panel: Panel::default(),
            drawer: Drawer::default(),
            sheet: None,
            folders: None,
            imports: None,
            merging: None,
            afresh: None,
            search: None,
            looked: None,
            large: None,
            player: None,
            pages: Pages::default(),
            welcome: None,
            census: Census::default(),
            early: Vec::new(),
            stays: HashSet::new(),
            late: late::Late::default(),
            regions: regions::Regions::new(),
            notices: Notices::default(),
            looks: Looks::default(),
            toasts: Toasts::default(),
            forked: Forked::default(),
            find: None,
            webs: Webs::new(folder.join("webview")),
            offered: None,
            offers: HOME,
            asks: HOME,
            given: words,
            watch: None,
            sure: None,
            wishes: channel(),
            tray: None,
            hold: Hold::default(),
            glance: Glance::default(),
            hidden: desk.alone,
            leaving: Leaving::default(),
            updater: Updater::new(&desk),
            folder,
            desk,
        };
        app.store.shells = app.link.shells.clone();
        ctx.add_font_provider(Arc::new(app.store.fonts.clone()));
        app.store.typed = Typed::new(&app.folder);
        app.store.aside = Asides::new(app.sidebar.kept.unsent.clone());
        app.composer.drafts = Drafts::new(&app.folder);
        app.wear(ctx);
        unread.into_iter().for_each(|why| app.store.problems.say(app.words.fill(UNREADABLE, why)));
        app.remember();
        app.try_out();
        app.settle(ctx)?;
        app.start(ctx);
        Ok(app)
    }

    /// Has it tell its person there of what happens while they look elsewhere. Without this it is silent.
    #[must_use]
    pub fn telling(mut self, desk: notices::Desk) -> Self {
        let tell = self.newsman();
        self.notices.show_on(desk, Arc::new(move |heard| tell(News::Notice(heard))));
        self
    }

    /// Has it look for the fonts of its computer in this folder alone.
    #[must_use]
    pub fn lettered(mut self, folder: PathBuf) -> Self {
        self.store.fonts.folder = Some(folder);
        self
    }

    /// Has the window show what is on.
    fn try_out(&mut self) {
        (self.store.pinned, self.store.mode) = (self.sidebar.kept.pinned, self.sidebar.kept.mode);
        self.store.hidden.clone_from(&self.sidebar.kept.habits.hidden);
        if std::mem::replace(&mut self.store.reading, self.sidebar.kept.reading) != self.sidebar.kept.reading {
            self.timeline.reread();
        }
        let on = |one| self.sidebar.kept.experiments.is_on(one);
        self.store.whip = on(Experiment::Whip).then(|| self.whip.is_held());
        if self.store.whip.is_none() {
            self.whip.drop();
        }
        self.timeline.try_out(on(Experiment::Wave), on(Experiment::Score));
        self.store.follows = on(Experiment::WorkDetails);
        self.store.designs = web::draws() && on(Experiment::Design);
        if !self.store.designs {
            self.sidebar.kept.panel.close(|_, one| *one == Surface::Design);
        }
        // The rows ask again for what they show, and have a wave where the steps of a turn are known.
        for store in self.hub.sides.iter_mut().map(hub::Side::known).chain([&mut self.store]) {
            store.pulls.clear();
            store.steps.clear();
        }
        self.each(Self::introduce);
    }

    fn go(&mut self, to: Shown) {
        let to = self.composer.drafts.named(to);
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
        self.drop_pages();
        self.drop_incidents();
        self.ask_page();
        self.store.open = None;
        if self.shown.thread().and_then(|thread| Here::of(&self.store, thread)).is_some() {
            self.mochis();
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
        let words = match self.sidebar.kept.look.language {
            Language::System => self.given,
            Language::English => Words::of("en"),
            Language::French => Words::of("fr"),
        };
        self.words = words.with(self.sidebar.kept.look.hours);
        self.each(|app| app.link.speak(app.words));
        let look = &self.sidebar.kept.look;
        ctx.set_theme(match look.theme {
            Tone::System => egui::ThemePreference::System,
            Tone::Dark | Tone::Grain => egui::ThemePreference::Dark,
            Tone::Light => egui::ThemePreference::Light,
        });
        let [mut dark, light] =
            [(look.dark, true), (look.light, false)].map(|(colours, dark)| Theme::chosen(colours, dark, look.accent));
        dark.grain = look.theme == Tone::Grain;
        Theme::wear(ctx, Worn { dark, light, column: look.width.points(), hides_bars: look.hides_bars });
        ctx.set_zoom_factor(f32::from(look.zoom) / 100.0);
        let names = [look.font.clone(), look.mono.clone()];
        if self.store.fonts.wants(&names) {
            let fonts = self.store.fonts.clone();
            self.link.aside(move || News::Fonts(fonts.find(names)));
        }
    }
}
