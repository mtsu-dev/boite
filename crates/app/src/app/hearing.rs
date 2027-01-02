//! What the window does about each piece of news. What there is to know of one is written down by the store, which is
//! called by name here.

use super::{App, HOME, Order, Shown, keeping, regions::Region, standing, telling};
use crate::{
    desk::{away::Away, update::Updater},
    drafts::KNOWN,
    export::{self, Export, To},
    facts::Fact,
    kept::talks,
    limits::reads::{self, Heard},
    logo,
    mochis::{self, Here, Sheet, merge::Merging},
    pages::{self, accounts},
    panel::{self, Brought, Saving, Surface},
    pictures, portraits, secret,
    shown::{Held, Step, Want, film},
    store::{Change, News, Said},
    updates, vault, whip,
};
use api::{
    ThreadId,
    accounts::{Named, Quotas, Remove},
    composer::Queued,
    core::{CoreInfo, Principal},
    group,
    mcp::{self, SignInState},
    projects::{Project, SetCategory, SetCategoryParams},
    settings, talk,
    threads::Thread,
    turns::Turn,
    workflows,
};
use client::Told;
use egui::Context;

impl App {
    pub(super) fn hear(&mut self, ctx: &Context, news: News) {
        match news {
            News::People(heard) => self.met(heard),
            // It is of the link. What is known of the machine before, and of those of its group, stays until another one
            // lets the phone in.
            #[cfg(target_os = "android")]
            News::Store(Change::Away(Away::Refused)) if self.hub.seat == HOME && crate::browser::page::has_before() => {
                self.store.away = Away::Refused;
            }
            News::Store(change) => {
                let asks = self.store.asks_anew(&change);
                let waits = telling::waits(&change);
                let keeps = keeping::is_on(&self.store);
                // The core that turned this device away led to all the others.
                let ends = vault::OWN.is_some() && self.hub.seat == HOME && self.hub.grouped;
                if ends && matches!(change, Change::Away(Away::Refused)) {
                    self.grouped(&None);
                }
                if matches!(change, Change::Away(Away::Refused)) {
                    let gone = self.composer.drafts.knows_no_more();
                    let file = standing::unsent(&self.folder, (self.hub.seat, &self.store.core));
                    if let Some(file) = file.filter(|_| vault::TALKS) {
                        self.link.later(move || async move {
                            let _ = gone.write(&file.with_file_name(KNOWN)).await;
                            News::Inside
                        });
                    }
                }
                self.store.apply(change);
                if keeping::is_on(&self.store) != keeps {
                    self.ask_apps();
                }
                self.meet();
                self.tell_waits(ctx, waits);
                if asks {
                    self.requests();
                }
                self.catch_up(ctx);
            }
            News::Said(thread, said) => self.store.said(thread, said),
            News::Connected(welcome) => {
                pictures::again(ctx);
                self.connected(welcome.core);
                self.store.guest = welcome.principal == Principal::Session;
                self.store.link = welcome.link;
                #[cfg(target_os = "android")]
                self.wakes(ctx, false);
                self.ask_again(ctx);
            }
            News::Refused(reason) => {
                self.store.problems.say(reason);
                self.give_up_early();
            }
            News::Apps(thread, apps) => apps.into_iter().for_each(|apps| self.kept_apps(thread, apps)),
            News::Done | News::Inside => {}
            News::Update(heard) => self.updated(ctx, heard),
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
                // The window may have opened on their page before it knew them.
                self.ask_sights(&projects);
                self.store.apply(Change::Projects(projects));
            }
            News::Project(project) => {
                portraits::fetch_logo(ctx, &self.link, &project);
                if self.store.project(project.id).is_none() {
                    self.ask_incidents(vec![project.id]);
                    self.ask_sights(std::slice::from_ref(&project));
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
            News::Learned(fact) => {
                // A rule may have come or gone, and with it who tells this phone.
                #[cfg(target_os = "android")]
                if self.hub.seat == HOME && fact.read::<api::policy::Get>().is_some() {
                    self.learned(fact);
                    return self.wakes(ctx, false);
                }
                self.learned(fact);
            }
            News::Limits(heard) => {
                if matches!(heard, Heard::All(..)) {
                    logo::again(ctx);
                }
                self.limits(heard);
            }
            // Something the page shows changed, and no event says what.
            News::Stale => self.ask_page(),
            News::Group => {
                self.ask_group();
                self.ask_page();
            }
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
            News::Goes(heard) => {
                let order = mochis::moves::hear(self.words, &mut self.store, *heard);
                if let Some(order) = order {
                    self.obey(ctx, order);
                }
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
                self.begin(ctx, shown, prompt);
            }
            News::Cold(thread, said) => drop(self.weighed(ctx, thread, said)),
            News::Cut(shown, prompt, asked) => self.cut.push((shown, prompt, asked)),
            News::NotSent(shown, prompt, reason) => {
                self.not_begun(shown, prompt);
                self.store.problems.say(reason);
            }
            News::NotAnswered(asked, given, reason) => {
                self.composer.not_answered(asked, given);
                self.store.problems.say(reason);
            }
            News::Answered(shown, id) => drop(self.composer.drafts.of(shown).freed(&id)),
            News::NotSentAgain(thread, prompt, files, reason) => {
                self.give_back(ctx, Shown::Thread(thread), prompt, files);
                if self.shown == Shown::Thread(thread) {
                    self.timeline.returns();
                }
                self.store.problems.say(reason);
            }
            News::Chosen(thread, problem) => self.chosen(thread, problem),
            News::ThreadGone(thread, for_good) => {
                self.composer.forget(&self.link, Shown::Thread(thread));
                // One that was deleted or left with its project can come back, and so does what was typed there.
                if for_good {
                    self.store.typed.forget(thread);
                    self.composer.drafts.erased(Shown::Thread(thread));
                }
                self.store.apply(Change::ThreadGone(thread));
                if let Some(folder) = self.front().filter(|_| vault::TALKS) {
                    talks::forget(&folder, thread);
                }
                if self.shown == Shown::Thread(thread) {
                    self.shown = Shown::Nothing;
                }
                #[cfg(target_os = "android")]
                crate::browser::handed(|handed| handed.loses((self.hub.seat, Shown::Thread(thread))));
            }

            News::Opened(open) => drop(self.opened(ctx, open)),
            News::NotOpened(thread, why) => self.not_opened(thread, why),
            News::Elsewhere(thread) => self.found_here(thread),
            News::Stood(open) => self.stood_open(ctx, open),
            // A phone went to another machine while that was being read: it stays there for the one before.
            // That of this one is on its way.
            News::Held(file, ..)
                if standing::unsent(&self.folder, (self.hub.seat, &self.store.core)).as_ref() != Some(&file) => {}
            News::Held(_, held, known) => {
                // A machine that let go of this device has it show nothing of what was there. One that another refused
                // meanwhile is as it was.
                if self.composer.drafts.recalls() {
                    self.composer.knew(&self.link, known);
                }
                self.composer.held(&self.link, held);
                self.names_shown();
            }
            News::Older(thread, asked, older) => self.prepend(thread, asked, older),
            News::Turn(turn) => {
                self.tell_ended(ctx, &turn);
                self.turned(turn);
            }
            News::Turned(thread) if self.shown == Shown::Thread(thread) => self.open(thread, None),
            News::TakenBack(open, prompt, files) => self.taken_back(ctx, open, prompt, files),
            News::Replaced(thread, message, prompt, answer) => self.replaced(ctx, thread, message, *prompt, answer),
            News::Again(open, prompt, files) => self.again(ctx, open, prompt, files),
            News::Stirred(thread) if self.shown == Shown::Thread(thread) => {
                self.panel.again();
                self.team(thread);
            }
            // Of a conversation that is not on screen.
            News::Turned(_) | News::Stirred(_) => {}
            News::Team(thread, team) => self.store.said(thread, Said::Team(team)),

            News::Box(heard) => {
                let problem = self.composer.hear(ctx, (&self.link, self.store.connected), *heard);
                if problem.is_some() && self.composer.drafts.going(self.shown, self.store.open.as_ref()).is_empty() {
                    self.timeline.returns();
                }
                problem.into_iter().for_each(|why| self.store.problems.say(why));
                self.names_shown();
                self.hand_on();
            }
            News::Unsent(records, last) => {
                records.into_iter().for_each(|record| self.composer.drafts.hear(record));
                self.names_shown();
                self.composer.drafts.carried.has_boxes |= last.is_none();
                match last {
                    Some(last) => self.unsent(Some(last)),
                    None => self.composer.is_whole(&self.link),
                }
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
            News::Voice(told) => self.composer.listen(ctx, &self.link, told),
            News::Microphones(names) => self.pages.voice.input.names = Some(names),
            News::Fonts(own) => self.store.fonts.wear(ctx, &own),
            News::Presence(heard) => self.own_mut().presence.hear(heard),
            News::Whipped => {
                self.store.cracks += 1;
                self.own_mut().presence.cracks();
            }
            News::Unwhipped => whip::count(&self.link, None),
            News::Shells(thread, list) => self.drawer.listed(&mut self.sidebar.kept.shells, thread, list),
            News::Panel(heard) => self.panel.hear((&self.link, &self.store), heard),
            News::File(saving) => self.saving(saving),
            News::Told(told) => self.told(ctx, &told),
            News::Picture(picture, came) => {
                if let Some(open) = &mut self.store.open {
                    open.drew(picture, &came);
                }
                picture.keep(ctx, came);
            }
            News::Kept(kept, image) => kept.keep(ctx, image),
            News::Taken(taken) => self.taken(ctx, taken),
            News::Portrait(name, image) => portraits::keep(ctx, name, image),
            News::Logo(given, image) => logo::keep(ctx, given, image),
            News::Browsed(folder) => {
                if let Some(folders) = self.folders.as_mut().filter(|_| self.asks == self.hub.seat) {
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
            News::Web(page, event) => drop(self.surfed(ctx, &page, &event)),
            News::Framed(thread, which, served) => drop(self.framed(thread, which, served)),
            // Its conversation may be left, where what was private leaves no file.
            News::Fetched(_, which, Want::Film, Ok(Step::There(path))) => film::came(ctx, which, Ok(path)),
            News::Fetched(thread, which, want, Ok(step)) => drop(self.had(ctx, thread, which, want, step)),
            News::Fetched(_, which, Want::Film, Err(why)) => film::came(ctx, which, Err(why)),
            News::Fetched(thread, which, want, Err(why)) => {
                if let Some(viewer) = self.looked.as_mut().filter(|_| matches!(want, Want::Save | Want::Send)) {
                    viewer.tell(ctx, self.words, Err(why.clone()));
                }
                self.store.said(thread, Said::File(which, Some(Held::Failed(want, why))));
            }
            News::Followed(thread, step) => drop(self.followed(ctx, thread, step)),
            News::Found(found) => {
                if let Some(search) = &mut self.search {
                    search.hear(self.hub.seat, found);
                }
            }
        }
        if !self.is_beside() {
            self.goes_on(ctx);
            self.land();
        }
    }

    /// The file says what became of it itself while it is in view.
    fn saving(&mut self, saving: Saving) {
        let (thread, file) = saving.surface();
        let seen = self.shown == Shown::Thread(thread) && self.sidebar.kept.panel.shows(thread, &file);
        let problem = saving.hear(&self.link, &self.store, self.words);
        problem.filter(|_| !seen).into_iter().for_each(|why| self.store.problems.say(why));
        self.panel.again();
    }

    /// A draft that waited for its machine is a conversation by now: what the person wrote there since goes along, and
    /// the page too if it shows it.
    pub(super) fn goes_on(&mut self, ctx: &Context) {
        while let Some((from, thread)) = self.composer.drafts.begun(|id| self.store.thread(id).is_some()) {
            let to = Shown::Thread(thread);
            let is_shown = self.shown == from;
            if is_shown {
                // Up to the last letter.
                #[cfg(afar)]
                self.adds(ctx, crate::over::taken());
                self.composer.follow(from, to);
            }
            self.composer.drafts.goes_on(from, to);
            #[cfg(target_os = "android")]
            self.brings(from, (self.hub.seat, to));
            if is_shown {
                self.visit(to);
                ctx.request_repaint();
            }
        }
    }

    /// The window shows something as soon as it is known where it opens.
    pub(super) fn land(&mut self) {
        if self.settles() && self.shown == Shown::Nothing && self.store.is_told() {
            self.shown = Shown::draft_of(self.home());
        }
    }

    /// Everything is asked again: the core is new, or was away.
    fn connected(&mut self, core: CoreInfo) {
        #[cfg(target_os = "android")]
        self.is_of(&core.core_id);
        self.name_machine(&core);
        self.store.connected(core);
        self.stood();
        self.composer.again(&self.link);
        self.panel.again();
        self.drawer.again();
        self.store.shells.again(&self.link);
        self.looks.again();
        self.notices.known.again();
        self.store.introduced.clear();
        self.introduce();
        if self.hub.seat == HOME {
            self.updater.iter_mut().for_each(Updater::again);
        }
        self.greet();
        self.reach_others();
    }

    /// Tells the core what this window is set to, when it does not know yet. One without the method is left alone.
    pub(super) fn introduce(&mut self) {
        let told = pages::told(&self.sidebar.kept, self.words);
        let said = serde_json::to_string(&told).unwrap_or_default();
        if self.store.connected && said != self.store.introduced {
            self.store.introduced = said;
            self.link.teller::<settings::Prefer>()(told);
        }
    }

    /// Another device may have had the draft in view begin elsewhere, or the one that something was shared to.
    pub(super) fn names_shown(&mut self) {
        let drafts = &self.composer.drafts;
        #[cfg(target_os = "android")]
        crate::browser::handed(|handed| handed.renames(self.hub.seat, |shown| drafts.named(shown)));
        self.shown = drafts.named(self.shown);
    }

    fn begun(&mut self, project: Project) {
        let shown = Shown::Draft(project.id);
        self.store.apply(Change::Project(project));
        // What was written for no project goes with the person.
        if self.shown.draft().is_some_and(|project| project.is_none() || project == self.store.apart()) {
            self.composer.drafts.carry(self.shown, shown);
            #[cfg(target_os = "android")]
            self.brings(self.shown, (self.hub.seat, shown));
        }
        self.hub.begins = self.is_beside();
        self.visit(shown);
    }

    fn learned(&mut self, fact: Fact) {
        // The page of another mochi asked for it.
        if fact.about.is_some_and(|mochi| self.sheet.as_ref().and_then(Sheet::about) != Some(mochi)) {
            return;
        }
        if self.store.facts.is_late(&fact) {
            return self.store.facts.keep(fact);
        }
        fact.read::<mcp::List>().into_iter().for_each(|all| self.signs(&all.servers));
        let own = fact.read::<mcp::Connectors>();
        own.into_iter().for_each(|own| self.signs(own.connectors.iter().map(|one| &one.server)));
        fact.read::<group::Get>().into_iter().for_each(|group| self.grouped(group));
        let settings = fact.read::<settings::Set>().cloned();
        settings.into_iter().for_each(|all| self.store.apply(Change::Settings(Box::new(all))));
        self.meet();
        self.store.facts.keep(fact);
        updates::settles(&mut self.store);
    }

    fn limits(&mut self, heard: Heard) {
        let known = self.store.facts.known::<Quotas>();
        let fact = match heard {
            Heard::One(one) => self.store.limits.one(known, *one),
            Heard::All(id, answer) => self.store.limits.all(known.is_some(), &id, answer),
            Heard::Changed(all) => Some(self.store.limits.changed(all)),
        };
        fact.into_iter().for_each(|fact| self.learned(fact));
    }

    /// Reads them all again, sooner than their providers would be asked by themselves when a person wants it.
    pub(super) fn read_limits(&mut self, by_hand: bool) {
        self.store.limits.ask(by_hand, self.store.guest).run(&self.link);
    }

    /// After a frame: reads them again if one who looks at them would want it.
    pub(super) fn tend_limits(&mut self, ctx: &Context) {
        logo::fetch(ctx, &self.link);
        let known = self.store.facts.of::<Quotas>().map(|known| known.map_or(&[][..], |all| &all[..]));
        if self.store.limits.is_due(ctx, reads::seen(ctx), self.store.connected, known) {
            self.read_limits(false);
            ctx.request_repaint();
        }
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
        if turn.finished_at.is_some() {
            self.store.limits.moved();
        }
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
            To::Others => export::send(&self.link, &thread.title, text),
        }
        Some(())
    }

    fn mochis_changed(&mut self) {
        self.mochis();
        self.merging.iter_mut().for_each(Merging::doubts);
        self.ask_sheet();
        if self.shown.thread().and_then(|thread| Here::of(&self.store, thread)).is_some() {
            self.panel.again();
        }
    }

    fn created(&mut self, thread: Thread, prompt: Option<(Shown, Queued)>) {
        let shown = Shown::Thread(thread.id);
        self.store.apply(Change::Thread(Box::new(thread)));
        // Who went elsewhere meanwhile stays there.
        let here = [self.shown, self.composer.drafts.named(self.shown)];
        let is_there = prompt.as_ref().is_none_or(|(from, _)| here.contains(from));
        if let Some((from, prompt)) = &prompt {
            self.composer.drafts.of(*from).freed(&prompt.id);
            self.composer.drafts.ready.over(&prompt.id);
        }
        let stays = prompt.as_ref().is_some_and(|(_, prompt)| self.stays.remove(&prompt.id));
        if !stays {
            if let Some((from, _)) = &prompt {
                // What is being said is in the box, and goes along.
                let speaks = self.composer.spoken(*from).is_some();
                self.composer.follow(*from, shown);
                if speaks {
                    self.composer.drafts.goes_on(*from, shown);
                } else {
                    self.composer.drafts.aside.carry(*from, shown);
                }
                #[cfg(target_os = "android")]
                self.brings(*from, (self.hub.seat, shown));
            }
            if is_there {
                self.visit(shown);
            } else if self.is_private(shown) {
                // It was left before it was there.
                return self.forget(shown);
            }
        }
        if let Some((_, prompt)) = prompt {
            let private = self.is_private(shown);
            let written = self.composer.drafts.of(shown);
            // Nobody may see it before it goes.
            written.private = private;
            written.goes(prompt.id.clone(), None);
            written.send(prompt, false);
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
        let has = |one: &Brought| one.surface != Surface::Design || self.store.designs;
        let begins = self.store.played.brings(told);
        if let Some(brought) = begins.or_else(|| panel::brings(told)).filter(has) {
            let brought = self.brought(brought);
            let writes = ctx.text_edit_focused() || panel::is_in_page(ctx);
            let behind = writes && self.shown.thread() == Some(brought.thread) && self.is_in(ctx, Region::Panel);
            self.sidebar.kept.panel.bring(brought, behind);
        }
        self.app_changed(told);
        if let Ok(talk::Changed { thread_id }) = told.read()
            && self.shown == Shown::Thread(thread_id)
        {
            self.cut(thread_id);
        }
        if let Ok(workflows::Changed { thread_id, .. }) = told.read()
            && self.shown == Shown::Thread(thread_id)
        {
            self.runs(thread_id);
        }
        let on = (&self.link, &self.store);
        self.panel.told(on, told);
    }
}
