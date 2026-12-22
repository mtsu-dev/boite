//! What the window asks the core for, besides what a person orders.

use super::{App, PAGE, PAGE_BYTES, Shown};
use crate::{
    experiments::Experiment,
    facts::Errand,
    mochis::{Here, Sheet},
    pages::mcp::signs,
    store::{Conversation, News, page, readable},
    work::Source,
};
use api::{
    Empty, MessageId, Method, ProjectId, ThreadId, accounts, installs, keybindings,
    mcp::{Listed, ServerParams, Standing},
    messages::{self, Part},
    mochis, permissions, projects, providers, pulls, questions, settings,
    steps::{Steps, StepsParams},
    team,
    threads::{self, Open},
    update,
};

impl App {
    /// Asks for everything the window shows: the core is new, or was away.
    pub(super) fn greet(&self) {
        self.link.ask::<projects::List>(Empty {}, |answer| News::or_refused(answer, News::Projects));
        self.link.ask::<accounts::List>(Empty {}, |answer| News::or_refused(answer, News::Accounts));
        self.link.ask::<providers::List>(Empty {}, |answer| {
            News::or_refused(answer, |listing| News::Providers(readable(&listing.loaded)))
        });
        self.link.ask::<settings::Get>(Empty {}, |answer| News::or_refused(answer, News::settings));
        self.link.ask::<permissions::List>(permissions::ListParams::default(), |answer| {
            News::or_refused(answer, News::Permissions)
        });
        self.link.ask::<questions::List>(permissions::ListParams::default(), |answer| {
            News::or_refused(answer, News::Questions)
        });
        self.link.ask::<keybindings::Get>(Empty {}, |answer| News::or_refused(answer, News::Keys));
        for errand in [
            Errand::learn::<accounts::Quotas>(accounts::QuotasParams { refresh: false, request_id: None }),
            Errand::learn::<update::Get>(update::StatusParams { refresh: false }),
            Errand::learn::<installs::Updates>(installs::UpdatesParams { refresh: false }),
        ] {
            errand.run(&self.link);
        }
        self.ask_page();
        self.mochis();
        self.list();
        if let Shown::Thread(thread) = self.shown {
            self.open(thread, None);
        }
    }

    /// What the page in view shows, as it is now.
    pub(super) fn ask_page(&self) {
        if let Shown::Settings(page) = self.shown {
            page.asks().iter().for_each(|errand| errand.run(&self.link));
        }
        self.ask_sheet();
    }

    /// Where the sign-in of each server stands, which has a question of its own.
    pub(super) fn signs(&self, all: &Listed) {
        for server in all.servers.iter().filter(|server| signs::has(server)) {
            let params = ServerParams { id: server.id.clone() };
            self.link.ask::<Standing>(params, |answer| News::or_refused(answer, |sign| News::Sign(sign, false)));
        }
    }

    /// What the page about a mochi shows.
    pub(super) fn ask_sheet(&self) {
        self.sheet.iter().flat_map(Sheet::asks).for_each(|errand| errand.run(&self.link));
    }

    pub(super) fn mochis(&self) {
        // Of one desk at most, that of the mochi in view.
        let here = self.thread().and_then(|thread| Here::of(&self.store, thread)).map(|here| here.profile.id);
        let params = mochis::GetParams { desk: Some(here), ..Default::default() };
        self.link.ask::<mochis::Get>(params, |answer| News::or_refused(answer, |known| News::Mochis(Box::new(known))));
    }

    /// Every conversation, with those that are put away when the list shows some of them.
    pub(super) fn list(&self) {
        let params = threads::ListParams { include_archived: self.sidebar.kept.display.done, ..Default::default() };
        self.link.ask::<threads::List>(params, |answer| News::read(answer, News::Threads));
        self.sidebar.put_away().into_iter().for_each(|project| self.put_away(project));
    }

    pub(super) fn put_away(&self, project: ProjectId) {
        let params = threads::ListParams { project_id: Some(project), include_archived: true };
        self.link.ask::<threads::List>(params, |answer| News::read(answer, News::PutAway));
    }

    /// Asks for something whose effect comes as events.
    pub(super) fn tell<M: Method>(&self, params: M::Params)
    where
        M::Params: Send + 'static,
        M::Answer: serde::de::DeserializeOwned,
    {
        self.link.ask::<M>(params, |answer| News::or_refused(answer, |_| News::Done));
    }

    /// The pull request of a conversation, and what its turn did so far when it is at work.
    pub(super) fn learn(&mut self, thread_id: ThreadId) {
        self.store.pulls.entry(thread_id).or_insert_with(|| {
            self.link.ask::<pulls::Badged>(pulls::LookParams { thread_id, refresh: false }, move |answer| {
                // One that cannot be read is one that is not shown.
                News::Pull(thread_id, answer.ok().flatten())
            });
            None
        });
        if !self.sidebar.kept.experiments.is_on(Experiment::Wave) {
            return;
        }
        self.store.steps.entry(thread_id).or_insert_with(|| {
            let params = StepsParams { thread_ids: vec![thread_id], since: None };
            self.link.ask::<Steps>(params, |answer| News::or_refused(answer, |answer| News::Steps(answer.turns)));
            Vec::new()
        });
    }

    pub(super) fn open(&self, thread_id: ThreadId, previous: Option<ThreadId>) {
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
    pub(super) fn team(&self, thread_id: ThreadId) {
        self.link.ask::<team::Get>(team::GetParams { thread_id }, move |answer| {
            News::or_refused(answer, |team| News::Team(thread_id, Box::new(team)))
        });
    }

    /// Asks what each of them did since they were given work.
    pub(super) fn works(&self, thread: ThreadId) {
        let team = self.store.open.as_ref().and_then(|open| open.team.as_ref());
        let Some(team) = team.filter(|_| self.timeline.score.is_some()) else { return };
        let thread_ids = team.members.iter().map(|member| member.thread).collect();
        self.link.ask::<Steps>(StepsParams { thread_ids, since: Some(team.from) }, move |answer| {
            News::or_refused(answer, |works| News::Worked(thread, works.turns))
        });
    }

    pub(super) fn older(&self, thread_id: ThreadId, before: MessageId) {
        let (limit, max_bytes) = (Some(PAGE), Some(PAGE_BYTES));
        let params =
            messages::ListParams { thread_id, before: Some(before), after: None, from: None, limit, max_bytes };
        self.link.ask::<messages::List>(params, move |answer| {
            News::or_refused(answer, |older| News::Older(thread_id, page(&older.messages), older.before))
        });
    }

    /// Fetches all of a part that a person opened, when the page only had a light copy of it.
    pub(super) fn complete(&self, (message_id, index): Source) -> Option<()> {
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

    pub(super) fn models(&mut self, provider_id: String, refresh: bool) {
        let Some(account_id) = self.store.account(&provider_id).map(|account| account.id) else { return };
        if !self.store.asked.insert(provider_id.clone()) && !refresh {
            return;
        }
        let asked = provider_id.clone();
        let params = providers::ProbeParams { provider_id: asked, account_id, refresh, revalidate: false, model: None };
        self.link.ask::<providers::Probe>(params, move |answer| match answer {
            Ok(catalog) => News::models(provider_id, &catalog.models).unwrap_or(News::Done),
            // Only a person who asked for them is told that there are none.
            Err(problem) if refresh => News::Refused(problem.message),
            Err(_) => News::Done,
        });
    }
}
