//! What each event of the core becomes in the window: a line for each. One that has none is not for the window.

use super::{Change, News, Request, Said, Which, readable};
use crate::{desk, facts::Fact, notices, presence, secret, sending::Heard};
use api::{
    Event, Json, ThreadId, accounts, activity, announcements, asides, brain,
    branches::{Restored, Truncated},
    browser, composer, council, devices, gateway, group, hooks, incidents, installs, keybindings, logs, mcp, messages,
    mobiles, mochis, panel, panel_apps, permissions, policy, projects, providers, pulls, questions, secrets, settings,
    steps, talk, team,
    threads::{self, Thread},
    todos, trace, transcripts, trash, turns, update, windows, workflows,
};
use client::Told;
use serde::de::DeserializeOwned;
use std::{collections::HashMap, sync::LazyLock};

impl News {
    /// What an event says, or nothing when this window shows nothing of it.
    pub fn hear(told: Told) -> Option<Self> {
        static EVENTS: LazyLock<Events> = LazyLock::new(events);
        EVENTS.0.get(&*told.name)?(told)
    }
}

fn events() -> Events {
    let mut events = Events::default();

    // The conversations.
    events.store(|threads::Created(row)| thread(&row));
    events.store(|threads::Updated(row)| thread(&row));
    events.store(|changed: threads::ProgressChanged| Change::Progress(changed));
    events.store(|changed: threads::LoadChanged| Change::Load(changed));
    events.store(|step: steps::Stepped| Change::Stepped(step));
    events.window(|gone: threads::Removed| News::ThreadGone(gone.thread_id, gone.undoable != Some(true)));
    events.window(|changed: team::Changed| News::Stirred(changed.thread_id));

    // What was said in the one on screen.
    events.said(|messages::Started(message)| (message.head.thread_id, Said::Message(Box::new(message))));
    events.said(|delta: messages::Delta| (delta.thread_id, Said::Delta(delta)));
    events.said(|messages::PartChanged { thread_id, message_id, part_index, part }| {
        Some((thread_id, Said::Part(message_id, part_index, Box::new(part.read().ok()?))))
    });
    events.said(|ended: messages::Completed| (ended.thread_id, Said::Ended(ended)));
    events.said(|changed: threads::CommandsChanged| (changed.thread_id, Said::Commands(changed)));
    events.said(|changed: threads::BackgroundChanged| (changed.thread_id, Said::Background(changed)));
    events.said(|changed: activity::ActivityChanged| (changed.thread_id, Said::Activity(changed)));
    events.said(|changed: activity::SuggestionChanged| (changed.thread_id, Said::Suggested(changed.suggestion)));
    events.said(|now: turns::Switched| (now.thread_id, Said::Switched(Box::new(now))));
    events.said(|links: pulls::LinksChanged| (links.thread_id, Said::Pulls(links.pull_requests)));
    events.said(|trace::Noted(event)| Some((event.thread_id?, Said::Memory(Box::new(event)))));
    events.window(|turns::Started(turn)| News::Turn(Box::new(turn)));
    events.window(|turns::Finished(turn)| News::Turn(Box::new(turn)));
    events.window(|Truncated(at)| News::Turned(at.thread_id));
    events.window(|Restored(at)| News::Turned(at.thread_id));
    events.window(|answer: asides::AsideAnswered| News::Aside(answer));
    events.window(|composer::Updated(record)| News::from(Heard::Kept(record)));

    events.window(|line: logs::Line| News::Wrong(Box::new(line)));

    // What waits on the person.
    events.store(|permissions::Requested(asked)| Change::Asked(Request::Permission(asked)));
    events.store(|done: permissions::Resolved| Change::Answered(Which::Permission(done.request_id)));
    events.store(|questions::Asked(asked)| Change::Asked(Request::Question(Box::new(asked))));
    events.store(|done: questions::Answered| Change::Answered(Which::Question(done.question_id)));

    events.window(|secrets::Requested(asked)| News::Secret(secret::Heard::Asked(asked)));
    events.window(|done: secrets::Resolved| News::Secret(secret::Heard::Closed(done.request_id)));
    events.window(|now: secrets::HeldChanged| News::Secret(secret::Heard::Holds(now)));

    // The projects, the mochis and the agents.
    events.window(|projects::Added(project)| News::Project(project));
    events.window(|projects::Updated(project)| News::Project(project));
    events.store(|changed: incidents::Changed| Change::Incident(Box::new(changed.incident)));
    events.store(|gone: projects::Removed| Change::ProjectGone(gone.project_id));
    events.store(|changed: projects::CategoriesChanged| Change::Categories(changed.categories));
    events.window(|_: api::contacts::Updated| News::People(crate::people::Heard::Changed));
    events.window(|changed: api::shared::Changed| News::People(crate::people::Heard::shares(changed)));
    events.window(|_: mochis::Changed| News::MochisChanged);
    events.store(|accounts::Updated(account)| Change::Account(account));
    events.store(|gone: accounts::Removed| Change::AccountGone(gone.account_id));
    events.store(|login: accounts::Login| Change::Login(login));
    events.window(|accounts::QuotasUpdated(quotas)| News::Learned(Fact::of::<accounts::Quotas>(Ok(quotas))));
    events.window(|one: accounts::QuotaProgress| News::Limits(crate::limits::reads::Heard::One(Box::new(one))));
    events.window(|alert: accounts::QuotaAlert| News::Notice(notices::Heard::Limit(Box::new(alert))));
    events.window(|gateway::PoolsUpdated(pools)| News::Learned(Fact::of::<gateway::Quotas>(Ok(pools))));
    events.store(|providers::Updated(all)| Change::Providers(readable(&all.loaded)));
    events.store(|probed: providers::Probed| Change::models(probed.provider_id, &probed.models));
    events.store(|at: installs::Progress| Change::Installing(at.provider_id, at.state));

    // The settings.
    events.store(|settings::Updated(settings)| Change::Settings(Box::new(settings)));
    events.store(|keys: keybindings::Keybindings| Change::Keys(keys));
    events.window(|wanted: update::AppWanted| News::Update(desk::update::Heard::Wanted(wanted.version)));
    events.window(|update::Changed(status)| News::Learned(Fact::of::<update::Get>(Ok(status))));
    events.window(|app: update::AppChanged| News::Learned(Fact::of::<update::GetApp>(Ok(app.status))));
    events.window(|status: api::presence::Status| News::Presence(presence::Heard::Shown(status)));
    events.window(|policy::Changed(policy)| News::Learned(Fact::of::<policy::Get>(Ok(policy))));
    events.window(|state: announcements::State| News::Learned(Fact::of::<announcements::List>(Ok(state))));
    events.window(|now: transcripts::Progress| News::Learned(Fact::of::<transcripts::Read>(Ok(now))));
    events.window(|installs::UpdatesChanged(all)| News::Learned(Fact::of::<installs::Updates>(Ok(all))));
    events.page::<mcp::Changed>();
    events.page::<api::plugins::Plugin>();
    events.page::<brain::Config>();
    events.page::<hooks::Changed>();
    events.window(|_: group::Updated| News::Group);
    events.window(|_: group::Presence| News::Group);
    events.page::<devices::SessionsUpdated>();
    events.page::<devices::NetworkChanged>();
    events.page::<trash::DeletionsUpdated>();

    // The panel.
    events.panel::<panel::Requested>();
    events.panel::<workflows::Changed>();
    events.panel::<todos::Updated>();
    events.panel::<browser::Changed>();
    events.panel::<windows::Changed>();
    events.panel::<mobiles::Changed>();
    events.panel::<talk::Changed>();
    events.panel::<council::Changed>();
    events.panel::<panel_apps::Changed>();
    events.panel::<trace::Started>();
    events.panel::<trace::Exited>();
    events.window(|event: trace::MemoryEvent| News::Memory(Box::new(event)));
    events
}

