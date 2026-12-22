//! The window: where each surface stands, and what follows from what a person does in it.

use crate::{
    back,
    changes::{self, Changes},
    composer::Composer,
    conversation::Timeline,
    edits,
    experiments::{Experiment, Experiments},
    link::Link,
    pictures::{self, Picture},
    runs::Fold,
    sheet::{Setter, Sheet, icon_button, meta},
    sidebar::Sidebar,
    store::{Conversation, News, Store, page, readable},
    strip::Open as Unfolded,
    theme::{COLUMN, FRAME_GAP, Face, RADIUS_LG, SIDEBAR, TEXT_BODY, TEXT_META, TITLEBAR, Theme, icon},
    words::Words,
    work::Source,
};
use api::{
    Empty, MessageId, ProjectId, QuestionId, RequestId, ThreadId, TurnId, accounts,
    messages::{self, Decision, Part},
    permissions, projects, providers, pulls,
    questions::{self, QuestionAnswer},
    steps::{Steps, StepsParams},
    team,
    threads::{self, Open, UpdateParams},
    turns,
};
use egui::{Context, Id, Key, Modifiers, Popup, Pos2, Rect, StrokeKind, Ui, UiBuilder, pos2, text::LayoutJob, vec2};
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
}

/// What a person asked for, wherever they did.
#[derive(Clone, Debug)]
pub enum Order {
    Show(Shown),
    Send(Shown, String),
    Stop,
    Decide(RequestId, Decision, bool),
    Pick(QuestionId, String),
    Answer(QuestionId, QuestionAnswer),
    Skip(QuestionId),
    Change(UpdateParams),
    Older(ThreadId, MessageId),
    /// Opens a turn as far as this.
    Unfold(TurnId, Unfolded),
    Fold(Fold),
    /// Shows the experiments, and switches one of them.
    Experiments,
    Try(Experiment),
    /// Takes back a prompt, to write it again.
    Edit(MessageId),
    /// Gives back what was taken.
    PutBack(MessageId),
    /// The same prompt once more.
    Again(TurnId),
    /// Goes on with a turn that was cut.
    Resume(TurnId),
    Fork(MessageId),
    /// Opens the score of the team, or closes it.
    Score,
    /// Opens what the agent changed in its files, or closes it.
    Changes,
    /// All the lines of one of these files, or a few.
    WholeFile(usize),
    Fetch(Picture),
    /// Shows a picture large, by its name.
    Look(Picture, String),
    Copy(String),
    Visit(String),
}

pub struct App {
    link: Link,
    store: Store,
    words: &'static Words,
    shown: Shown,
    /// Where the person was before, and where they came back from.
    past: Vec<Shown>,
    future: Vec<Shown>,
    sidebar: Sidebar,
    timeline: Timeline,
    composer: Composer,
    changes: Changes,
    looked: Option<(Picture, String)>,
    folder: PathBuf,
    experiments: Experiments,
    /// Their list is open.
    trying: bool,
}

impl App {
    /// A window on the core whose data folder this is.
    pub fn new(ctx: &Context, folder: PathBuf, words: &'static Words) -> anyhow::Result<Self> {
        Theme::install(ctx);
        let wake = ctx.clone();
        let mut app = Self {
            experiments: Experiments::read(&folder),
            trying: false,
            folder: folder.clone(),
            link: Link::new(folder, move || wake.request_repaint())?,
            store: Store::default(),
            words,
            shown: Shown::Nothing,
            past: Vec::new(),
            future: Vec::new(),
            sidebar: Sidebar::default(),
            timeline: Timeline::default(),
            composer: Composer::default(),
            changes: Changes::default(),
            looked: None,
        };
        app.try_out();
        Ok(app)
    }

    /// The one place that asks what is on.
    fn try_out(&mut self) {
        let [wave, score] = [Experiment::Wave, Experiment::Score].map(|one| self.experiments.is_on(one));
        self.timeline.try_out(wave, score);
    }

