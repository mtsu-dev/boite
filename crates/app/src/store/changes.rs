//! How the store changes: nothing else writes in it what the core says.

use super::{Change, Conversation, Request, Said, Store};
use crate::{choices, chords::Chords, desk::away::Away, facts::Fact, kept::ahead::Ahead, mochis};
use api::{
    ThreadId,
    core::CoreInfo,
    keybindings,
    settings::Settings,
    steps::{Stepped, Work},
    threads::{Thread, ThreadStatus},
};
use serde_json::Value;
use std::{cmp::Reverse, collections::HashSet, mem};

impl Store {
    /// The core is there. What was asked about its conversations is asked again.
    pub fn connected(&mut self, core: CoreInfo) {
        (self.connected, self.away, self.unlisted) = (true, Away::Looking, false);
        self.copied.over();
        self.info = Some(core.clone());
        self.broke.take().into_iter().for_each(|broke| self.problems.say(broke));
        (self.core, self.boite) = (core.core_id, core.version);
        self.presence.again();
        (self.machine, self.os, self.features) = (core.hostname, core.os, core.features);
        self.tracking = core.trace;
        self.endpoint = Some(core.endpoint);
        self.people.forget();
        self.pulls.clear();
        self.steps.clear();
        self.asked.clear();
        self.whole.clear();
        self.archive = false;
        self.listed();
    }

    /// Puts a conversation on screen.
    pub fn open(&mut self, mut conversation: Conversation) {
        // Read again where a prompt was taken back, it can still be put back there.
        let ends = |open: &Conversation| (open.thread, open.messages.last().map(|message| message.head.id));
        let mut before = self.open.take().filter(|open| open.thread == conversation.thread);
        // Who works for it is asked again, and is on screen until then.
        if let Some(open) = &mut before {
            (conversation.team, conversation.told) = (open.team.take(), mem::take(&mut open.told));
            conversation.prompts = open.prompts.take();
            (conversation.runs, conversation.natives) = (mem::take(&mut open.runs), mem::take(&mut open.natives));
            (conversation.steps, conversation.flows) = (mem::take(&mut open.steps), open.flows);
            // What they were drawn at is not told again. One that could not be drawn is tried once more.
            let drawn = mem::take(&mut open.shapes).into_iter().filter(|(_, size)| size.is_some());
            conversation.shapes.extend(drawn);
        }
        let before = before.filter(|open| ends(open) == ends(&conversation));
        conversation.taken = conversation.taken.or(before.and_then(|open| open.taken));
        self.open = Some(conversation);
        self.looks();
        self.listed();
    }

    /// Hands what was said to the conversation on screen, when it was said there.
    pub fn said(&mut self, thread: ThreadId, said: Said) {
        let Some(open) = self.open.as_mut().filter(|open| open.thread == thread) else {
            return;
        };
        let asks = matches!(said, Said::Message(_) | Said::Part(..));
        let is_team = matches!(said, Said::Team(_));
        open.hear(said);
        if is_team {
            open.follow(&self.threads);
        }
        if asks && self.looks() {
            self.listed();
        }
    }

