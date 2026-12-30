//! What the window asks the core for, besides what a person orders.

use super::{App, PAGE, PAGE_BYTES, Shown};
use crate::{
    ask::Ask,
    experiments::Experiment,
    incidents, link,
    mochis::{Here, Sheet},
    pages::{Page, mcp::signs, sights},
    panel, secret,
    store::{Change, Conversation, News, Older, Said, page, readable},
    work::Source,
};
use api::{
    ById, Empty, MessageId, Method, ProjectId, ThreadId, accounts, announcements, code,
    composer::{Key, ListPage, PageParams},
    installs, keybindings,
    mcp::{Server, Standing},
    messages::{self, Light, Part, Prompts},
    mochis, permissions, policy,
    projects::{self, Project},
    providers, pulls, questions,
    rules::SomeId,
    settings,
    steps::{Steps, StepsParams},
    talk, team,
    threads::{self, Open},
    update, workflows,
};

impl App {
    /// Asks for everything the window shows: the core is new, or was away.
    pub(super) fn greet(&mut self) {
        self.link.show::<projects::List>(Empty {}, News::Projects);
        self.link.keep::<projects::Categories>(Empty {}, Change::Categories);
        self.link.keep::<accounts::List>(Empty {}, Change::Accounts);
        self.link.keep::<providers::List>(Empty {}, |listing| Change::Providers(readable(&listing.loaded)));
        self.link.keep::<settings::Get>(Empty {}, |settings| Change::Settings(Box::new(settings)));
        self.link.keep::<keybindings::Get>(Empty {}, Change::Keys);
        // What was asked of its app before that may be lost with it.
        self.store.facts.forget::<update::Everything>();
        for errand in [
            Ask::learn::<update::Get>(api::Refresh { refresh: false }),
            Ask::learn::<update::GetApp>(Empty {}),
            Ask::learn::<installs::Updates>(api::Refresh { refresh: false }),
            Ask::learn::<policy::Get>(Empty {}),
            Ask::learn::<announcements::List>(Empty {}),
        ] {
            errand.run(&self.link);
        }
        self.read_limits(false);
        self.ask_group();
        self.unsent(None);
        self.ask_page();
        self.mochis();
        self.list();
        if let Shown::Thread(thread) = self.shown {
            self.open(thread, None);
        } else {
            self.requests();
        }
    }

    /// All that waits for the person. The core tells of what is on screen by itself, and of the rest only that something
    /// does.
    pub(super) fn requests(&self) {
        self.link.keep::<permissions::List>(threads::AboutParams::default(), Change::Permissions);
        self.link.keep::<questions::List>(threads::AboutParams::default(), Change::Questions);
        secret::ask(&self.link);
    }

    /// What is written and not sent in every conversation, a page at a time: the list marks them.
    pub(super) fn unsent(&self, after: Option<Key>) {
        self.link.try_ask::<ListPage>(PageParams { after }, |answer| {
            News::unless_cut(answer, |answer| match answer {
                Ok(page) => News::read(Ok(page.records), |records| News::Unsent(records, page.next)),
                Err(problem) => News::Refused(problem.message),
            })
        });
    }

    /// What the page in view shows, as it is now.
    pub(super) fn ask_page(&self) {
        if let Shown::Settings(page) = self.shown {
            page.asks().iter().for_each(|ask| ask.run(&self.link));
            // The list of the pages, which a phone goes back to from any of them, says whether dictation is ready.
            #[cfg(target_arch = "wasm32")]
            Ask::learn::<api::speech::Read>(Empty {}).run(&self.link);
            self.ask_sights(&self.store.projects);
        }
        if self.shown == Shown::Incidents {
            for (link, store) in self.linked() {
                incidents::ask(&store.projects.iter().map(|project| project.id).collect::<Vec<_>>(), link);
            }
        }
        self.ask_sheet();
    }

    /// What these projects let their agents see, while the page shows it.
    pub(super) fn ask_sights(&self, projects: &[Project]) {
        if self.shown == Shown::Settings(Page::Machines) {
            sights::asks(projects).iter().for_each(|ask| ask.run(&self.link));
        }
    }

    /// The incidents of these projects, while the page shows them.
    pub(super) fn ask_incidents(&self, projects: Vec<ProjectId>) {
        if self.on_screen() == Shown::Incidents {
            incidents::ask(&projects, &self.link);
        }
    }

