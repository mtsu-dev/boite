//! What the window does about each piece of news. What there is to know of one is written down by the store, which is
//! called by name here.

use super::{App, Shown};
use crate::{
    back,
    export::{self, Export, To},
    facts::Fact,
    files::Given,
    mochis::{self, Here, Sheet},
    panel, portraits,
    store::{Change, Conversation, Message, News, Said},
};
use api::{
    MessageId, ThreadId,
    accounts::{Named, SignIn},
    composer::Queued,
    core::CoreInfo,
    mcp::{self, SignInState},
    messages::Attachment,
    projects::{Project, SetCategory, SetCategoryParams},
    threads::Thread,
    turns::Turn,
};
use client::Told;
use egui::Context;

impl App {
    pub(super) fn hear(&mut self, ctx: &Context, news: News) {
        match news {
            News::Store(change) => {
                let asks = self.store.asks_anew(&change);
                self.store.apply(change);
                if asks {
                    self.requests();
                }
            }
            News::Said(thread, said) => self.store.said(thread, said),
            News::Connected(core) => self.connected(*core),
            News::Refused(reason) => self.store.problem = Some(reason),
            News::Done => {}

            News::Projects(projects) => {
                projects.iter().for_each(|project| portraits::fetch_logo(ctx, &self.link, project));
                self.store.apply(Change::Projects(projects));
            }
            News::Project(project) => {
                portraits::fetch_logo(ctx, &self.link, &project);
                self.store.apply(Change::Project(project));
            }
            News::Begun(project) => self.begun(project),
            News::Sorted(project_id, category) => {
                self.tell::<SetCategory>(SetCategoryParams { project_id, category_id: Some(category) });
            }
            News::Joined(account) => {
                self.tell::<SignIn>(Named { account_id: account.id });
                self.store.apply(Change::Account(account));
            }

            News::Learned(fact) => self.learned(fact),
            // Something the page shows changed, and no event says what.
            News::Stale => self.ask_page(),
            News::Sign(sign) => self.sign(ctx, sign),

            News::MochisChanged => self.mochis_changed(),
            News::Made(agent_id) => drop(self.obey(ctx, mochis::meet(agent_id))),
            News::Met(thread) => self.visit(Shown::Thread(thread)),

            News::Created(thread, prompt) => self.created(*thread, prompt),
            News::NotSent(shown, prompt, reason) => {
                self.composer.drafts.of(shown).back(prompt);
                self.store.problem = Some(reason);
            }
            News::NotSentAgain(thread, prompt, files, reason) => {
                self.give_back(Shown::Thread(thread), &prompt, files);
                self.store.problem = Some(reason);
            }
            News::Chosen(thread, problem) => self.chosen(thread, problem),
            News::ThreadGone(thread) => {
                self.store.apply(Change::ThreadGone(thread));
                if self.shown == Shown::Thread(thread) {
                    self.shown = Shown::Nothing;
                }
            }

            News::Opened(open) => drop(self.opened(open)),
            News::Older(thread, older, before) => self.prepend(thread, older, before),
            News::Turn(turn) => self.turned(turn),
            News::Turned(thread) if self.shown == Shown::Thread(thread) => self.open(thread, None),
            News::TakenBack(open, prompt, files) => self.taken_back(open, &prompt, files),
            News::Again(open, prompt, files) => self.again(open, prompt, files),
            News::Stirred(thread) if self.shown == Shown::Thread(thread) => {
                self.panel.again();
                self.team(thread);
            }
            // Of a conversation that is not on screen.
            News::Turned(_) | News::Stirred(_) => {}
            News::Team(thread, team) => {
                self.store.said(thread, Said::Team(team));
                self.works(thread);
            }

            News::Box(heard) => {
                let problem = self.composer.hear(ctx, &self.link, *heard);
                self.store.problem = problem.or(self.store.problem.take());
            }
            News::Unsent(records, last) => {
                records.into_iter().for_each(|record| self.composer.drafts.hear(record));
                last.into_iter().for_each(|last| self.unsent(Some(last)));
            }
            News::Exported(export, Some(before)) => export.read(&self.link, Some(before)),
            News::Exported(export, None) => drop(self.exported(ctx, &export)),
            News::Aside(answer) => {
                if let Some(aside) = &mut self.composer.aside {
                    aside.hear(answer);
                }
            }
            News::Shells(thread, list) => self.drawer.listed(&mut self.sidebar.kept.shells, thread, list),
            News::Panel(heard) => self.panel.hear((&self.link, &self.store), heard),
            News::Told(told) => self.told(&told),
            News::Picture(picture, image) => image.into_iter().for_each(|image| picture.keep(ctx, image)),
            News::Portrait(name, image) => portraits::keep(ctx, name, image),
            News::Browsed(folder) => {
                if let Some(folders) = &mut self.folders {
                    folders.found(folder);
                }
            }
            News::Found(found) => {
                if let Some(search) = &mut self.search {
                    search.hear(found);
                }
            }
        }
        self.land();
    }