    fn hear(&mut self, ctx: &Context, news: News) {
        match &news {
            News::Connected => self.greet(),
            News::Forked(thread) => self.visit(Shown::Thread(thread.id)),
            News::Again(open, prompt) => self.send(open.thread, prompt.clone()),
            News::Created(thread, prompt) => {
                self.go(Shown::Thread(thread.id));
                self.send(thread.id, prompt.clone());
            }
            News::NotSent(shown, prompt, _) => self.composer.restore(*shown, prompt),
            News::TakenBack(open, prompt) if self.shown == Shown::Thread(open.thread) => {
                self.composer.restore(self.shown, prompt);
            }
            News::Older(thread, older, _) if self.shown == Shown::Thread(*thread) => self.timeline.shifted(older.len()),
            // An answer that comes after the person went elsewhere.
            News::Opened(open) | News::TakenBack(open, _) if self.shown != Shown::Thread(open.thread) => return,
            News::ThreadGone(thread) if self.shown == Shown::Thread(*thread) => self.shown = Shown::Nothing,
            News::Turn(turn) if turn.finished_at.is_some() && self.changes.thread == Some(turn.thread_id) => {
                self.changes.ask(&self.link);
            }
            News::Turned(thread) if self.shown == Shown::Thread(*thread) => self.open(*thread, None),
            News::Stirred(thread) if self.shown == Shown::Thread(*thread) => self.team(*thread),
            _ => {}
        }
        let formed = if let News::Team(thread, _) = &news { Some(*thread) } else { None };
        match news {
            News::Picture(picture, Some(image)) => picture.keep(ctx, image),
            News::Changed(thread, changes) if self.changes.thread == Some(thread) => self.changes.came(changes),
            News::Diff(thread, diff) if self.changes.thread == Some(thread) => self.changes.read(*diff),
            news => self.store.apply(news),
        }
        formed.into_iter().for_each(|thread| self.works(thread));
        if self.shown == Shown::Nothing
            && let Some(project) = self.store.projects.iter().max_by_key(|project| project.created_at.0)
        {
            self.shown = Shown::Draft(project.id);
        }
    }

    /// Asks for everything the window shows: the core is new, or was away.
    fn greet(&self) {
        self.link.ask::<projects::List>(Empty {}, |answer| News::or_refused(answer, News::Projects));
        self.link.ask::<accounts::List>(Empty {}, |answer| News::or_refused(answer, News::Accounts));
        self.link.ask::<providers::List>(Empty {}, |answer| {
            News::or_refused(answer, |listing| News::Providers(readable(&listing.loaded)))
        });
        self.link.ask::<threads::List>(threads::ListParams::default(), |answer| News::read(answer, News::Threads));
        if let Shown::Thread(thread) = self.shown {
            self.open(thread, None);
        }
    }

    fn open(&self, thread_id: ThreadId, previous: Option<ThreadId>) {
        let params = threads::GetParams {
            thread_id,
            around: None,
            limit: Some(PAGE),
            max_bytes: Some(PAGE_BYTES),
            open: Some(Open { previous, mark_read: true }),
        };
        self.link.ask::<threads::Get>(params, |answer| {
            News::read(answer, |snapshot| News::Opened(Box::new(Conversation::from(snapshot))))
        });
        self.team(thread_id);
        self.link.ask::<pulls::Linked>(pulls::LookParams { thread_id, refresh: false }, move |answer| {
            // There may be no way to ask GitHub.
            answer.map_or(News::Done, |pulls| News::Pulls(thread_id, pulls))
        });
    }

    /// Asks who works for a conversation.
    fn team(&self, thread_id: ThreadId) {
        self.link.ask::<team::Get>(team::GetParams { thread_id }, move |answer| {
            News::or_refused(answer, |team| News::Team(thread_id, Box::new(team)))
        });
    }

    /// Asks what each of them did since they were given work.
    fn works(&self, thread: ThreadId) {
        let team = self.store.open.as_ref().and_then(|open| open.team.as_ref());
        let Some(team) = team.filter(|_| self.timeline.score.is_some()) else { return };
        let thread_ids = team.members.iter().map(|member| member.thread).collect();
        self.link.ask::<Steps>(StepsParams { thread_ids, since: Some(team.from) }, move |answer| {
            News::or_refused(answer, |works| News::Worked(thread, works.turns))
        });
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
        self.store.open = None;
        self.changes = Changes::default();
    }

