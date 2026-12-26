//! What a person can ask for, and what comes of it.

use super::{App, Shown};
use crate::{
    aside::Aside,
    ask::Ask,
    back, choices,
    composer::Composer,
    edits,
    export::{self, Export},
    facts::Facts,
    files::Given,
    kept::Kept,
    mochis::{Sheet, What},
    naming::{Named, Naming, same},
    pages::Page,
    panel,
    pictures::Picture,
    portraits,
    runs::Fold,
    search::{Search, Sought},
    store::{Change, News},
    strip::Open as Unfolded,
    terminal,
    texts::Text,
    waiting::Wish,
};
use api::{
    MessageId, ProjectId, ThreadId, Time, TurnId,
    composer::{Choice, Queued},
    projects,
    rules::{Items, Name},
    settings::{self, FavoriteModel, ModelFavorite, ModelFavorites},
    terminals::MOST,
    threads::{self, UpdateParams},
    turns,
};
use egui::Context;
use serde_json::Value;

const NO_AGENT: Text =
    Text("No agent is ready: sign in to one first", "Aucun agent n'est prêt : connectez-vous d'abord à l'un d'eux");

/// What a person asked for, wherever they did.
#[derive(Clone, Debug)]
pub enum Order {
    Show(Shown),
    /// One of the commands, by its name.
    Run(String),
    /// Opens the search of a conversation, or of a project.
    Seek(Sought),
    /// A prompt, for when the conversation is free, or in the place of what runs.
    Send(Shown, Box<Queued>, bool),
    /// What the next prompt runs on.
    Choose(Choice),
    /// Reads the models of an agent, from the agent itself when the person asks again.
    Models(String, bool),
    /// Gives a star to a model of an agent, or takes it: its id and its name.
    Star(String, String, String),
    /// Asks something beside the turn, or puts its answer away.
    Aside(String),
    Unaside,
    /// Why nothing came of what the person asked, until they put it away.
    Say(Text),
    Dismiss,
    /// Asks which files go with the prompt, or which folder of them.
    Files {
        folder: bool,
    },
    Attach(Vec<Given>),
    /// Names a file in what is being written.
    Mention(String),
    TakeOut(u64),
    Waiting(Wish),
    /// Looks for the files of a project.
    Find(ProjectId, String),
    Stop,
    Back,
    Forward,
    /// Chooses an option of the question in view.
    Pick(String),
    /// Puts a project a place higher in the list, or lower.
    Shift(ProjectId, bool),
    /// Opens a conversation at one of its messages.
    Read(ThreadId, MessageId),
    /// Asks for the conversations of a project that were put away.
    PutAway(ProjectId),
    /// Shows the folders in one of the machine, to choose that of a new project.
    Browse(Option<String>),
    /// Asks for another name, from the one it has.
    Name(Named, String),
    /// Asks what the list does not say of a conversation that is on screen.
    Learn(ThreadId),
    Older(ThreadId, MessageId),
    /// Opens a turn as far as this.
    Unfold(TurnId, Unfolded),
    Fold(Fold),
    /// Has the core do or say something, which touches nothing of the window before the answer.
    Ask(Ask),
    /// Changes a setting, by its key.
    Set(&'static str, Value),
    /// Opens a page of the settings, on one of them when it is named.
    Setting(Page, Option<&'static str>),
    /// Takes back a prompt, to write it again.
    Edit(MessageId),
    /// Gives back what was taken.
    PutBack(MessageId),
    /// The same prompt once more.
    Again(TurnId),
    /// Opens the score of the team, or closes it.
    Score,
    Panel(panel::Wish),
    Terminal(terminal::Wish),
    /// Opens the settings or the brain of a mochi over its conversation, or the form of a new one, or closes them.
    Mochi(Option<What>),
    /// Drops what was shown once.
    Unlearn(fn(&mut Facts)),
    Fetch(Picture),
    /// Asks for the picture that a mochi wears.
    Portrait(String),
    /// Shows a picture large, by its name.
    Look(Picture, String),
    Copy(String),
    /// Reads all of a conversation, then copies or keeps it as a text.
    Export(ThreadId, export::To),
    Visit(String),
}

impl App {
    /// Does what a person asked for, unless what it is about went away.
    pub(super) fn obey(&mut self, ctx: &Context, order: Order) -> Option<()> {
        match order {
            Order::Show(to) => self.visit(to),
            Order::Read(thread, message) => {
                self.visit(Shown::Thread(thread));
                self.timeline.goal = Some(message);
            }
            Order::Run(id) => self.run(ctx, &id)?,
            Order::Seek(sought) => self.seek(sought),
            Order::Send(Shown::Draft(project), prompt, _) => self.begin(project, *prompt),
            // It has nowhere to go yet.
            Order::Send(Shown::Nothing, prompt, _) => {
                self.composer.drafts.of(Shown::Nothing).back(*prompt);
                self.obey(ctx, Order::Browse(None))?;
            }
            Order::Send(shown, prompt, now) => {
                self.timeline.go_to_end();
                self.composer.drafts.of(shown).send(*prompt, now);
            }
            Order::Choose(choice) => self.choose(choice),
            Order::Models(agent, refresh) => self.models(agent, refresh),
            Order::Star(agent, model, name) => self.star(agent, model, name),
            Order::Aside(question) => {
                let thread = self.shown.thread()?;
                self.obey(ctx, Order::Unaside);
                self.store.problem = None;
                self.composer.aside = Some(Aside::ask(&self.link, thread, question));
            }
            Order::Unaside => self.composer.aside.take()?.leave(&self.link),
            Order::Say(text) => self.store.problem = Some(self.words.say(text).into()),
            Order::Dismiss => self.store.problem = None,
            Order::Files { folder } => self.composer.choose(&self.link, self.shown, folder),
            Order::Attach(given) => self.composer.attach(&self.link, self.shown, given),
            Order::TakeOut(number) => self.composer.drafts.of(self.shown).take_out(number),
            Order::Waiting(wish) => self.composer.drafts.of(self.shown).grant(wish),
            Order::Find(project, query) => Composer::find(&self.link, project, query),
            Order::Stop => self.stop()?,
            Order::Back => self.back(),
            Order::Forward => self.forward(),
            Order::Pick(option) => {
                let asked = self.question()?.clone();
                let answer = self.composer.pick(&asked, option)?;
                self.obey(ctx, answer)?;
            }
            Order::Shift(project, up) => self.sidebar.shift(project, up),
            Order::Mention(path) => self.composer.mention(ctx, self.shown, &path),
            Order::PutAway(project) => self.put_away(project),
            Order::Browse(path) => {
                self.folders.get_or_insert_default();
                self.link.ask::<projects::Browse>(projects::BrowseParams { path }, News::Browsed);
            }
            Order::Name(what, name) => self.sidebar.naming = Some(Naming::of(what, name)),
            Order::Learn(thread) => self.learn(thread),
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
            Order::Ask(ask) => ask.run(&self.link),
            Order::Set(key, value) => self.set(ctx, key, value)?,
            Order::Setting(page, key) => {
                self.pages.goal = key;
                self.visit(Shown::Settings(page));
            }
            Order::Edit(message) => back::take(&self.link, self.shown.thread()?, message, true),
            Order::Again(turn) => {
                let prompt = self.store.open.as_ref()?.prompt(turn)?;
                back::take(&self.link, self.shown.thread()?, prompt, false);
            }
            Order::PutBack(message) => back::give(&self.link, self.shown.thread()?, message),
            Order::Score => self.timeline.score.iter_mut().for_each(|score| score.open = !score.open),
            Order::Panel(wish) => self.grant(wish)?,
            Order::Terminal(wish) => self.terminal(ctx, wish),
            Order::Mochi(what) => self.open_sheet(what),
            Order::Unlearn(what) => what(&mut self.store.facts),
            Order::Fetch(picture) => picture.fetch(&self.link, self.store.open.as_ref()?),
            Order::Portrait(avatar) => portraits::fetch(&self.link, avatar),
            Order::Look(picture, name) => {
                let side = ctx.content_rect().size().max_elem();
                self.looked = Some((picture.at(side, ctx.pixels_per_point()), name));
            }
            Order::Copy(text) => ctx.copy_text(text),
            Order::Export(thread, to) => Export::of(thread, to).read(&self.link, None),
            Order::Visit(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
        }
        Some(())
    }

    fn seek(&mut self, sought: Sought) {
        self.search = Some(Search::of(sought));
        // Those that were put away are found too.
        let params = threads::ListParams { project_id: None, include_archived: true };
        self.link.try_ask::<threads::List>(params, |answer| News::read(answer, Change::PutAway));
    }

    fn stop(&self) -> Option<()> {
        let turn = self.store.open.as_ref()?.running()?;
        self.tell::<turns::Stop>(turns::StopParams { thread_id: turn.thread_id, expected_turn_id: Some(turn.id) });
        Some(())
    }

    /// Changes a setting where it is: in what the window keeps, or in the core, which takes the whole of what has a
    /// name and says all of them again.
    fn set(&mut self, ctx: &Context, key: &str, value: Value) -> Option<()> {
        let mut parts = key.split('.');
        let top = parts.next()?;
        let mut whole = match top {
            "window" => serde_json::to_value(&self.sidebar.kept).ok()?,
            _ => self.store.settings.get(top).cloned().unwrap_or_default(),
        };
        *parts.fold(&mut whole, |at, part| &mut at[part]) = value;
        if top != "window" {
            let params = [(top.to_string(), whole)].into_iter().collect();
            self.link.keep::<settings::Set>(params, |settings| Change::Settings(Box::new(settings)));
            return Some(());
        }
        let before = self.sidebar.kept.display.done;
        self.sidebar.kept = serde_json::from_value::<Kept>(whole).ok()?;
        self.wear(ctx);
        self.try_out();
        if self.sidebar.kept.display.done != before {
            self.list();
        }
        Some(())
    }

    /// The pages of a mochi show what is known of it now.
    fn open_sheet(&mut self, what: Option<What>) {
        self.store.facts.drop_pages();
        self.sheet = what.map(Sheet::of);
        self.ask_page();
    }

    fn grant(&mut self, wish: panel::Wish) -> Option<()> {
        let thread = self.shown.thread()?;
        self.panel.grant(wish, &mut self.sidebar.kept.panel, (&self.link, &self.store), thread);
        Some(())
    }

    fn terminal(&mut self, ctx: &Context, wish: terminal::Wish) {
        let problem = self.drawer.grant(ctx, wish, &mut self.sidebar.kept.shells, &self.store.shells);
        self.store.problem = problem.map(|text| self.words.fill(text, MOST)).or(self.store.problem.take());
    }

    /// What the next prompt runs on: of the conversation in view, or of the one that begins here.
    fn choose(&mut self, choice: Choice) {
        let Shown::Thread(id) = self.shown else {
            return self.composer.drafts.of(self.shown).choose(choice);
        };
        let Some(thread) = self.store.threads.get_mut(id) else {
            return;
        };
        let was = choices::of(thread);
        let params = UpdateParams {
            account_id: (was.account_id != choice.account_id).then_some(choice.account_id),
            model: (was.model != choice.model).then(|| choice.model.clone()),
            effort: (was.effort != choice.effort).then(|| choice.effort.clone()),
            speed: choice.speed.clone().filter(|speed| was.speed.as_ref() != Some(speed)),
            permission_mode: (was.permission_mode != choice.permission_mode).then_some(choice.permission_mode),
            ..same(id)
        };
        // It is what the person sees at once; the core says it again, or what it is in its place.
        if was.provider_id == choice.provider_id {
            choices::put(thread, choice.clone());
            let (left, last) = self.store.choosing.entry(id).or_insert_with(|| (0, choice.clone()));
            (*left, *last) = (*left + 1, choice);
            self.link.try_ask::<threads::Update>(params, move |answer| {
                News::Chosen(id, answer.err().map(|problem| problem.message))
            });
        } else {
            self.tell::<threads::Update>(params);
        }
    }

    /// Every device has the same stars: the list that changed last is the one they keep.
    fn star(&mut self, agent: String, id: String, name: String) {
        let stars = &mut self.store.favorites;
        let before = stars.len();
        stars.retain(|star| star.provider_id.0 != agent || star.model.id.0 != id);
        if stars.len() == before {
            let model = FavoriteModel { id: Name(id), name: Name(name) };
            stars.push(ModelFavorite { provider_id: Name(agent), model, account: None });
        }
        let list = ModelFavorites { at: Time::now().0.unsigned_abs(), items: Items(stars.clone()) };
        if let Ok(list) = serde_json::to_value(list) {
            self.tell::<settings::Set>([("modelFavorites".to_string(), list)].into_iter().collect());
        }
    }

    /// Creates the conversation of a draft, whose prompt follows it.
    fn begin(&mut self, project_id: ProjectId, prompt: Queued) {
        let shown = Shown::Draft(project_id);
        let written = self.composer.drafts.of(shown);
        let worktree = written.worktree.take().filter(|on| *on).map(|_| threads::NewWorktree::default());
        let chosen = written.choice.take().or_else(|| choices::first(&self.store));
        let Some(Choice { provider_id, account_id, permission_mode, model, effort, speed }) = chosen else {
            self.composer.drafts.of(shown).back(prompt);
            self.store.problem = Some(self.words.say(NO_AGENT).into());
            return;
        };
        let params = threads::CreateParams {
            project_id,
            provider_id,
            account_id,
            title: None,
            cwd: None,
            worktree,
            model,
            effort,
            speed: speed.flatten(),
            permission_mode: Some(permission_mode),
            incognito: false,
            context: None,
            client_request_id: None,
            preparation_id: None,
            subscribe: false,
            first: None,
        };
        self.link.try_ask::<threads::Create>(params, move |answer| {
            let made = answer.map_err(|problem| problem.message);
            match made.and_then(|thread| thread.read().map_err(|error| error.to_string())) {
                Ok(thread) => News::Created(Box::new(thread), Some(prompt)),
                Err(reason) => News::NotSent(shown, prompt, reason),
            }
        });
    }
}
