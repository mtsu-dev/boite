//! What a person can ask for, and what comes of it.

use super::{App, Canvas, HOME, Seat, Shown, With, drafting::Handed};
use crate::{
    aside::Aside,
    ask::Ask,
    asks::{answers, setting},
    back,
    composer::{Composer, change, cold},
    desk::{self, sure::Sure},
    drafts, edits,
    export::{self, Export},
    facts::{Facts, Mark},
    files::Given,
    habits::Profile,
    imports::Imports,
    incidents,
    kept::{Kept, part_of},
    menu::{self, Later, Leaving},
    mochis::{Sheet, What, afresh::Afresh, merge::Merging, moves, sheet::dress},
    naming::{Named, Naming},
    pages::Page,
    panel::{self, Brought, Surface},
    pictures::{self, Picture, Seen, Viewer, kept::Stored},
    popover::Pulled,
    portraits,
    runs::Fold,
    search::Sought,
    secret,
    shown::{Want, Which, Word, film},
    sidebar::prompt::Prompt,
    store::{Change, News, Request, Said},
    strip::Open as Unfolded,
    tabs, terminal,
    texts::Text,
    undo::Offer,
    voice,
    waiting::Wish,
    web::Deed,
    whip,
    work::Source,
};
use api::{
    MessageId, MochiId, ProjectId, QuestionId, RunId, ThreadId, TurnId,
    composer::{Choice, Queued},
    messages::Attachment,
    moves::Machines,
    plugins::InspectParams,
    projects,
    questions::AnswerParams,
    settings,
    terminals::MOST,
    threads::{self, CreateParams},
    turns,
};
use egui::Context;
use serde_json::Value;
use std::mem;