    fn visit(&mut self, to: Shown) {
        if to != self.shown {
            self.past.push(self.shown);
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

    /// The conversation `by` places further in the list.
    fn step(&mut self, by: isize) {
        let threads = self.sidebar.rows(&self.store);
        let here = threads.iter().position(|thread| Shown::Thread(*thread) == self.shown);
        let to = here.map_or(0, |here| (here as isize + by).rem_euclid(threads.len() as isize) as usize);
        if let Some(thread) = threads.get(to) {
            self.visit(Shown::Thread(*thread));
        }
    }

    /// The conversation on screen.
    const fn thread(&self) -> Option<ThreadId> {
        if let Shown::Thread(thread) = self.shown { Some(thread) } else { None }
    }

    /// Does what a person asked for, unless what it is about went away.
    fn obey(&mut self, ctx: &Context, order: Order) -> Option<()> {
        let done = |answer| News::or_refused(answer, |_| News::Done);
        match order {
            Order::Show(to) => self.visit(to),
            Order::Send(Shown::Thread(thread), prompt) => self.send(thread, prompt),
            Order::Send(shown @ Shown::Draft(project), prompt) => self.begin(shown, project, prompt),
            Order::Send(Shown::Nothing, _) => {}
            Order::Stop => {
                let turn = self.store.open.as_ref()?.running()?;
                let params = turns::StopParams { thread_id: turn.thread_id, expected_turn_id: Some(turn.id) };
                self.link.ask::<turns::Stop>(params, |answer| News::or_refused(answer, |_| News::Done));
            }
            Order::Decide(request_id, decision, always) => {
                self.link.ask::<permissions::Answer>(permissions::AnswerParams { request_id, decision, always }, done);
            }
            Order::Pick(question, option) => {
                let answer = self.composer.pick(self.store.open.as_ref()?, question, option)?;
                self.obey(ctx, answer)?;
            }
            Order::Answer(question_id, answer) => {
                let thread_id = self.thread()?;
                self.link.ask::<questions::Answer>(questions::AnswerParams { thread_id, question_id, answer }, done);
            }
            Order::Skip(question_id) => {
                let thread_id = self.thread()?;
                self.link.ask::<questions::Skip>(questions::SkipParams { thread_id, question_id }, done);
            }
            Order::Change(params) => {
                self.link.ask::<threads::Update>(params, |answer| News::or_refused(answer, |_| News::Done));
            }
            Order::Older(thread, before) => self.older(thread, before),
            Order::Unfold(turn, open) => {
                self.timeline.unfold(turn, open);
                if let Unfolded::Steps(Some(step)) = open {
                    self.complete(step);
                }
            }
            Order::Fold(fold) => {
                self.timeline.fold(fold);
                for step in edits::changers(self.store.open.as_ref()?, fold) {
                    self.complete(step);
                }
            }
            Order::Experiments => self.trying = true,
            Order::Try(one) => {
                if let Err(error) = self.experiments.turn(one, &self.folder) {
                    self.store.problem = Some(error.to_string());
                }
                self.try_out();
                self.works(self.thread()?);
            }
            Order::Edit(message) => back::take(&self.link, self.thread()?, message, true),
            Order::Again(turn) => {
                let prompt = self.store.open.as_ref()?.prompt(turn)?;
                back::take(&self.link, self.thread()?, prompt, false);
            }
            Order::PutBack(message) => back::give(&self.link, self.thread()?, message),
            Order::Resume(turn) => back::resume(&self.link, self.thread()?, turn),
            Order::Fork(message) => back::fork(&self.link, self.thread()?, message),
            Order::Score => self.timeline.score.iter_mut().for_each(|score| score.open = !score.open),
            Order::Changes => {
                let open = self.thread().filter(|thread| self.changes.thread != Some(*thread));
                self.changes = Changes::of(open);
                self.changes.ask(&self.link);
            }
            Order::WholeFile(file) => self.changes.whole(file),
            Order::Fetch(picture) => picture.fetch(&self.link, self.store.open.as_ref()?),
            Order::Look(picture, name) => {
                let side = ctx.content_rect().size().max_elem();
                self.looked = Some((picture.at(side, ctx.pixels_per_point()), name));
            }
            Order::Copy(text) => ctx.copy_text(text),
            Order::Visit(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
        }
        Some(())
    }

    fn older(&self, thread_id: ThreadId, before: MessageId) {
        let (limit, max_bytes) = (Some(PAGE), Some(PAGE_BYTES));
        let params =
            messages::ListParams { thread_id, before: Some(before), after: None, from: None, limit, max_bytes };
        self.link.ask::<messages::List>(params, move |answer| {
            News::or_refused(answer, |older| News::Older(thread_id, page(&older.messages), older.before))
        });
    }

    /// Fetches all of a part that a person opened, when the page only had a light copy of it.
    fn complete(&self, (message_id, index): Source) -> Option<()> {
        let open = self.store.open.as_ref()?;
        let thread_id = open.thread;
        let whole = move |part| News::Part(thread_id, message_id, index, Box::new(part));
        match open.part(message_id, index)? {
            Part::Tool(call) => {
                let light = [call.input_deferred, call.output_deferred, call.documents_deferred];
                light.contains(&Some(true)).then_some(())?;
                let params = messages::ToolParams { thread_id, message_id, tool_id: call.tool_id.clone() };
                self.link.ask::<messages::ToolPart>(params, move |answer| {
                    News::read(answer.map(|answer| answer.part), whole)
                });
            }
            Part::Thinking(thought) => {
                thought.text_deferred.filter(|light| *light)?;
                let light = messages::Thinking { text_deferred: None, ..thought.clone() };
                let params = messages::PartParams { thread_id, message_id, part_index: index };
                self.link.ask::<messages::ThinkingText>(params, move |answer| {
                    News::or_refused(answer, |all| {
                        whole(Part::Thinking(messages::Thinking { text: all.text, ..light }))
                    })
                });
            }
            _ => {}
        }
        Some(())
    }

    fn send(&mut self, thread_id: ThreadId, prompt: String) {
        self.timeline.go_to_end();
        let params = turns::StartParams {
            thread_id,
            prompt: prompt.clone(),
            attachments: Vec::new(),
            attachment_ids: Vec::new(),
            expected_selection_version: None,
            client_request_id: None,
        };
        self.link.ask::<turns::Start>(params, move |answer| match answer {
            Ok(turn) => News::Turn(turn.into()),
            Err(problem) => News::NotSent(Shown::Thread(thread_id), prompt, problem.message),
        });
    }

    /// Creates the conversation of a draft, whose prompt follows it.
    fn begin(&self, shown: Shown, project_id: ProjectId, prompt: String) {
        let provider_id = self.store.first_provider().to_string();
        let last = self.store.last().filter(|thread| thread.provider_id == provider_id);
        let account = last.map(|thread| thread.account_id).or_else(|| {
            self.store.accounts.iter().find(|account| account.provider_id == provider_id).map(|account| account.id)
        });
        let Some(account_id) = account else { return };
        let params = threads::CreateParams {
            project_id,
            provider_id,
            account_id,
            title: None,
            cwd: None,
            worktree: None,
            model: last.and_then(|thread| thread.model.clone()),
            effort: last.and_then(|thread| thread.effort.clone()),
            speed: None,
            permission_mode: last.map(|thread| thread.permission_mode),
            incognito: false,
            context: None,
            subscribe: false,
        };
        self.link.ask::<threads::Create>(params, move |answer| {
            let made = answer.map_err(|problem| problem.message);
            match made.and_then(|thread| thread.read().map_err(|error| error.to_string())) {
                Ok(thread) => News::Created(Box::new(thread), prompt),
                Err(reason) => News::NotSent(shown, prompt, reason),
            }
        });
    }

    fn keys(&mut self, ui: &Ui, orders: &mut Vec<Order>) {
        let pressed = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
        if pressed(Modifiers::ALT, Key::ArrowUp) {
            self.step(-1);
        }
        if pressed(Modifiers::ALT, Key::ArrowDown) {
            self.step(1);
        }
        if pressed(Modifiers::ALT, Key::ArrowLeft) {
            self.back();
        }
        if pressed(Modifiers::ALT, Key::ArrowRight) {
            self.forward();
        }
        if pressed(Modifiers::COMMAND, Key::S) {
            self.sidebar.hidden = !self.sidebar.hidden;
        }
        if pressed(Modifiers::COMMAND, Key::N) {
            orders.extend(self.project().map(|project| Order::Show(Shown::Draft(project))));
        }
        let running = self.store.open.as_ref().is_some_and(|open| open.running().is_some());
        if running
            && self.looked.is_none()
            && !self.trying
            && !Popup::is_any_open(ui.ctx())
            && pressed(Modifiers::NONE, Key::Escape)
        {
            orders.push(Order::Stop);
        }
    }

    /// The project a new conversation goes in: the one in view.
    fn project(&self) -> Option<ProjectId> {
        match self.shown {
            Shown::Draft(project) => Some(project),
            Shown::Thread(thread) => self.store.thread(thread)?.project_id,
            Shown::Nothing => Some(self.store.projects.first()?.id),
        }
    }

    /// The bar over the list, then the one over the page.
    fn bars(&mut self, ui: &Ui, set: &Setter, page: Rect, orders: &mut Vec<Order>) {
        const MIDDLE: f32 = 23.0;
        let words = set.words;
        if !self.sidebar.hidden {
            if icon_button(ui, set, pos2(24.0, MIDDLE), icon::ARROW_LEFT, 16.0, words.back, !self.past.is_empty()) {
                self.back();
            }
            let forth = !self.future.is_empty();
            if icon_button(ui, set, pos2(58.0, MIDDLE), icon::ARROW_RIGHT, 16.0, words.forward, forth) {
                self.forward();
            }
            if icon_button(ui, set, pos2(296.0, MIDDLE), icon::PLUS, 16.0, words.new_conversation, true) {
                orders.extend(self.project().map(|project| Order::Show(Shown::Draft(project))));
            }
        }
        let panel = if self.sidebar.hidden { icon::PANEL_OPEN } else { icon::PANEL_CLOSE };
        if icon_button(ui, set, pos2(page.left() + 22.0, MIDDLE), panel, 16.0, words.sidebar, true) {
            self.sidebar.hidden = !self.sidebar.hidden;
        }
        if icon_button(ui, set, pos2(page.right() - 22.0, MIDDLE), icon::FLASK, 16.0, words.experiments, true) {
            orders.push(Order::Experiments);
        }
        let Shown::Thread(thread) = self.shown else { return };
        let Some(thread) = self.store.thread(thread) else { return };
        let project = self.store.projects.iter().find(|project| Some(project.id) == thread.project_id);
        let mut left = page.left() + 47.0;
        let muted = |text: &str| set.line(text, Theme::text(Face::Text, TEXT_BODY, set.theme.muted), 260.0);
        let title = Theme::text(Face::Title, TEXT_BODY, set.theme.foreground);
        let title = set.line(&thread.title, title, page.right() - left - 300.0);
        for galley in [project.map(|project| muted(&project.name)), Some(muted("/")), Some(title)].into_iter().flatten()
        {
            let width = galley.size().x;
            ui.painter().galley(pos2(left, MIDDLE - galley.size().y / 2.0), galley, set.theme.muted);
            left += width + 11.0;
        }
    }

    /// A conversation that has not begun: where it will, and the box in the middle of the page.
    fn draft(&mut self, ui: &mut Ui, set: &Setter, page: Rect, project: ProjectId, orders: &mut Vec<Order>) {
        let Some(project) = self.store.projects.iter().find(|known| known.id == project) else { return };
        let title = Theme::text(Face::Title, 24.0, set.theme.foreground);
        let title = set.line(format!("{} {}", set.words.start_in, project.name), title, page.width() - 40.0);
        let mut place = LayoutJob::default();
        let muted = |face| Theme::text(face, TEXT_META, set.theme.muted);
        place.append(set.words.in_folder, 0.0, muted(Face::Text));
        place.append(&project.path, 6.0, muted(Face::Mono));
        let path = set.job(place);
        let center = pos2(page.center().x, page.top() + page.height() * 0.354);
        let mut sheet = Sheet::default();
        sheet.text(center - title.size() / 2.0, title);
        sheet.text(center + vec2(0.0, 48.0) - path.size() / 2.0, path);
        sheet.draw(ui, Id::unique("draft"), Pos2::ZERO, orders);
        let width = (page.width() - 40.0).min(COLUMN);
        let area = Rect::from_min_size(pos2(page.center().x - width / 2.0, center.y + 79.0), vec2(width, 0.0));
        self.composer.show(ui, set, &self.store, self.shown, area, orders);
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
        let width = (page.width() - 40.0).min(COLUMN);
        let foot = Rect::from_min_max(
            pos2(page.center().x - width / 2.0, page.top()),
            pos2(page.center().x + width / 2.0, page.bottom() - 17.0),
        );
        let above = pos2(page.right() - 1.0, foot.bottom() - self.composer.height);
        let view = Rect::from_min_max(page.min + vec2(1.0, 1.0), above);
        ui.scope_builder(UiBuilder::new().max_rect(view).id_salt("timeline"), |ui| {
            ui.set_clip_rect(view);
            self.timeline.show(ui, set, &self.store, orders);
        });
        self.composer.show(ui, set, &self.store, self.shown, foot, orders);
    }

    /// What went wrong, until it is dismissed.
    fn problem(&mut self, ui: &Ui, set: &Setter, page: Rect) {
        let lost = (!self.store.connected).then_some(set.words.looking);
        let Some(said) = self.store.problem.as_deref().or(lost) else { return };
        let galley = set.line(said, Theme::text(Face::Text, TEXT_META, set.theme.foreground), page.width() - 120.0);
        let size = galley.size() + vec2(58.0, 16.0);
        let rect = Rect::from_center_size(pos2(page.center().x, page.top() + 30.0), size);
        ui.painter().rect(rect, RADIUS_LG, set.theme.surface_2, Theme::hairline(set.theme.edge), StrokeKind::Inside);
        ui.painter().galley(rect.min + vec2(16.0, 8.0), galley, set.theme.foreground);
        if self.store.problem.is_some() {
            let close = pos2(rect.right() - 20.0, rect.center().y);
            if icon_button(ui, set, close, icon::CLOSE, 14.0, set.words.dismiss, true) {
                self.store.problem = None;
            }
        }
    }

    /// What covers all of the window: the experiments, a picture shown large.
    fn over(&mut self, ui: &mut Ui, set: &Setter, orders: &mut Vec<Order>) {
        if self.trying {
            self.trying = self.experiments.show(ui.ctx(), set, orders);
        }
        if let Some((picture, name)) = &self.looked {
            let (stays, asks) = picture.look(ui, name);
            orders.extend(asks.then_some(Order::Fetch(*picture)));
            self.looked.take_if(|_| !stays);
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
        self.keys(ui, &mut orders);

        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0, set.theme.frame);
        let left = if self.sidebar.hidden { FRAME_GAP } else { SIDEBAR + FRAME_GAP };
        let mut page = Rect::from_min_max(pos2(left, TITLEBAR), all.max - vec2(FRAME_GAP, FRAME_GAP));
        let panel = self.changes.thread.map(|_| changes::place(page));
        if let Some(panel) = panel.filter(|panel| *panel != page) {
            page.max.x = panel.left() - FRAME_GAP;
        }
        ui.painter().rect_filled(page, RADIUS_LG, set.theme.background);
        ui.painter().rect_stroke(page, RADIUS_LG, Theme::hairline(set.theme.frame_edge), StrokeKind::Inside);
        if !self.sidebar.hidden {
            self.sidebar.show(ui, &set, &self.store, self.shown, &mut orders);
        }
        self.bars(ui, &set, page, &mut orders);
        match self.shown {
            Shown::Nothing => {
                let said = meta(&set, if self.store.connected { set.words.no_project } else { "" }, set.theme.muted);
                ui.painter().galley(page.center() - said.size() / 2.0, said, set.theme.muted);
            }
            Shown::Draft(project) => self.draft(ui, &set, page, project, &mut orders),
            Shown::Thread(_) => self.conversation(ui, &set, page, &mut orders),
        }
        if let Some(panel) = panel {
            self.changes.show(ui, &set, &self.link, panel, &mut orders);
        }
        self.problem(ui, &set, page);
        self.over(ui, &set, &mut orders);
        for order in orders {
            self.obey(&ctx, order);
            ctx.request_repaint();
        }
        pictures::sweep(&ctx);
    }
}