    pub fn apply(&mut self, change: Change) {
        match change {
            // No list shows any of these.
            Change::Login(login) => return put(&mut self.logins, login, |login| login.account_id),
            Change::Sign(sign) => return put(&mut self.signs, sign, |sign| sign.id.clone()),
            Change::Installing(agent, state) => {
                let known = self.providers.iter_mut().find(|known| known.id == agent);
                return known.into_iter().for_each(|known| known.install = Some(state.clone()));
            }
            Change::Incidents(project, incidents) => return self.incidents.read(project, incidents),
            Change::Incident(incident) => return self.incidents.put(*incident),
            Change::Screens(thread, screens) => return self.played.finds(thread, &screens),
            Change::Steps(turns) => return self.did(turns),
            Change::Stepped(stepped) => return self.step(stepped),

            Change::Lost => {
                self.connected = false;
                self.open.iter_mut().for_each(|open| open.stood = true);
            }
            Change::Away(away) => {
                if away == Away::Refused {
                    self.unstand();
                    // Nothing of it is left on the disk.
                    self.ahead = Ahead::default();
                }
                return self.away = away;
            }
            Change::Copy(copy) => self.stand(*copy),
            Change::Ahead(came) => return self.came_ahead(came),
            Change::Projects(projects) => (self.projects, self.listed) = (projects, true),
            Change::Categories(categories) => self.categories = categories,
            Change::Project(project) => put(&mut self.projects, project, |project| project.id),
            Change::ProjectGone(id) => self.projects.retain(|project| project.id != id),
            Change::Accounts(accounts) => (self.accounts, self.heard[0]) = (accounts, true),
            Change::Account(account) => put(&mut self.accounts, account, |account| account.id),
            Change::AccountGone(id) => self.accounts.retain(|account| account.id != id),
            Change::Providers(providers) => {
                (self.providers, self.heard[1]) = (providers, true);
                self.asked.clear();
                self.whole.clear();
            }
            Change::Models(agent, models) => {
                let known = self.providers.iter_mut().find(|known| known.id == agent);
                known.into_iter().for_each(|known| known.models.clone_from(&models));
                self.whole.insert(agent);
            }
            Change::Settings(settings) => self.set(*settings),
            Change::Keys(chosen) => {
                self.chords = Chords::of(Some(&chosen));
                self.facts.keep(Fact::of::<keybindings::Get>(Ok(chosen)));
            }
            Change::Mochis(known) => {
                self.mochis = mochis::of(&known);
                self.facts.keep(Fact::of::<api::mochis::Get>(Ok(*known)));
            }
            Change::Threads(threads) => {
                (self.threads, self.heard[2], self.unlisted) = (threads.into(), true, false);
                self.ahead.anew();
            }
            Change::Unlisted => return self.unlisted = true,
            Change::Archive(threads) => {
                self.archive = true;
                return self.apply(Change::PutAway(threads));
            }
            Change::PutAway(threads) => {
                let known: HashSet<_> = threads.iter().map(|thread| thread.id).collect();
                self.threads.retain(|thread| !known.contains(&thread.id));
                threads.into_iter().for_each(|thread| self.threads.put(thread));
            }
            Change::Thread(thread) => self.keep(*thread),
            Change::ThreadGone(id) => {
                self.threads.retain(|thread| thread.id != id);
                self.open.take_if(|open| open.thread == id);
                self.ahead.lost(id);
            }
            Change::Progress(changed) => {
                if let Some(thread) = self.threads.get_mut(changed.thread_id) {
                    thread.progress = Some(changed.progress);
                }
            }
            Change::Load(changed) => {
                if let Some(thread) = self.threads.get_mut(changed.thread_id) {
                    thread.load = Some(changed.load);
                }
            }
            Change::Permissions(all) => {
                self.requests.retain(|asked| !matches!(asked, Request::Permission(_)));
                self.requests.extend(all.into_iter().map(Request::Permission));
            }
            Change::Questions(all) => {
                self.requests.retain(|asked| !matches!(asked, Request::Question(_)));
                self.requests.extend(all.into_iter().map(|asked| Request::Question(Box::new(asked))));
            }
            Change::Asked(asked) => put(&mut self.requests, asked, Request::which),
            Change::Answered(which) => self.requests.retain(|asked| asked.which() != which),
            Change::Pull(thread, badge) => {
                // Every row that comes on screen asks for its own, and most have none.
                if self.pulls.insert(thread, badge.clone()).flatten() == badge {
                    return;
                }
            }
        }
        self.listed();
    }

    /// Something of a list is no longer as it was.
    fn listed(&mut self) {
        self.requests.sort_by_key(|asked| Reverse(asked.since()));
        if let Some(open) = &mut self.open {
            open.waits = self.requests.iter().any(|asked| asked.holds() && asked.thread() == open.thread);
            open.follow(&self.threads);
        }
        self.version += 1;
    }