/// What a person asked for, wherever they did.
#[derive(Clone, Debug)]
pub enum Order {
    /// What stands there. For the draft of a project, an empty one.
    Show(Shown),
    /// About the tabs over the conversation.
    Tab(tabs::Wish),
    Draft(drafts::Wish),
    /// Takes back what was set aside there, as long as nothing else is written.
    Unstash(Shown),
    /// About a message for a conversation that its provider forgot.
    Cold(cold::Wish),
    Change(change::Wish),
    /// One of the commands, by its name.
    Run(String),
    /// Opens the search of a conversation, or of a project.
    Seek(Sought),
    /// Finds words in the conversation on screen.
    FindHere,
    /// Goes to the box, for the person to write what the mochi in view does first.
    Task,
    /// A prompt, for when the conversation is free, or in the place of what runs.
    Send(Shown, Box<Queued>, bool),
    /// The conversation of a prompt, without what was made ready for it.
    Begin(Shown, Box<Queued>, Box<CreateParams>),
    /// What the next prompt runs on.
    Choose(Choice),
    /// Reads the models of an agent, from the agent itself when the person asks again.
    Models(String, bool),
    /// Gives a star to a model of an agent, or takes it: its id and its name.
    Star(String, String, String),
    /// Asks something beside the turn, or puts its answer away.
    Aside(String),
    Unaside,
    /// About a key that an agent asked for.
    Secret(secret::Wish),
    /// Begins to write what the person says, or ends it.
    Voice(voice::Wish),
    /// Why nothing came of what the person asked, until they put it away.
    Say(Text),
    #[cfg(target_os = "android")]
    Told(String),
    Dismiss,
    /// Shows for a few seconds the way back from what was just done, goes that way, or lets it go.
    Offer(Offer),
    TakeBack,
    LetGo,
    /// Asks which files go with the prompt, or which folder of them.
    Files {
        folder: bool,
    },
    Attach(Vec<Given>),
    /// Names a file in what is being written.
    Mention(String),
    /// Writes something under what is being written.
    Write(String),
    TakeOut(u64),
    Waiting(Wish),
    /// Looks for the files of a project.
    Find(ProjectId, String),
    /// Goes to the end of what was said.
    ToEnd,
    /// Goes to the box, to write.
    Reply,
    Stop,
    Back,
    Forward,
    /// Out of the settings, whichever of their pages were seen.
    Leave,
    /// Goes to another of the questions that wait.
    Question(QuestionId),
    /// Has the box answer this question.
    InWriting(QuestionId),
    /// Chooses an option of the question in view.
    Pick(String),
    /// Answers a question with what was picked.
    Answer(Box<AnswerParams>),
    /// Does what the card of a question asks for, which answers it.
    Apply(QuestionId, Box<Self>),
    /// It was not done, and why: the question waits for another answer.
    NotApplied(QuestionId, String),
    /// Puts a project a place higher in the list, or lower.
    Shift(ProjectId, bool),
    /// Has the window start as this person likes to.
    Profile(Profile),
    /// Opens a conversation at one of its messages.
    Read(ThreadId, MessageId),
    /// Asks once more for the conversation on screen, which could not be read.
    Reopen(ThreadId),
    /// Asks for the conversations of a project that were put away, or for those of all.
    PutAway(Option<ProjectId>),
    /// Asks what every mochi has in hand, once the list shows it.
    Desks,
    /// Shows the folders in one of the machine, to choose that of a new project.
    Browse(Option<String>),
    /// Opens the dialog that brings in a conversation from outside.
    Import(ProjectId),
    /// Asks for another name, from the one it has.
    Name(Named, String),
    /// Asks for the name of a category.
    Category(Prompt),
    /// Asks when a conversation that is put off comes back.
    Later(ThreadId),
    /// Takes a conversation to another project, once the person said what becomes of what runs there.
    Move(ThreadId, menu::To),
    /// Asks which machines a conversation can go to.
    Targets(ThreadId),
    /// Asks what the list does not say of a conversation that is on screen.
    Learn(ThreadId),
    /// A word that is right although no dictionary has it.
    Accept(String),
    Older(ThreadId, MessageId),
    /// Opens a turn as far as this.
    Unfold(TurnId, Unfolded),
    Fold(Fold),
    /// All of a step that the page only has a light copy of.
    Whole(Source),
    /// Has the core do or say something, which touches nothing of the window before the answer.
    Ask(Ask),
    /// Changes a setting, by its key.
    Set(&'static str, Value),
    /// Asks the providers what is left of each account.
    Limits,
    /// How tall what the foot of the list opens is from now on, or its usual height.
    Tall(Pulled, Option<f32>),
    /// Opens a page of the settings, on one of them when it is named.
    Setting(Page, Option<&'static str>),
    /// Has the page of the extensions show what this address would add.
    Preview(Box<InspectParams>),
    /// Takes back a prompt, to write it again.
    Edit(MessageId),
    /// Brings the files of a prompt in the box that is to replace it, and replaces it.
    Bring(MessageId),
    Replace(MessageId),
    /// Gives back what was taken.
    PutBack(MessageId),
    /// The same prompt once more.
    Again(TurnId),
    /// Opens the score of the team, or closes it.
    Score,
    Panel(panel::Wish),
    /// Shows a workflow of this conversation in the panel.
    Follow(ThreadId, RunId),
    Terminal(terminal::Wish),
    /// Opens the settings or the brain of a mochi over its conversation, or the form of a new one, or closes them.
    Mochi(Option<What>),
    /// Opens the dialog that makes several mochis into one, from this one.
    Merge(MochiId),
    /// Asks before its session begins again.
    Afresh(MochiId),
    /// Sends a mochi to another machine, or keeps it here.
    Goes(Box<moves::Wish>),
    /// Drops what was shown once.
    Unlearn(fn(&mut Facts)),
    Fetch(Picture),
    /// The same for one of a box, and what opens those of a box on one of them: the name of its bytes and its own.
    FetchKept(Stored),
    LookKept(Vec<(String, String)>, usize),
    /// Asks which picture a mochi wears from now on, and brings it to the core under this mark.
    Wears(Mark),
    /// Asks for the picture that a mochi wears.
    Portrait(String),
    /// Shows a picture large, by its name.
    Look(Picture, String),
    /// The same for a diagram, by its source.
    Enlarge(String),
    /// Has a picture as it was made.
    Take(Seen, String, pictures::To),
    Copy(String),
    /// Goes to a file by the path that a text gives it.
    Linked(String, With),
    /// Opens a page that an answer has in its text.
    Page(String),
    /// Has a file of the conversation here.
    File(Which, Want),
    /// Something for a film of the conversation.
    Film(Which, film::Wish),
    /// Reads all of a conversation, then copies or keeps it as a text.
    Export(ThreadId, export::To),
    Visit(String),
    /// Does something to a page of the person's own browser, by the name of its tab.
    Web(String, Deed),
    /// What is wanted of a page that an agent published.
    Frame(Which, Word),
    /// Asks once more before it does something.
    Sure(Box<Sure>),
    Design(Canvas),
    /// Something of the window itself, or of the core behind it.
    Desk(desk::Wish),
    /// Goes to the incidents of a project, at this one.
    Incident(ProjectId, Option<u32>),
    Whip(whip::Wish),
    /// Something of the contacts.
    People(crate::people::Wish),
    /// A file of a draft that begins on another machine came, or why it did not.
    Handed(Box<Handed>, Result<Attachment, String>),
    /// The same on another machine than the one in front.
    On(Seat, Box<Order>),
}

impl App {
    /// Does what a person asked for, unless what it is about went away.
    pub(super) fn obey(&mut self, ctx: &Context, order: Order) -> Option<()> {
        #[cfg(target_os = "android")]
        if matches!(order, Order::Send(..)) {
            self.wakes(ctx, true);
        }
        match order {
            Order::Show(to) => self.head(self.holder(to), self.vacant(to)),
            Order::Reopen(thread) => self.reopen(thread),
            Order::Tab(wish) => self.tab(ctx, wish),
            Order::Draft(wish) => self.draft(wish)?,
            Order::Cold(wish) => self.cold(ctx, wish)?,
            Order::Read(thread, message) => {
                self.head(self.holder(Shown::Thread(thread)), Shown::Thread(thread));
                self.timeline.goal = Some(message);
            }
            Order::Run(id) => self.run(ctx, &id)?,
            Order::Seek(sought) => self.seek(sought),
            Order::FindHere => self.find_here(ctx),
            Order::Task => {
                if let Some(aside) = self.panel.steps_aside() {
                    self.grant(aside)?;
                }
                self.composer.called = true;
                ctx.request_repaint();
            }
            Order::Begin(shown, prompt, asked) => self.begin_anew(shown, *prompt, *asked),
            Order::Send(shown, prompt, _) if shown.draft().is_some() => self.begin(ctx, shown, *prompt),
            Order::Send(shown, prompt, now) => {
                let prompt = self.keep_early(shown, prompt, now)?;
                self.timeline.go_to_end();
                let open = self.store.open.as_ref().filter(|open| Shown::Thread(open.thread) == shown);
                let written = self.composer.drafts.of(shown);
                // One at work has it wait over the box.
                if let Some(open) = open.filter(|open| open.running().is_none()) {
                    self.timeline.sends(Some(open));
                    written.goes(prompt.id.clone(), open.messages.last().map(|last| last.head.id));
                }
                written.send(*prompt, now);
            }
            Order::Choose(choice) => self.choose(choice),
            Order::Change(wish) => self.change(wish),
            Order::Models(agent, refresh) => self.models(agent, refresh),
            Order::Star(agent, model, name) => self.star(agent, model, name),
            Order::Aside(question) => {
                let thread = self.shown.thread()?;
                self.obey(ctx, Order::Unaside);
                self.composer.aside = Some(Aside::ask(&self.link, thread, question));
            }
            Order::Voice(wish) => {
                let microphone = &self.sidebar.kept.voice.microphone;
                self.composer.speak(ctx, &self.link, (microphone, self.words), (self.shown, wish));
            }
            Order::Secret(wish) => self.composer.secret.grant(ctx, &self.link, wish),
            Order::Unaside => self.composer.aside.take()?.leave(&self.link),
            Order::Say(text) => self.store.problems.say(self.words.say(text)),
            #[cfg(target_os = "android")]
            Order::Told(why) => self.store.problems.say(why),
            Order::Dismiss => self.store.problems.put_away(),
            Order::Offer(offer) => self.offer(ctx, offer),
            Order::TakeBack => self.take_back(ctx),
            Order::LetGo => drop(self.let_go()),
            Order::Desk(wish) => self.wish(ctx, wish),
            Order::Incident(project, incident) => {
                incidents::go(ctx, (self.hub.seat, project), incident);
                self.visit(Shown::Incidents);
            }
            Order::People(wish) => self.contacts(ctx, wish),
            Order::Files { folder } => self.composer.choose(&self.link, self.shown, folder),
            Order::Attach(given) => {
                // The window stays where something was put.
                self.hub.opens = None;
                self.composer.attach(ctx, &self.link, self.shown, given);
            }
            Order::TakeOut(number) => self.composer.take_out(ctx, number),
            Order::Waiting(wish) => self.composer.drafts.of(self.shown).grant(wish),
            Order::Find(project, query) => Composer::find(&self.link, project, query),
            Order::ToEnd => self.timeline.leaves_for_end(),
            Order::Reply => self.composer.reply(ctx),
            Order::Stop => self.stop()?,
            Order::Back => self.back(),
            Order::Forward => self.forward(),
            Order::Leave => self.leave_pages(),
            Order::Unstash(shown) => self.unstash(ctx, shown),
            Order::Question(asked) => self.composer.turn_to(self.shown.thread()?, asked),
            Order::InWriting(asked) => self.composer.answer(ctx, self.shown.thread()?, asked),
            Order::Pick(option) => {
                let (asked, thread) = (self.question()?.clone(), self.shown.thread()?);
                // A card whose answer is on its way leads nowhere any more.
                let goes = setting::goes(&asked, &option).filter(|_| !self.composer.has_answer(asked.id));
                let sent = self.composer.pick(&asked, option);
                // Enter sends what is picked, unless it is to send something else.
                let answers = self.composer.asked(&self.store, thread).and_then(Request::question).is_some();
                if let Some(answer) = sent {
                    self.obey(ctx, answer)?;
                } else if answers || (asked.thread_id == thread && self.composer.is_blank(self.shown)) {
                    self.composer.reply(ctx);
                }
                if let Some(goes) = goes {
                    self.obey(ctx, goes)?;
                }
            }
            // Pressed twice, it leaves once.
            Order::Answer(answer) => {
                if self.composer.answers(answer.question_id) {
                    self.obey(ctx, answers::sends(*answer))?;
                }
            }
            Order::Apply(asked, order) => {
                if self.composer.answers(asked) {
                    self.obey(ctx, *order)?;
                }
            }
            Order::NotApplied(asked, why) => {
                self.composer.not_answered(asked, None);
                self.store.problems.say(why);
            }
            Order::Shift(project, up) => self.sidebar.shift(project, up),
            Order::Mention(path) => {
                self.sidebar.is_taken();
                self.composer.mention(ctx, self.shown, &path);
            }
            Order::Write(text) => {
                self.hub.opens = None;
                self.composer.add(ctx, self.shown, &text);
            }
            Order::PutAway(project) => self.put_away(project),
            Order::Desks => self.mochis(),
            Order::Browse(path) => {
                if mem::replace(&mut self.asks, self.hub.seat) != self.hub.seat {
                    self.folders = None;
                }
                self.folders.get_or_insert_default();
                self.link.ask::<projects::Browse>(projects::BrowseParams { path }, News::Browsed);
            }
            Order::Import(project) => (self.asks, self.imports) = (self.hub.seat, Some(Imports::of(project))),
            Order::Category(prompt) => self.sidebar.prompt = Some(prompt),
            Order::Name(what, name) => self.sidebar.naming = Some(Naming::of(what, name)),
            Order::Later(thread) => (self.asks, self.sidebar.later) = (self.hub.seat, Some(Later::of(thread))),
            Order::Move(thread, to) => match Leaving::of(&self.store, self.words, thread, to) {
                Ok(leaving) => (self.asks, self.sidebar.leaving) = (self.hub.seat, Some(leaving)),
                Err(order) => self.obey(ctx, order)?,
            },
            Order::Targets(thread_id) => {
                self.store.targets = Some((thread_id, None));
                self.link.try_ask::<Machines>(threads::ThreadParams { thread_id }, move |answer| {
                    News::Targets(thread_id, answer.map_err(|problem| problem.message))
                });
            }
            Order::Learn(thread) => self.learn(thread),
            Order::Accept(word) => drop(self.sidebar.kept.spelling.words.insert(word)),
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
            Order::Whole(step) => self.complete(step)?,
            Order::Ask(ask) => ask.run(&self.link),
            Order::Set(key, value) => self.set(ctx, key, value)?,
            Order::Tall(which, tall) => {
                *self.sidebar.kept.talls.of(which) = tall;
                self.store.talls = self.sidebar.kept.talls;
            }
            Order::Limits => self.read_limits(true),
            Order::Profile(profile) => self.profile(profile),
            // There is one page of the machines, that of this computer, and one of what this device is told of.
            Order::Setting(page @ (Page::Machines | Page::Notices), key) if self.hub.seat != HOME => {
                self.obey_at(ctx, HOME, Order::Setting(page, key))?;
            }
            Order::Preview(wanted) => {
                self.pages.previews(*wanted);
                self.obey(ctx, Order::Setting(Page::Extensions, None))?;
            }
            Order::Setting(page, key) => {
                self.pages.found(key);
                if self.shown == Shown::Settings(page) {
                    self.ask_page();
                }
                if page == Page::Home && !matches!(self.shown, Shown::Settings(_)) {
                    self.pages.open(ctx);
                }
                self.visit(Shown::Settings(page));
            }
            Order::Edit(message) => back::take(&self.link, self.shown.thread()?, message, true),
            Order::Bring(message) => self.composer.bring(&self.link, self.store.open.as_ref()?, message)?,
            Order::Replace(message) => {
                let thread = self.shown.thread()?;
                back::replace(&self.link, thread, message, self.composer.drafts.of(self.shown).replace(message));
            }
            Order::Again(turn) => {
                let prompt = self.store.open.as_ref()?.prompt(turn)?;
                back::take(&self.link, self.shown.thread()?, prompt, false);
            }
            Order::PutBack(message) => back::give(&self.link, self.shown.thread()?, message),
            Order::Score => self.timeline.score.iter_mut().for_each(|score| score.open = !score.open),
            Order::Panel(wish) => self.grant(wish)?,
            Order::Follow(thread, run) => {
                let brought = Brought { thread, surface: Surface::Agents, at: Some(run.to_string()) };
                self.sidebar.kept.panel.bring(brought, false);
            }
            Order::Terminal(wish) => self.terminal(ctx, wish),
            Order::Mochi(what) => self.open_sheet(what),
            Order::Merge(mochi) => (self.asks, self.merging) = (self.hub.seat, Some(Merging::of(mochi))),
            Order::Afresh(mochi) => (self.asks, self.afresh) = (self.hub.seat, Some(Afresh::of(mochi))),
            Order::Goes(wish) => {
                let order = moves::grant(&mut self.store, *wish)?;
                self.obey(ctx, order)?;
            }
            Order::Sure(sure) => self.sure = Some(*sure),
            Order::Unlearn(what) => what(&mut self.store.facts),
            Order::Fetch(picture) => picture.fetch(ctx, &self.link, self.store.open.as_ref()?),
            Order::FetchKept(kept) if self.composer.drafts.is_writing(&kept.asset) => {}
            Order::FetchKept(kept) => kept.fetch(ctx, &self.link),
            Order::LookKept(all, at) if at < all.len() => {
                pictures::again(ctx);
                self.looked = Some(Viewer::kept(all, at));
            }
            Order::LookKept(..) => {}
            Order::Wears(mark) => dress::choose(&self.link, self.words, mark),
            Order::Portrait(avatar) => portraits::fetch(&self.link, avatar),
            Order::Look(picture, name) => {
                pictures::again(ctx);
                self.looked = Some(Viewer::new(self.store.open.as_ref(), picture, name));
            }
            Order::Enlarge(source) => self.looked = Some(Viewer::chart(source, self.words)),
            Order::Take(seen, name, to) => seen.take((ctx, self.words), &self.link, &self.store, (name, to))?,
            Order::Copy(text) => ctx.copy_text(text),
            Order::Export(thread, to) => Export::of(thread, to).read(&self.link, None),
            Order::Page(html) => self.page(html),
            Order::File(which, want) => self.have(ctx, which, want)?,
            Order::Film(which, film::Wish::Fetch) => {
                if self.have(ctx, which, Want::Film).is_none() {
                    film::came(ctx, which, Err(String::new()));
                }
            }
            Order::Film(which, film::Wish::Lay) => {
                self.store.said(self.shown.thread()?, Said::Film(which));
            }
            Order::Film(_, film::Wish::Look(told)) => self.looked = Some(Viewer::film(self.store.open.as_ref(), told)),
            Order::Linked(path, with) => self.follow(ctx, path, with)?,
            Order::Visit(url) => self.leave(ctx, url),
            Order::Whip(whip::Wish::Turn(from)) => self.whip.turn(ctx, from),
            Order::Whip(whip::Wish::Crack) => {
                self.whip.crack(ctx);
                whip::count(&self.link, self.shown.thread());
            }
            Order::Handed(handed, read) => self.handed(ctx, *handed, read),
            Order::On(seat, order) => self.obey_at(ctx, seat, *order)?,
            Order::Web(page, deed) => self.surf(&page, deed)?,
            Order::Frame(which, word) => self.frame(ctx, which, word)?,
            Order::Design(wanted) => self.design(ctx, wanted)?,
        }
        Some(())
    }

    fn stop(&self) -> Option<()> {
        let open = self.store.open.as_ref().filter(|open| open.is_going())?;
        let expected_turn_id = open.running().map(|turn| turn.id);
        self.tell::<turns::Stop>(turns::StopParams { thread_id: open.thread, expected_turn_id });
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
        *parts.fold(&mut whole, part_of) = value;
        if top != "window" {
            // What goes with it would be written over by nothing.
            if !self.store.has_settings() {
                return None;
            }
            let params = [(top.to_string(), whole)].into_iter().collect();
            self.link.ask::<settings::Set>(params, |settings| Change::Settings(Box::new(settings)).into());
            return Some(());
        }
        let before = self.sidebar.kept.display.done;
        let sites = mem::take(&mut self.sidebar.kept.panel.sites);
        self.sidebar.kept = serde_json::from_value::<Kept>(whole).ok()?;
        // Not all of them are written down.
        self.sidebar.kept.panel.sites = sites;
        self.sign_in(key);
        self.wear(ctx);
        self.try_out();
        self.try_notices(key);
        if self.sidebar.kept.display.done != before {
            self.each(|app| app.list());
        }
        Some(())
    }

    /// The pages of a mochi show what is known of it now.
    pub(super) fn open_sheet(&mut self, what: Option<What>) {
        self.drop_pages();
        self.sheet = what.map(Sheet::of);
        self.ask_page();
    }

    pub(super) fn grant(&mut self, wish: panel::Wish) -> Option<()> {
        let thread = self.shown.thread()?;
        let wish = self.opening(wish, thread);
        let wish = self.anew(wish);
        self.panel.grant(wish, &mut self.sidebar.kept.panel, (&self.link, &self.store), thread);
        Some(())
    }

    fn terminal(&mut self, ctx: &Context, wish: terminal::Wish) {
        let is_open = self.shown.thread().is_some_and(|thread| self.sidebar.kept.panel.is_open(thread));
        if matches!(wish, terminal::Wish::Toggle) && is_open && crate::phone::is_on(ctx) {
            // The page of a panel lies over the one the shells are in.
            self.grant(panel::Wish::Toggle);
            let deck = self.shown.thread().and_then(|thread| self.sidebar.kept.shells.of(thread));
            if deck.is_some_and(|deck| deck.open) {
                return;
            }
        }
        let problem = self.drawer.grant(ctx, wish, &mut self.sidebar.kept.shells, &self.store.shells);
        problem.into_iter().for_each(|text| self.store.problems.say(self.words.fill(text, MOST)));
    }
}
