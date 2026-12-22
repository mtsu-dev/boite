//! The window: where each surface stands, and what follows from what a person does in it.

mod asking;
mod keys;
mod orders;

pub use orders::Order;

use crate::{
    activity, back,
    composer::Composer,
    conversation::Timeline,
    experiments::Experiment,
    files::Given,
    folders::Folders,
    home,
    kept::{Kept, Language, Tone},
    link::Link,
    mochis::{Here, Sheet},
    pages::{Page, Pages},
    panel::{self, Panel},
    pictures::{self, Picture},
    portraits,
    rail::WIDE,
    search::Search,
    sheet::{Setter, icon_button},
    sidebar::Sidebar,
    store::{News, Request, Store},
    terminal::Drawer,
    theme::{COLUMN, FRAME_GAP, Face, RADIUS_LG, SIDEBAR, TEXT_META, TITLEBAR, Theme, icon},
    titlebar,
    words::Words,
};
use api::{
    ProjectId, ThreadId,
    accounts::{Named, SignIn},
    mcp::{self, SignInState},
    questions::Question,
};
use egui::{
    Context, Id, Rect, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo,
    accesskit::{Live, Role},
    pos2, vec2,
};
use std::path::PathBuf;

/// How many messages a page has.
const PAGE: usize = 40;
const PAGE_BYTES: usize = 128 << 10;
/// How many messages a search gives.
const FOUND: usize = 20;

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

/// What a surface is drawn from.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub set: &'a Setter<'a>,
    pub store: &'a Store,
    pub shown: Shown,
    /// An agent at work is shown by the wave of its last steps.
    pub wave: bool,
}