    fn set(&mut self, settings: Settings) {
        if let Ok(Value::Object(all)) = serde_json::to_value(&settings) {
            self.settings.extend(all);
        }
        self.favorites = settings.model_favorites.items.0;
    }

    /// Keeps a conversation as the core says it is, but for what the person chose since.
    fn keep(&mut self, mut thread: Thread) {
        if let Some((_, choice)) = self.choosing.get(&thread.id) {
            choices::put(&mut thread, choice.clone());
        }
        if !matches!(thread.status, ThreadStatus::Running | ThreadStatus::Queued | ThreadStatus::Waiting) {
            self.steps.remove(&thread.id).and_then(|_| self.pulls.remove(&thread.id));
        }
        // Answered elsewhere, while it was not on screen.
        if thread.status != ThreadStatus::Waiting && self.open.as_ref().is_none_or(|open| open.thread != thread.id) {
            self.looked(thread.id);
        }
        self.threads.put(thread);
    }

    /// The core took what was chosen for a conversation, or said why not.
    pub fn chosen(&mut self, id: ThreadId, problem: Option<String>) {
        self.choosing.retain(|thread, (left, _)| {
            *left -= usize::from(*thread == id);
            *left > 0
        });
        problem.into_iter().for_each(|why| self.problems.say(why));
        self.listed();
    }

    /// What turns did until now.
    fn did(&mut self, turns: Vec<Work>) {
        for Work { thread_id, mut steps, .. } in turns {
            // Those that came as events since it was asked are newer.
            let known = self.steps.entry(thread_id).or_default();
            known.drain(..).for_each(|step| put(&mut steps, step, |step| (step.message_id, step.part_index)));
            *known = steps;
        }
    }

    fn step(&mut self, stepped: Stepped) {
        if let Some(steps) = self.steps.get_mut(&stepped.thread_id) {
            put(steps, stepped.step, |step| (step.message_id, step.part_index));
        }
    }
}

/// Replaces the one with the same id, or adds it.
pub(super) fn put<T, I: PartialEq>(list: &mut Vec<T>, item: T, id: impl Fn(&T) -> I) {
    match list.iter_mut().find(|known| id(known) == id(&item)) {
        Some(known) => *known = item,
        None => list.push(item),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn provider_updates_clear_probed_model_state() {
        let agent: api::providers::Provider = serde_json::from_value(json!({
            "id": "antigravity", "name": "Antigravity", "shortName": "Antigravity",
            "protocol": "acp", "available": true, "enabled": true, "models": [],
        }))
        .unwrap();
        let mut store = Store::default();
        store.apply(Change::Providers(vec![agent.clone()]));
        store.asked.insert("antigravity".into());
        store.apply(Change::Models("antigravity".into(), vec![]));
        assert!(store.whole.contains("antigravity"));
        assert!(store.asked.contains("antigravity"));

        store.apply(Change::Providers(vec![agent]));
        assert!(!store.whole.contains("antigravity"));
        assert!(!store.asked.contains("antigravity"));
    }

    /// Each row asks for its own as it comes on screen: a list that is scrolled would be made again at every frame.
    #[test]
    fn a_pull_request_that_is_as_before_does_not_make_the_list_again() {
        let (mut store, thread) = (Store::default(), ThreadId::new());
        let mut hears = |badge: Value| {
            let before = store.version;
            store.apply(Change::Pull(thread, serde_json::from_value(badge).unwrap()));
            assert!(store.pulls.contains_key(&thread), "it is not asked again");
            store.version != before
        };
        let pull = |state: &str| json!({ "number": 12, "url": "u", "state": state });
        assert!(!hears(json!(null)), "it has none, and nobody knew of one");
        assert!(hears(pull("OPEN")));
        assert!(!hears(pull("OPEN")));
        assert!(hears(pull("MERGED")));
        assert!(hears(json!(null)));
    }
}
