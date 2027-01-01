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
mod going;
mod having;
mod hearing;
mod hub;
mod keeping;
mod keys;
pub mod late;
mod leaving;
mod living;
mod machines;
mod meeting;
mod opened;
mod orders;
mod regions;
mod standing;
mod start;
mod surfing;
mod tabbed;
mod telling;
mod updating;
mod view;
mod welcoming;
mod wishes;

pub use designing::Canvas;
pub use following::{Step, With};
#[cfg(test)]
pub use hub::AWAY;
pub use hub::{HOME, Seat};
pub use machines::{Machines, Reached};
pub use orders::Order;
pub use view::View;

use wishes::Leaving;

use crate::{
    backdrop::Backdrop,
    composer::Composer,
    conversation::Timeline,
    desk::{
        Desk, Wish, diary, failure::Watch, hold::Hold, material::Material, opening::Place, sure::Sure, tray::Tray,
        update::Updater,
    },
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
    panel::{self, Asides, Panel, Surface, Typed},
    pictures::Viewer,
    search::Search,
    shown::{Player, Which, sound},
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
    zoom::Zoom,
};
use api::{
    ProjectId, ThreadId,
    composer::Queued,
    questions::Question,
    threads::{CreateParams, Remove, ThreadParams},
};
use egui::Context;
use std::{
    collections::HashSet,
    num::NonZeroUsize,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
};
use web_time::{Duration, Instant};