impl View<'_> {
    /// The project in view.
    pub fn project(&self) -> Option<ProjectId> {
        match self.shown {
            Shown::Draft(project) => Some(project),
            Shown::Thread(thread) => self.store.thread(thread)?.project_id,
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
        app.try_out();
        Ok(app)
    }

    /// Has the conversation show what is on.
    fn try_out(&mut self) {
        let on = |one| self.sidebar.kept.experiments.is_on(one);
        self.timeline.try_out(on(Experiment::Wave), on(Experiment::Score));
        // The rows ask again for what they show.
        self.store.pulls.clear();
    }

    /// What is kept beside the store: the box, a panel, a picture. Gives the rest back.
    fn aside(&mut self, ctx: &Context, news: News) -> Option<News> {
        let projects = match &news {
            News::Projects(all) => &all[..],
            News::Project(one) => std::slice::from_ref(one),
            _ => &[],
        };
        projects.iter().for_each(|project| portraits::fetch_logo(ctx, &self.link, project));
        match news {
            News::Box(heard) => {
                let problem = self.composer.hear(ctx, &self.link, *heard);
                self.store.problem = problem.or(self.store.problem.take());
            }
            News::Aside(heard) => self.composer.aside.iter_mut().for_each(|aside| aside.hear(heard.clone())),
            News::Picture(picture, image) => image.into_iter().for_each(|image| picture.keep(ctx, image)),
            News::Portrait(name, image) => portraits::keep(ctx, name, image),
            News::Shells(thread, list) => self.drawer.listed(&mut self.sidebar.kept.shells, thread, list),
            News::Panel(heard) => self.panel.hear((&self.link, &self.store), heard),
            News::Told(told) => {
                let here = panel::brings(&told).filter(|(thread, _)| self.thread() == Some(*thread));
                if let Some((thread, surface)) = here {
                    let (layout, on) = (&mut self.sidebar.kept.panel, (&self.link, &self.store));
                    self.panel.grant(panel::Wish::Show(surface), layout, on, thread);
                }
                self.panel.told((&self.link, &self.store), &told);
            }
            News::Browsed(folder) => self.folders.iter_mut().for_each(|folders| folders.found(folder.clone())),
            News::Found(found) => self.search.iter_mut().for_each(|search| search.hear(found.clone())),
            news => return Some(news),
        }
        None
    }

    fn hear(&mut self, ctx: &Context, news: News) {
        let Some(news) = self.aside(ctx, news) else { return };
        let here = |thread: &ThreadId| self.shown == Shown::Thread(*thread);
        match &news {
            News::Connected(_) => {
                self.composer.drafts.again();
                self.panel.again();
                self.drawer.again();
                self.store.shells.again(&self.link);
                self.greet();
            }
            News::Created(thread, prompt) => {
                let shown = Shown::Thread(thread.id);
                if !std::mem::take(&mut self.stays) {
                    self.visit(shown);
                }
                if let Some(prompt) = prompt {
                    self.composer.drafts.of(shown).send(prompt.clone(), false);
                }
            }
            News::NotSent(shown, prompt, _) => self.composer.drafts.of(*shown).back(prompt.clone()),
            News::TakenBack(open, prompt, files) => {
                let (shown, on_screen) = (Shown::Thread(open.thread), here(&open.thread));
                self.composer.drafts.of(shown).restore(prompt);
                let files = files.iter().map(|file| Given::Sent(Box::new(file.clone()))).collect();
                self.composer.attach(&self.link, shown, files);
                if !on_screen {
                    return;
                }
            }
            News::Again(open, prompt, files) => {
                let on_screen = here(&open.thread);
                back::again(&self.link, open.thread, prompt.clone(), files.clone());
                if !on_screen {
                    return;
                }
                self.timeline.go_to_end();
            }
            News::MochisChanged => {
                self.mochis();
                self.ask_sheet();
                if self.thread().and_then(|thread| Here::of(&self.store, thread)).is_some() {
                    self.panel.again();
                }
            }
            // The page of another mochi asked for it.
            News::Learned(fact)
                if fact.about.is_some_and(|id| self.sheet.as_ref().and_then(Sheet::about) != Some(id)) =>
            {
                return;
            }
            News::Made(agent_id) => drop(self.obey(ctx, Order::Meet(*agent_id))),
            News::Learned(fact) => fact.read::<mcp::List>().into_iter().for_each(|all| self.signs(all)),
            // The page of a sign-in opens where the person began it.
            News::Sign(sign, true) => {
                let page = sign.url.iter().filter(|url| sign.state == SignInState::Pending && url.starts_with("http"));
                page.for_each(|url| ctx.open_url(egui::OpenUrl::new_tab(url)));
            }
            // Something the page shows changed, and no event says what.
            News::Stale => self.ask_page(),
            News::Joined(account) => self.tell::<SignIn>(Named { account_id: account.id }),
            // What it runs on is not what the window says.
            News::Chosen(_, Some(_)) => self.list(),
            News::Met(thread) => self.visit(Shown::Thread(*thread)),
            News::Older(thread, older, _) if here(thread) => self.timeline.shifted(older.len()),
            // An answer that comes after the person went elsewhere.
            News::Opened(open) if !here(&open.thread) => return,
            News::ThreadGone(thread) if here(thread) => self.shown = Shown::Nothing,
            News::Turn(turn) if turn.finished_at.is_some() && here(&turn.thread_id) => self.panel.again(),
            News::Turned(thread) if here(thread) => self.open(*thread, None),
            News::Stirred(thread) if here(thread) => {
                self.panel.again();
                self.team(*thread);
            }
            News::Begun(project) => {
                self.composer.drafts.carry(Shown::Draft(project.id));
                self.visit(Shown::Draft(project.id));
            }
            _ => {}
        }
        let formed = if let News::Team(thread, _) = &news { Some(*thread) } else { None };
        self.store.apply(news);
        formed.into_iter().for_each(|thread| self.works(thread));
        if self.shown == Shown::Nothing
            && let Some(project) = self.store.projects.iter().max_by_key(|project| project.created_at.0)
        {
            self.shown = Shown::Draft(project.id);
        }
    }

    fn go(&mut self, to: Shown) {
        if to == self.shown {
            return;
        }
        if let Shown::Thread(thread) = to {
            let previous = if let Shown::Thread(previous) = self.shown { Some(previous) } else { None };
            self.open(thread, previous);
        }
        self.shown = to;
        self.composer.aside.take().into_iter().for_each(|aside| aside.leave(&self.link));
        self.sheet = None;
        self.store.facts.drop_pages();
        self.ask_page();
        self.store.open = None;
        if self.thread().and_then(|thread| Here::of(&self.store, thread)).is_some() {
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

    /// The conversation on screen.
    const fn thread(&self) -> Option<ThreadId> {
        if let Shown::Thread(thread) = self.shown { Some(thread) } else { None }
    }

    /// The same, unless it was put away: it has no shell then.
    fn open_thread(&self) -> Option<ThreadId> {
        self.thread().filter(|thread| self.store.thread(*thread).is_some_and(|thread| !thread.archived))
    }

    fn wave(&self) -> bool {
        self.sidebar.kept.experiments.is_on(Experiment::Wave)
    }

    /// The question the conversation in view waits on.
    fn question(&self) -> Option<&Question> {
        self.store.request(self.thread()?).and_then(Request::question)
    }

    /// The bar, and what is beside the page.
    fn column(&mut self, ui: &mut Ui, set: &Setter, page: Rect, orders: &mut Vec<Order>) {
        self.store.unsent = self.composer.drafts.unsent();
        let view = View { set, store: &self.store, shown: self.shown, wave: self.wave() };
        let before = self.sidebar.kept.clone();
        if !before.hidden {
            let ways = (!self.past.is_empty(), !self.future.is_empty());
            titlebar::tools(ui, &view, &mut self.sidebar, ways, orders);
            let column =
                Rect::from_min_max(pos2(FRAME_GAP, TITLEBAR), pos2(SIDEBAR, ui.max_rect().bottom() - FRAME_GAP));
            if matches!(self.shown, Shown::Settings(_)) {
                self.pages.nav(ui, &view, column, orders);
            } else {
                self.sidebar.show(ui, &view, column, orders);
            }
        }
        titlebar::place(ui, &view, &mut self.sidebar, page, orders);
        if self.sidebar.kept != before {
            self.remember();
            if self.sidebar.kept.display.done != before.display.done {
                self.list();
            }
        }
    }

    /// Writes down how the window is, for the next time.
    fn remember(&mut self) {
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
        self.remember();
    }

    /// What was said, over the box where the person answers.
    fn conversation(&mut self, ui: &mut Ui, set: &Setter, mut page: Rect, orders: &mut Vec<Order>) {
        let score = self.timeline.score.as_mut().filter(|score| score.open);
        let team = self.store.open.as_ref().and_then(|open| open.team.as_ref());
        if let Some((score, team)) = score.zip(team.filter(|team| !team.members.is_empty())) {
            let (above, foot) = page.split_top_bottom_at_y(page.bottom() - score.tall(team, page));
            score.show(ui, set, team, foot, orders);
            page = above;
        }
        // The rail of the prompts has its room beside it, however narrow the page is.
        let width = (page.width() - 2.0 * WIDE - 2.0).min(COLUMN);
        let foot = Rect::from_min_max(
            pos2(page.center().x - width / 2.0, page.top()),
            pos2(page.center().x + width / 2.0, page.bottom() - 17.0),
        );
        let above = pos2(page.right() - 1.0, foot.bottom() - self.composer.height);
        let place = Rect::from_min_max(page.min + vec2(1.0, 1.0), above);
        ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("timeline"), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(place));
            self.timeline.show(ui, set, &self.store, orders);
        });
        let view = View { set, store: &self.store, shown: self.shown, wave: self.wave() };
        self.composer.show(ui, &view, foot, orders);
    }

    /// What covers all of the window: a search, the folders, a picture shown large.
    fn over(&mut self, ui: &mut Ui, set: &Setter, orders: &mut Vec<Order>) {
        self.folders.take_if(|folders| !folders.show(ui, set, orders));
        let view = View { set, store: &self.store, shown: self.shown, wave: self.wave() };
        self.search.take_if(|search| !search.show(ui, &view, orders));
        if let Some((picture, name)) = &self.looked {
            let (stays, asks) = picture.look(ui, name);
            orders.extend(asks.then_some(Order::Fetch(*picture)));
            self.looked.take_if(|_| !stays);
        }
    }

    /// What went wrong, until it is dismissed.
    fn problem(&mut self, ui: &Ui, set: &Setter, page: Rect) {
        let lost = (!self.store.connected).then_some(set.words.looking);
        let Some(said) = self.store.problem.as_deref().or(lost) else { return };
        let galley = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.foreground), page.width() - 120.0);
        let size = galley.size() + vec2(58.0, 16.0);
        let rect = Rect::from_center_size(pos2(page.center().x, page.top() + 30.0), size);
        let told = ui.interact(rect, Id::unique("problem"), Sense::hover());
        told.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
        ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Assertive));
        ui.painter().rect(rect, RADIUS_LG, set.theme.surface_2, Theme::hairline(set.theme.edge), StrokeKind::Inside);
        ui.painter().galley(rect.min + vec2(16.0, 8.0), galley, set.theme.foreground);
        if self.store.problem.is_some() {
            let close = pos2(rect.right() - 20.0, rect.center().y);
            if icon_button(ui, set, close, icon::CLOSE, 14.0, set.words.dismiss, true) {
                self.store.problem = None;
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        while let Ok(news) = self.link.news.try_recv() {
            self.hear(ui.ctx(), news);
        }
        let ctx = ui.ctx().clone();
        let set = Setter { ctx: &ctx, theme: Theme::of(&ctx), words: self.words };
        let mut orders = Vec::new();
        self.keys(ui, &set, &mut orders);

        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0, set.theme.frame);
        let left = if self.sidebar.kept.hidden { FRAME_GAP } else { SIDEBAR + FRAME_GAP };
        let page = Rect::from_min_max(pos2(left, TITLEBAR), all.max - vec2(FRAME_GAP, FRAME_GAP));
        let mut place = self.panel.place(&ctx, &self.sidebar.kept.panel, self.thread(), page);
        let (page, foot, drawer) = self.drawer.place(&ctx, &self.sidebar.kept.shells, self.open_thread(), place.page);
        (place.page, place.laid) = (page, place.laid.with_max_y(foot));
        ui.painter().rect_filled(page, RADIUS_LG, set.theme.background);
        ui.painter().rect_stroke(page, RADIUS_LG, Theme::hairline(set.theme.frame_edge), StrokeKind::Inside);
        self.column(ui, &set, page, &mut orders);
        match self.shown {
            _ if self.sheet.is_some() => {
                let view = View { set: &set, store: &self.store, shown: self.shown, wave: false };
                self.sheet.iter_mut().for_each(|sheet| sheet.show(ui, &view, page, &mut orders));
            }
            // Whether there is a project is not known yet.
            Shown::Nothing if !self.store.listed => {}
            Shown::Nothing | Shown::Draft(_) => {
                let view = View { set: &set, store: &self.store, shown: self.shown, wave: self.wave() };
                home::show(ui, &view, page, &mut self.composer, &mut orders);
            }
            Shown::Thread(_) if place.covers() => {}
            Shown::Thread(_) => {
                let room = UiBuilder::new().max_rect(place.laid).id_salt("conversation");
                ui.scope_builder(room, |ui| {
                    ui.set_clip_rect(page);
                    self.conversation(ui, &set, place.laid, &mut orders);
                });
                place.leave(self.composer.top);
            }
            Shown::Activity => {
                let rows = self.sidebar.listed(ui, &self.store);
                let view = View { set: &set, store: &self.store, shown: self.shown, wave: false };
                activity::show(ui, &view, page, rows, &mut orders);
            }
            Shown::Settings(on) => {
                let view = View { set: &set, store: &self.store, shown: self.shown, wave: false };
                self.pages.show(ui, &view, page, on, &mut orders);
            }
        }
        let view = View { set: &set, store: &self.store, shown: self.shown, wave: self.wave() };
        let kept = &mut self.sidebar.kept;
        let mut changed =
            drawer.is_some_and(|drawer| self.drawer.show(ui, &view, &mut kept.shells, drawer, &mut orders));
        changed |= self.panel.show(ui, &view, &self.link, &mut kept.panel, &place, &mut orders);
        if changed {
            self.remember();
        }
        self.store.shells.sweep();
        self.over(ui, &set, &mut orders);
        self.problem(ui, &set, page);
        for order in orders {
            self.obey(&ctx, order);
            ctx.request_repaint();
        }
        self.composer.keep(&ctx, &self.link, self.shown);
        pictures::sweep(&ctx);
    }
}
