//! What the window does about each piece of news. What there is to know of one is written down by the store, which is
//! called by name here.

use super::{App, Order, Shown, regions::Region, telling};
use crate::{
    export::{self, Export, To},
    facts::Fact,
    mochis::{self, Here, Sheet},
    pages::accounts,
    panel::{self, Saving},
    portraits, secret,
    shown::Held,
    store::{Change, News, Said},
};
use api::{
    ThreadId,
    accounts::{Named, Remove},
    composer::Queued,
    core::CoreInfo,
    mcp::{self, SignInState},
    moves::{Move, MoveParams},
    projects::{Project, SetCategory, SetCategoryParams},
    settings,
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
                let waits = telling::waits(&change);
                self.store.apply(change);
                self.tell_waits(ctx, waits);
                if asks {
                    self.requests();
                }
                self.catch_up(ctx);
            }
            News::Said(thread, said) => self.store.said(thread, said),
            News::Connected(core) => self.connected(*core),
            News::Refused(reason) => {
                self.store.problems.say(reason);
                self.give_up_early();
            }
            News::Done => {}
            News::Then(order) => drop(self.obey(ctx, *order)),
            News::Left(thread, kind, problem) => self.left((thread, kind), problem),
            News::Returned(thread, problem) => {
                self.forked.hear(thread, problem.is_none());
                problem.into_iter().for_each(|problem| self.store.problems.say(problem.message));
            }
            News::Mailbox(id, page) => {
                if let Some(url) = page {
                    self.store.mailbox = Some(id);
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
            }
            News::Wrong(line) => self.wrong(&line),

            News::Projects(projects) => {
                projects.iter().for_each(|project| portraits::fetch_logo(ctx, &self.link, project));
                self.ask_incidents(projects.iter().map(|project| project.id).collect());
                self.store.apply(Change::Projects(projects));
            }
            News::Project(project) => {
                portraits::fetch_logo(ctx, &self.link, &project);
                if self.store.project(project.id).is_none() {
                    self.ask_incidents(vec![project.id]);
                }
                self.store.apply(Change::Project(project));
            }
            News::Begun(project) => self.begun(project),
            News::Sorted(project_id, category) => {
                self.tell::<SetCategory>(SetCategoryParams { project_id, category_id: Some(category) });
            }
            News::Joined(account) => {
                let sign_in = accounts::enter(ctx, &self.store, &account);
                self.store.apply(Change::Account(account));
                if let Some(order) = sign_in {
                    self.obey(ctx, order);
                }
            }

            News::NotJoined(account_id, reason) => {
                self.store.problems.say(reason);
                self.tell::<Remove>(Named { account_id });
            }
            News::Cleared(agent, state) => {
                if let Some(order) = accounts::cleared(ctx, &self.store, &agent, &state) {
                    self.obey(ctx, order);
                }
            }

            News::Handed(mark, taken, news) => {
                self.store.facts.settle(mark, taken);
                self.hear(ctx, *news);
            }
            News::Learned(fact) => self.learned(fact),
            // Something the page shows changed, and no event says what.
            News::Stale => self.ask_page(),
            News::Today(past) => self.store.today = Some(*past),
            News::Sign(sign) => self.sign(ctx, sign),

            News::MochisChanged => self.mochis_changed(),
            News::Made(agent_id) => drop(self.obey(ctx, mochis::meet(agent_id))),
            News::Met(thread, what) => {
                self.visit(Shown::Thread(thread));
                if what.is_some() {
                    self.obey(ctx, Order::Mochi(what));
                }
            }
            News::Moves(thread_id, project_id) => {
                self.tell::<Move>(MoveParams { thread_id, project_id, stop_background: None });
            }
            News::Targets(thread, found) => {
                if let Some((_, waits)) = self.store.targets.as_mut().filter(|(of, _)| *of == thread) {
                    *waits = Some(found);
                }
            }
            News::Copy(text) => ctx.copy_text(text),

            News::Created(thread, prompt) => self.created(*thread, prompt),
            News::Apart(project, shown, prompt) => {
                self.store.apply(Change::Project(project));
                self.begin(shown, prompt);
            }
            News::Cold(thread, said) => drop(self.weighed(ctx, thread, said)),
            News::NotSent(shown, prompt, reason) => {
                self.composer.drafts.of(shown).back(prompt);
                self.store.problems.say(reason);
            }
            News::Answered(shown) => self.composer.drafts.of(shown).answered(),
            News::NotSentAgain(thread, prompt, files, reason) => {
                self.give_back(Shown::Thread(thread), &prompt, files);
                self.store.problems.say(reason);
            }
            News::Chosen(thread, problem) => self.chosen(thread, problem),
            News::ThreadGone(thread) => {
                self.store.typed.forget(thread);
                self.store.apply(Change::ThreadGone(thread));
                if self.shown == Shown::Thread(thread) {
                    self.shown = Shown::Nothing;
                }
            }

            News::Opened(open) => drop(self.opened(open)),
            News::Older(thread, older, before) => self.prepend(thread, older, before),
            News::Turn(turn) => {
                self.tell_ended(ctx, &turn);
                self.turned(turn);
            }
            News::Turned(thread) if self.shown == Shown::Thread(thread) => self.open(thread, None),
            News::TakenBack(open, prompt, files) => self.taken_back(open, &prompt, files),
            News::Replaced(thread, answer) => self.replaced(thread, answer),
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
                problem.into_iter().for_each(|why| self.store.problems.say(why));
            }
            News::Unsent(records, last) => {
                records.into_iter().for_each(|record| self.composer.drafts.hear(record));
                last.into_iter().for_each(|last| self.unsent(Some(last)));
            }
            News::Exported(export, Some(before)) => export.read(&self.link, Some(before)),
            News::Exported(export, None) => drop(self.exported(ctx, &export)),
            News::Notice(heard) => self.noticed(ctx, heard),
            News::Memory(event) => self.toasts.memory.hear(*event),
            News::Secret(heard) => {
                let waits = telling::keys(&heard);
                if secret::hear(&mut self.store, &mut self.composer.secret, heard) {
                    self.timeline.renew();
                    self.ask_page();
                }
                self.tell_waits(ctx, waits);
            }
            News::Aside(answer) => {
                if let Some(aside) = &mut self.composer.aside {
                    aside.hear(answer);
                }
            }
            News::Voice(told) => self.composer.listen(ctx, self.shown, told),
            News::Microphones(names) => self.pages.voice.input.names = Some(names),
            News::Shells(thread, list) => self.drawer.listed(&mut self.sidebar.kept.shells, thread, list),
            News::Panel(heard) => self.panel.hear((&self.link, &self.store), heard),
            News::File(saving) => self.saving(saving),
            News::Told(told) => self.told(ctx, &told),
            News::Picture(picture, image) => picture.keep(ctx, image),
            News::Taken(taken) => self.taken(ctx, taken),
            News::Portrait(name, image) => portraits::keep(ctx, name, image),
            News::Browsed(folder) => {
                if let Some(folders) = &mut self.folders {
                    folders.found(folder);
                }
            }
            News::Allowed(project, apps) => drop(self.store.allowed.insert(project, apps)),
            News::Imports(heard) => {
                if let Some(thread) = self.imports.as_mut().and_then(|dialog| dialog.hear(heard)) {
                    self.imports = None;
                    self.created(*thread, None);
                }
            }
            News::Page(address) => self.browse(ctx, &address),
            News::Fetched(thread, which, want, Ok(step)) => drop(self.had(ctx, thread, which, want, step)),
            News::Fetched(thread, which, want, Err(why)) => {
                self.store.said(thread, Said::File(which, Some(Held::Failed(want, why))));
            }
            News::Located(thread, path, with, found) => drop(self.located(thread, &path, with, &found)),
            News::Found(found) => {
                if let Some(search) = &mut self.search {
                    search.hear(found);
                }
            }
        }
        self.land();
    }

    /// The file says what became of it itself while it is in view.
    fn saving(&mut self, saving: Saving) {
        let (thread, file) = saving.surface();
        let seen = self.shown == Shown::Thread(thread) && self.sidebar.kept.panel.shows(thread, &file);
        let problem = saving.hear(&self.link, &self.store, self.words);
        problem.filter(|_| !seen).into_iter().for_each(|why| self.store.problems.say(why));
        self.panel.again();
    }

    /// The window shows something as soon as it is known where it opens.
    fn land(&mut self) {
        if self.settles() && self.shown == Shown::Nothing && self.store.listed {
            self.shown = Shown::draft_of(self.home());
        }
    }

    /// Everything is asked again: the core is new, or was away.
    fn connected(&mut self, core: CoreInfo) {
        self.store.connected(core);
        self.composer.drafts.again();
        self.panel.again();
        self.drawer.again();
        self.store.shells.again(&self.link);
        self.looks.again();
        self.greet();
    }

    fn begun(&mut self, project: Project) {
        let shown = Shown::Draft(project.id);
        self.store.apply(Change::Project(project));
        // What was written for no project goes with the person.
        if self.shown.draft().is_some_and(|project| project.is_none() || project == self.store.apart()) {
            self.composer.drafts.carry(self.shown, shown);
        }
        self.visit(shown);
    }

    fn learned(&mut self, fact: Fact) {
        // The page of another mochi asked for it.
        if fact.about.is_some_and(|mochi| self.sheet.as_ref().and_then(Sheet::about) != Some(mochi)) {
            return;
        }
        fact.read::<mcp::List>().into_iter().for_each(|all| self.signs(all));
        let settings = fact.read::<settings::Set>().cloned();
        settings.into_iter().for_each(|all| self.store.apply(Change::Settings(Box::new(all))));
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
        self.store.turns += u64::from(turn.finished_at.is_some());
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

    fn created(&mut self, thread: Thread, prompt: Option<(Shown, Queued)>) {
        let shown = Shown::Thread(thread.id);
        self.store.apply(Change::Thread(Box::new(thread)));
        let stays = prompt.as_ref().is_some_and(|(_, prompt)| self.stays.remove(&prompt.id));
        if !stays {
            if let Some((from, _)) = &prompt {
                self.composer.follow(*from, shown);
            }
            self.visit(shown);
        }
        if let Some((_, prompt)) = prompt {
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

    /// An event for the surface in front, or that brings one to the front of its conversation.
    fn told(&mut self, ctx: &Context, told: &Told) {
        if let Some(brought) = panel::brings(told) {
            let writes = ctx.text_edit_focused() || panel::is_in_page(ctx);
            let behind = writes && self.shown.thread() == Some(brought.thread) && self.is_in(ctx, Region::Panel);
            self.sidebar.kept.panel.bring(brought, behind);
        }
        let on = (&self.link, &self.store);
        self.panel.told(on, told);
    }
}