/// How many messages a page has.
const PAGE: usize = 40;
const PAGE_BYTES: usize = 128 << 10;
/// How long until what the window could not write down is tried again.
const AGAIN: Duration = Duration::from_secs(2);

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

    /// Whether a person writes in a box there.
    pub const fn has_box(self) -> bool {
        matches!(self, Self::Nothing | Self::Draft(_) | Self::Unsent(_) | Self::Thread(_))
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
    pub const fn is_private(self) -> bool {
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
    #[cfg(target_os = "macos")]
    menu: Option<crate::desk::menu::Bar>,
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
    /// When what could not be written of it is tried again.
    unwritten: Option<Instant>,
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
    /// A command that waits for the conversation it is about.
    due: Option<going::Due>,
    /// The sound that is heard.
    player: Option<Player>,
    /// A conversation was left since the last frame, and whether that was a private one: its films go.
    left: Option<bool>,
    pages: Pages,
    /// The tour, beside the conversation.
    welcome: Option<Welcome>,
    /// The conversation of a mochi that the person went to, and whether there was room for its desk beside it.
    visit: Option<(ThreadId, bool)>,
    /// The question about what is counted.
    census: Census,
    /// What was sent before the core said which agents it has.
    early: Vec<(Shown, Box<Queued>, bool)>,
    /// Conversations that the core may have made before the connection was lost, or was yet to be asked for.
    cut: Vec<(Shown, Box<Queued>, Option<Box<CreateParams>>)>,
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
        // First of all: what a person types on the screen of an agent is for no shortcut of the window.
        panel::Keys::install(ctx);
        // Before the wheel, which would turn the page with what changes the size.
        Zoom::install(ctx);
        Theme::install(ctx);
        // A card that opens takes two to know its height, and is in its place in the third. With two, its first frame stood
        // over the button that opens it, and took the press meant for another one.
        ctx.options_mut(|options| options.max_passes = NonZeroUsize::new(3).unwrap_or(options.max_passes));
        let folder = desk.folder.clone();
        let wake = ctx.clone();
        let (kept, unread) = Kept::read(&folder);
        let mut app = Self {
            link: Link::new(&desk, move || wake.request_repaint())?,
            // A page is on no disk of a machine, not even of the one it came from.
            store: Store { afar: cfg!(afar), ..Store::default() },
            words,
            shown: Shown::Nothing,
            past: Vec::new(),
            future: Vec::new(),
            hub: hub::Hub::default(),
            place: kept.place,
            sidebar: Sidebar::new(kept),
            keeps: unread.is_none(),
            unwritten: None,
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
            due: None,
            player: None,
            left: None,
            pages: Pages::default(),
            welcome: None,
            visit: None,
            census: Census::default(),
            early: Vec::new(),
            cut: Vec::new(),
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
            #[cfg(target_os = "macos")]
            menu: None,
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
        app.store.materials = app.desk.glass.offers();
        app.composer.drafts = Drafts::new(&standing::own(&app.folder));
        let taken = app.keeps && app.take_glass();
        app.wear(ctx);
        unread.into_iter().for_each(|why| app.store.problems.say(app.words.fill(UNREADABLE, why)));
        app.remember();
        if taken {
            // Not before the window has it. Left there, it would only be taken again.
            let _ = app.composer.drafts.carried.write();
        }
        app.try_out();
        app.settle(ctx)?;
        standing::recall(&app.link, &app.folder, (app.hub.seat, &app.store.core), &app.composer.drafts);
        app.start(ctx);
        app.shown.thread().into_iter().for_each(|thread| app.recall_thread(thread));
        Ok(app)
    }

    /// Has it tell its person there of what happens while they look elsewhere. Without this it is silent.
    #[must_use]
    pub fn telling(mut self, desk: notices::Desk) -> Self {
        let tell = self.newsman();
        let hears: notices::Hears = Arc::new(move |heard| tell(News::Notice(heard)));
        #[cfg(afar)]
        notices::system::begin(hears.clone());
        self.notices.show_on(desk, hears);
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
        self.store.talls = self.sidebar.kept.talls;
        self.store.hidden.clone_from(&self.sidebar.kept.habits.hidden);
        if std::mem::replace(&mut self.store.reading, self.sidebar.kept.reading) != self.sidebar.kept.reading {
            self.timeline.reread();
        }
        let on = |one| self.sidebar.kept.experiments.is_on(one);
        self.store.whip = on(Experiment::Whip).then(|| self.whip.is_held());
        if self.store.whip.is_none() {
            self.whip.drop();
        }
        self.timeline.try_out(on(Experiment::Wave));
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
        self.timeline.goal = None;
        if let Shown::Thread(thread) = to {
            self.recall_thread(thread);
            self.open(thread, self.shown.thread());
            let unread = self.store.thread(thread).filter(|thread| thread.unread);
            self.timeline.opens(thread, unread.and_then(|thread| thread.first_unread_message_id));
        }
        let left = std::mem::replace(&mut self.shown, to);
        self.left = Some(self.is_private(left) || self.left == Some(true));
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
        // One of its subagents may be in view, and it is still there then.
        #[cfg(target_os = "android")]
        if root(left).is_none() || root(left) != root(self.shown) {
            crate::browser::handed(|handed| handed.loses((self.hub.seat, left)));
        }
        if let Some(thread_id) = root(left).filter(|root_id| root(self.shown) != Some(*root_id)) {
            self.tell::<Remove>(ThreadParams { thread_id });
        }
    }

    /// The question over the box of the conversation in view.
    fn question(&self) -> Option<&Question> {
        self.composer.over(&self.store, self.shown.thread()?).and_then(Request::question)
    }

    /// Writes down how the window is, for the next time.
    fn remember(&mut self) {
        self.written.clone_from(&self.sidebar.kept);
        let before = self.unwritten.take();
        self.store.settings.insert("window".into(), serde_json::to_value(&self.sidebar.kept).unwrap_or_default());
        if self.keeps
            && let Err(error) = self.sidebar.kept.write(&self.folder)
        {
            // Another program may hold the file for a moment, or the disk be full: it is tried again, and said once.
            self.unwritten = Some(Instant::now() + AGAIN);
            if before.is_none() {
                self.store.problems.say(error.to_string());
            }
        }
    }

    /// Writes down what could not be, once it is time.
    fn write_again(&mut self, ctx: &Context) {
        let Some(due) = self.unwritten else { return };
        let left = due.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            return ctx.request_repaint_after(left);
        }
        self.remember();
        if self.unwritten.is_some() {
            ctx.request_repaint_after(AGAIN);
        }
    }

    /// Looks as the person chose.
    fn wear(&mut self, ctx: &Context) {
        let words = match self.sidebar.kept.look.language {
            Language::System => self.given,
            Language::English => Words::of("en"),
            Language::French => Words::of("fr"),
        };
        #[cfg(target_os = "android")]
        crate::browser::page::speaks((self.sidebar.kept.look.language != Language::System).then_some(words));
        self.words = words.with(self.sidebar.kept.look.hours);
        self.each(|app| app.link.speak(app.words));
        ctx.set_theme(match self.sidebar.kept.look.theme {
            Tone::System => egui::ThemePreference::System,
            Tone::Dark | Tone::Grain => egui::ThemePreference::Dark,
            Tone::Light => egui::ThemePreference::Light,
        });
        sound::wear(ctx, self.sidebar.kept.loud);
        let is_clear = self.glaze(ctx);
        let look = &self.sidebar.kept.look;
        let [mut dark, mut light] =
            [(look.dark, true), (look.light, false)].map(|(colours, dark)| match look.own_hue() {
                Some(hue) if colours.is_none() => Theme::hued(dark, hue),
                _ => Theme::chosen(colours, dark, look.accent),
            });
        dark.grain = look.theme == Tone::Grain;
        (dark.glass, light.glass) = (is_clear, is_clear);
        Theme::wear(ctx, Worn { dark, light, column: look.width.points(), hides_bars: look.hides_bars });
        ctx.set_zoom_factor(f32::from(look.zoom) / 100.0);
        let names = [look.font.clone(), look.mono.clone()];
        if self.store.fonts.wants(&names) {
            let fonts = self.store.fonts.clone();
            self.link.aside(move || News::Fonts(fonts.find(names)));
        }
    }

    /// Has the window wear what the person wants behind it, as light as its theme. Says whether that shows through it.
    fn glaze(&mut self, ctx: &Context) -> bool {
        let put = self.desk.glass.wear(self.sidebar.kept.look.glass, ctx.theme() == egui::Theme::Dark);
        self.note_glass(put);
        self.desk.glass.is_clear()
    }

    /// Writes down what is behind the window from now on, or why nothing is.
    fn note_glass(&self, put: Option<Result<Material, String>>) {
        let what = ("window", "shell.window.material");
        match put {
            Some(Ok(worn)) => {
                let worn = serde_json::json!({ "material": worn });
                diary::note(&self.folder, what, "another material is behind the window", worn);
            }
            Some(Err(why)) => {
                let wanted = serde_json::json!({ "material": self.sidebar.kept.look.glass });
                diary::fault(&self.folder, what, &format!("no material is behind the window: {why}"), wanted);
            }
            None => {}
        }
    }
}
