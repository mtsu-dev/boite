//! What each event of the core becomes in the window: a line for each. One that has none is not for the window.

use super::{News, Request, Which, readable};
use crate::{facts::Fact, sending};
use api::{
    Event, Json, accounts, activity, asides, brain,
    branches::{Restored, Truncated},
    browser, composer, council, group, installs, keybindings, mcp, messages, mochis, permissions, projects, providers,
    pulls, questions, settings, steps, talk, team,
    threads::{self, Thread},
    todos, trace, turns, update, windows, workflows,
};
use client::Told;
use serde::de::DeserializeOwned;
use std::{collections::HashMap, sync::LazyLock};

type Hear = Box<dyn Fn(Told) -> Option<News> + Send + Sync>;

/// By the names of the events.
#[derive(Default)]
struct Events(HashMap<&'static str, Hear>);

impl Events {
    /// Nothing comes of an event with a record that this build cannot read.
    fn on<E: Event + DeserializeOwned + 'static, N: Into<Option<News>> + 'static>(&mut self, news: fn(E) -> N) {
        self.0.insert(E::NAME, Box::new(move |told| news(told.read().ok()?).into()));
    }

    /// Something a page shows changed, and the event does not say what.
    fn stale<E: Event>(&mut self) {
        self.0.insert(E::NAME, Box::new(|_| Some(News::Stale)));
    }

    /// Only a surface of the panel follows it, and reads it.
    fn panel<E: Event>(&mut self) {
        self.0.insert(E::NAME, Box::new(|told| Some(News::Told(told))));
    }
}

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
    events.on(|threads::Created(row)| thread(&row));
    events.on(|threads::Updated(row)| thread(&row));
    events.on(|gone: threads::Removed| News::ThreadGone(gone.thread_id));
    events.on(|changed: threads::ProgressChanged| News::Progress(changed));
    events.on(|changed: team::Changed| News::Stirred(changed.thread_id));
    events.on(|step: steps::Stepped| News::Stepped(step));

    // The one on screen.
    events.on(|messages::Started(message)| News::Message(Box::new(message)));
    events.on(|delta: messages::Delta| News::Delta(delta));
    events.on(|messages::PartChanged { thread_id, message_id, part_index, part }| {
        Some(News::Part(thread_id, message_id, part_index, Box::new(part.read().ok()?)))
    });
    events.on(|ended: messages::Completed| News::MessageEnded(ended));
    events.on(|turns::Started(turn)| News::Turn(Box::new(turn)));
    events.on(|turns::Finished(turn)| News::Turn(Box::new(turn)));
    events.on(|Truncated(at)| News::Turned(at.thread_id));
    events.on(|Restored(at)| News::Turned(at.thread_id));
    events.on(|changed: threads::CommandsChanged| News::Commands(changed));
    events.on(|changed: threads::BackgroundChanged| News::Background(changed));
    events.on(|changed: activity::ActivityChanged| News::Activity(changed));
    events.on(|answer: asides::AsideAnswered| News::Aside(answer));
    events.on(|links: pulls::LinksChanged| News::Pulls(links.thread_id, links.pull_requests));
    events.on(|composer::Updated(record)| News::from(sending::Heard::Kept(record)));

    // What waits for the person.
    events.on(|questions::Asked(asked)| News::Asked(Request::Question(Box::new(asked))));
    events.on(|done: questions::Answered| News::Answered(Which::Question(done.question_id)));
    events.on(|permissions::Requested(asked)| News::Asked(Request::Permission(asked)));
    events.on(|done: permissions::Resolved| News::Answered(Which::Permission(done.request_id)));

    // What they are about, and what runs them.
    events.on(|projects::Added(project)| News::Project(project));
    events.on(|projects::Updated(project)| News::Project(project));
    events.on(|gone: projects::Removed| News::ProjectGone(gone.project_id));
    events.on(|_: mochis::Changed| News::MochisChanged);
    events.on(|accounts::Updated(account)| News::Account(account));
    events.on(|gone: accounts::Removed| News::AccountGone(gone.account_id));
    events.on(|login: accounts::Login| News::Login(login));
    events.on(|accounts::QuotasUpdated(quotas)| News::Learned(Fact::of::<accounts::Quotas>(Ok(quotas))));
    events.on(|providers::Updated(all)| News::Providers(readable(&all.loaded)));
    events.on(|probed: providers::Probed| News::models(probed.provider_id, &probed.models));
    events.on(|at: installs::Progress| News::Installing(at.provider_id, at.state));

    // The settings.
    events.on(|settings::Updated(settings)| News::settings(settings));
    events.on(|keys: keybindings::Keybindings| News::Keys(keys));
    events.on(|update::Changed(status)| News::Learned(Fact::of::<update::Get>(Ok(status))));
    events.stale::<installs::UpdatesChanged>();
    events.stale::<mcp::Changed>();
    events.stale::<brain::Config>();
    events.stale::<group::Updated>();
    events.stale::<group::Presence>();

    // The panel.
    events.panel::<workflows::Changed>();
    events.panel::<todos::Updated>();
    events.panel::<browser::Changed>();
    events.panel::<windows::Changed>();
    events.panel::<talk::Changed>();
    events.panel::<council::Changed>();
    events.panel::<trace::Started>();
    events.panel::<trace::Exited>();
    events
}

fn thread(row: &Json<Thread>) -> Option<News> {
    Some(News::Thread(Box::new(row.read().ok()?)))
}