    /// The window shows something as soon as there is a project: the last one.
    fn land(&mut self) {
        if self.shown == Shown::Nothing
            && let Some(project) = self.store.projects.iter().max_by_key(|project| project.created_at.0)
        {
            self.shown = Shown::Draft(project.id);
        }
    }

    /// Everything is asked again: the core is new, or was away.
    fn connected(&mut self, core: CoreInfo) {
        self.store.connected(core);
        self.composer.drafts.again();
        self.panel.again();
        self.drawer.again();
        self.store.shells.again(&self.link);
        self.greet();
    }

    fn begun(&mut self, project: Project) {
        let shown = Shown::Draft(project.id);
        self.store.apply(Change::Project(project));
        self.composer.drafts.carry(shown);
        self.visit(shown);
    }

    fn learned(&mut self, fact: Fact) {
        // The page of another mochi asked for it.
        if fact.about.is_some_and(|mochi| self.sheet.as_ref().and_then(Sheet::about) != Some(mochi)) {
            return;
        }
        fact.read::<mcp::List>().into_iter().for_each(|all| self.signs(all));
        self.store.facts.keep(fact);
    }

    fn sign(&mut self, ctx: &Context, sign: mcp::SignIn) {
        // The page of a sign-in opens where the person began it.
        let page = sign.url.iter().filter(|url| sign.state == SignInState::Pending && url.starts_with("http"));
        page.for_each(|url| ctx.open_url(egui::OpenUrl::new_tab(url)));
        self.store.apply(Change::Sign(sign));
    }

    fn turned(&mut self, turn: Box<Turn>) {
        let over = turn.finished_at.is_some() && self.shown == Shown::Thread(turn.thread_id);
        self.store.said(turn.thread_id, Said::Turn(turn));
        if over {
            self.panel.again();
        }
    }

    fn exported(&self, ctx: &Context, export: &Export) -> Option<()> {
        let thread = self.store.thread(export.thread)?;
        let project = thread.project_id.and_then(|id| self.store.project(id));
        let text = export.text(self.words, thread, project.map(|project| &*project.name));
        match export.to {
            To::Clipboard => ctx.copy_text(text),
            To::File => export::save(&self.link, &thread.title, text),
        }
        Some(())
    }

    fn mochis_changed(&mut self) {
        self.mochis();
        self.ask_sheet();
        if self.shown.thread().and_then(|thread| Here::of(&self.store, thread)).is_some() {
            self.panel.again();
        }
    }

    fn created(&mut self, thread: Thread, prompt: Option<Queued>) {
        let shown = Shown::Thread(thread.id);
        self.store.apply(Change::Thread(Box::new(thread)));
        if !std::mem::take(&mut self.stays) {
            self.visit(shown);
        }
        if let Some(prompt) = prompt {
            self.composer.drafts.of(shown).send(prompt, false);
        }
    }

    fn chosen(&mut self, thread: ThreadId, problem: Option<String>) {
        let refused = problem.is_some();
        self.store.chosen(thread, problem);
        // What it runs on is not what the window says.
        if refused {
            self.list();
        }
    }

    /// Says whether it is on screen: the answer may come after the person went elsewhere.
    fn opened(&mut self, open: Box<Conversation>) -> bool {
        let here = self.shown == Shown::Thread(open.thread);
        if here {
            self.store.open(*open);
        }
        here
    }

    fn taken_back(&mut self, open: Box<Conversation>, prompt: &str, files: Vec<Attachment>) {
        let shown = Shown::Thread(open.thread);
        self.opened(open);
        self.give_back(shown, prompt, files);
    }

    /// Puts what was sent back in the box, with its files.
    fn give_back(&mut self, shown: Shown, prompt: &str, files: Vec<Attachment>) {
        self.composer.drafts.of(shown).restore(prompt);
        let files = files.into_iter().map(|file| Given::Sent(Box::new(file))).collect();
        self.composer.attach(&self.link, shown, files);
    }

    fn prepend(&mut self, thread: ThreadId, older: Vec<Message>, before: Option<MessageId>) {
        if self.shown == Shown::Thread(thread) {
            self.timeline.shifted(older.len());
        }
        self.store.said(thread, Said::Older(older, before));
    }

    /// The answer goes away, and its prompt is sent once more.
    fn again(&mut self, open: Box<Conversation>, prompt: String, files: Vec<Attachment>) {
        back::again(&self.link, open.thread, prompt, files);
        if self.opened(open) {
            self.timeline.go_to_end();
        }
    }

    /// An event for the surface in front, or that brings one there.
    fn told(&mut self, told: &Told) {
        let on = (&self.link, &self.store);
        if let Some((thread, surface)) = panel::brings(told).filter(|(thread, _)| self.shown == Shown::Thread(*thread))
        {
            self.panel.grant(panel::Wish::Show(surface), &mut self.sidebar.kept.panel, on, thread);
        }
        self.panel.told(on, told);
    }
}