fn thread(row: &Json<Thread>) -> Option<Change> {
    Some(Change::Thread(Box::new(row.read().ok()?)))
}

/// What to make of each, by its name. Nothing comes of one with a record that this build cannot read.
#[derive(Default)]
struct Events(HashMap<&'static str, Hear>);

type Hear = Box<dyn Fn(Told) -> Option<News> + Send + Sync>;

impl Events {
    fn on<E: Event>(&mut self, hear: impl Fn(Told) -> Option<News> + Send + Sync + 'static) {
        self.0.insert(E::NAME, Box::new(hear));
    }

    /// For the window, which does something about it.
    fn window<E: Event + DeserializeOwned + 'static>(&mut self, news: fn(E) -> News) {
        self.on::<E>(move |told| Some(news(told.read().ok()?)));
    }

    /// Only for the store.
    fn store<E: Event + DeserializeOwned + 'static, C: Into<Option<Change>> + 'static>(&mut self, change: fn(E) -> C) {
        self.on::<E>(move |told| change(told.read().ok()?).into().map(News::Store));
    }

    /// Only for the conversation it was said in.
    fn said<E: Event + DeserializeOwned + 'static, S: Into<Option<(ThreadId, Said)>> + 'static>(
        &mut self,
        said: fn(E) -> S,
    ) {
        self.on::<E>(move |told| said(told.read().ok()?).into().map(|(thread, said)| News::Said(thread, said)));
    }

    /// A page of the settings asks again for what it shows.
    fn page<E: Event>(&mut self) {
        self.on::<E>(|_| Some(News::Stale));
    }

    /// Only a surface of the panel follows it, and reads it.
    fn panel<E: Event>(&mut self) {
        self.on::<E>(|told| Some(News::Told(told)));
    }
}