    /// Where the sign-in of each server stands, which has a question of its own.
    pub(super) fn signs<'a>(&self, all: impl IntoIterator<Item = &'a Server>) {
        for server in all.into_iter().filter(|server| signs::has(server)) {
            let params = ById { id: server.id.clone() };
            self.link.ask::<Standing>(params, |sign| Change::Sign(sign).into());
        }
    }

    /// What the page about a mochi shows.
    pub(super) fn ask_sheet(&self) {
        self.sheet.iter().flat_map(Sheet::asks).for_each(|ask| ask.run(&self.link));
    }

    pub(super) fn mochis(&self) {
        // All the desks while the list shows them, else that of the mochi in view.
        let here = self.shown.thread().and_then(|thread| Here::of(&self.store, thread)).map(|here| here.profile.id);
        let params = mochis::GetParams { desk: self.sidebar.kept.mochis_shut.then_some(here), ..Default::default() };
        self.link.keep::<mochis::Get>(params, |known| Change::Mochis(Box::new(known)));
    }

    /// Every conversation, with those that are put away when the list or a search shows some of them.
    pub(super) fn list(&self) {
        Ask::list(self.sidebar.kept.display.done).run(&self.link);
        let own = self.sidebar.put_away().into_iter().filter(|project| self.store.project(*project).is_some());
        own.for_each(|project| self.put_away(Some(project)));
        if self.sidebar.shows_archived() || self.search.is_some() {
            self.put_away(None);
        }
    }

    pub(super) fn put_away(&self, project_id: Option<ProjectId>) {
        let params = threads::ListParams { project_id, include_archived: true };
        self.link.try_ask::<threads::List>(params, |answer| {
            News::unless_cut(answer, |answer| News::read(answer, Change::PutAway))
        });
    }

    /// Asks for something whose effect comes as events.
    pub(super) fn tell<M: Method<Params: Send + 'static>>(&self, params: M::Params) {
        self.link.ask::<M>(params, |_| News::Done);
    }

    /// The pull request of a conversation, and what its turn did so far when it is at work.
    pub(super) fn learn(&mut self, thread_id: ThreadId) {
        self.store.pulls.entry(thread_id).or_insert_with(|| {
            self.link.try_ask::<pulls::Badged>(pulls::LookParams { thread_id, refresh: false }, move |answer| {
                // One that cannot be read is one that is not shown.
                Change::Pull(thread_id, answer.ok().flatten()).into()
            });
            None
        });
        if !self.sidebar.kept.experiments.is_on(Experiment::Wave) {
            return;
        }
        self.store.steps.entry(thread_id).or_insert_with(|| {
            let params = StepsParams { thread_ids: vec![thread_id], since: None };
            self.link.show::<Steps>(params, |answer| Change::Steps(answer.turns).into());
            Vec::new()
        });
    }

    pub(super) fn open(&mut self, thread_id: ThreadId, previous: Option<ThreadId>) {
        self.timeline.refused = None;
        let previous = previous.map(|thread| SomeId(thread.to_string()));
        let params = threads::GetParams {
            limit: Some(PAGE),
            max_bytes: Some(PAGE_BYTES),
            open: Some(Open { previous, mark_read: !self.hidden, requests: None }),
            ..threads::GetParams::page(thread_id)
        };
        let returns = self.hub.opens.is_some();
        self.link.try_ask::<threads::Get>(params, move |answer| match answer {
            // The person did not ask for it: the window goes elsewhere.
            Err(problem) if returns && problem.code == code::NOT_FOUND => News::ThreadGone(thread_id, false),
            answer => News::unless_cut(answer, |answer| match answer.map(|snapshot| snapshot.read()) {
                Ok(Ok(snapshot)) => News::Opened(Box::new(Conversation::from(snapshot))),
                Ok(Err(unread)) => News::NotOpened(thread_id, unread.to_string().into()),
                Err(problem) => News::NotOpened(thread_id, problem.into()),
            }),
        });
        self.requests();
        self.team(thread_id);
        self.runs(thread_id);
        self.cut(thread_id);
        self.link.try_ask::<pulls::Linked>(pulls::LookParams { thread_id, refresh: false }, move |answer| {
            // There may be no way to ask GitHub.
            answer.map_or(News::Done, |pulls| News::Said(thread_id, Said::Pulls(pulls)))
        });
    }

    /// Asks who works for a conversation. One that is not there is told where it would show.
    pub(super) fn team(&self, thread_id: ThreadId) {
        self.link.try_ask::<team::Get>(threads::ThreadParams { thread_id }, move |team| match team {
            Err(problem) if problem.code == code::NOT_FOUND => News::Done,
            team => News::unless_cut(team, |team| News::or_refused(team, |team| News::Team(thread_id, Box::new(team)))),
        });
    }

    /// Asks which workflows a conversation started. Those that are known stay when it cannot be read.
    pub(super) fn runs(&self, thread_id: ThreadId) {
        self.link.try_ask::<workflows::List>(threads::ThreadParams { thread_id }, move |runs| {
            runs.map_or(News::Done, |runs| News::Said(thread_id, Said::Runs(runs)))
        });
    }

    /// Asks whether what it writes to others is held back.
    pub(super) fn cut(&self, thread_id: ThreadId) {
        self.link.try_ask::<talk::Get>(threads::ThreadParams { thread_id }, move |talk| {
            talk.map_or(News::Done, |talk| News::Said(thread_id, Said::Cut(panel::is_cut(&talk))))
        });
    }

    /// Asks what each of them did since they were given work.
    pub(super) fn works(&self, thread: ThreadId) {
        let team = self.store.open.as_ref().and_then(|open| open.team.as_ref());
        let Some(team) = team.filter(|_| self.timeline.score.is_some()) else {
            return;
        };
        let thread_ids = team.members.iter().map(|member| member.thread).collect();
        self.link.show::<Steps>(StepsParams { thread_ids, since: Some(team.from) }, move |works| {
            News::Said(thread, Said::Worked(works.turns))
        });
    }

    /// Asks what a person said before what is known of a conversation. An older core has no way to say it.
    pub(super) fn prompts(&self, thread_id: ThreadId) {
        self.link.try_ask::<Prompts>(threads::ThreadParams { thread_id }, move |answer| {
            News::Said(thread_id, Said::Prompts(answer.ok().map(|answer| answer.prompts)))
        });
    }

    pub(super) fn older(&self, thread_id: ThreadId, before: MessageId) {
        // Whoever goes to a message goes past all that is between, and waits for it.
        let times = if self.timeline.goal.is_some() { 5 } else { 1 };
        let (limit, max_bytes, light) = (Some(times * PAGE), Some(times * PAGE_BYTES), Light::PAGE);
        let params =
            messages::ListParams { thread_id, before: Some(before), after: None, from: None, limit, max_bytes, light };
        self.link.try_ask::<messages::List>(params, move |older| {
            let older =
                older.map(|older| Older { messages: page(&older.messages), turns: older.turns, before: older.before });
            News::Older(
                thread_id,
                before,
                older.map_err(|problem| (!link::is_cut(&problem)).then_some(problem.message)),
            )
        });
    }

    /// Fetches the plans of a page, which are read without being opened.
    pub(super) fn plans(&self) {
        let messages = self.store.open.iter().flat_map(|open| &open.messages);
        for message in messages {
            let parts = message.parts.iter().enumerate().filter(|(_, part)| crate::plan::comes(part));
            for (index, _) in parts {
                self.complete((message.head.id, index));
            }
        }
    }

    /// Fetches all of a part that a person opened, when the page only had a light copy of it.
    pub(super) fn complete(&self, (message_id, index): Source) -> Option<()> {
        let open = self.store.open.as_ref()?;
        let thread_id = open.thread;
        let whole = move |part| News::Said(thread_id, Said::Part(message_id, index, Box::new(part)));
        match open.part(message_id, index)? {
            Part::Tool(call) => {
                let light = [call.input_deferred, call.output_deferred, call.documents_deferred];
                light.contains(&Some(true)).then_some(())?;
                let tool_id = call.tool_id.clone();
                let params = messages::ToolParams { thread_id, message_id, tool_id, diffs_only: false };
                self.link.try_ask::<messages::ToolPart>(params, move |answer| {
                    News::read(answer.map(|answer| answer.part), whole)
                });
            }
            Part::Thinking(thought) => {
                thought.text_deferred.filter(|light| *light)?;
                let light = messages::Thinking { text_deferred: None, ..thought.clone() };
                let params = messages::PartParams { thread_id, message_id, part_index: index };
                self.link.ask::<messages::ThinkingText>(params, move |all| {
                    whole(Part::Thinking(messages::Thinking { text: all.text, ..light }))
                });
            }
            _ => {}
        }
        Some(())
    }

    pub(super) fn models(&mut self, provider_id: String, refresh: bool) {
        let Some(account_id) = self.store.account(&provider_id).map(|account| account.id) else {
            return;
        };
        if !self.store.asked.insert(provider_id.clone()) && !refresh {
            return;
        }
        let asked = provider_id.clone();
        let params = providers::ProbeParams { provider_id: asked, account_id, refresh, revalidate: false, model: None };
        self.link.try_ask::<providers::Probe>(params, move |answer| match answer {
            Ok(catalog) => Change::models(provider_id, &catalog.models).map_or(News::Done, News::Store),
            // Only a person who asked for them is told that there are none.
            Err(problem) if refresh => News::Refused(problem.message),
            Err(_) => News::Done,
        });
    }
}
