//! What a person is told of while they look elsewhere: a turn that ended, a question, a limit. What is worth a word is
//! decided here. How it shows is the affair of a [`Desk`]: that of the system, or the one a test puts in its place.

mod looks;
#[cfg_attr(target_arch = "wasm32", path = "browser/notices.rs")]
#[cfg_attr(target_os = "android", path = "android/notices.rs")]
pub mod system;

pub use looks::Looks;

use crate::{
    app::{HOME, Seat, Shown},
    kept,
    link::Link,
    order::calls,
    pages::Page,
    store::{Message, News, Request, Store, page},
    texts::{DONE, FAILED, OPEN_CONVERSATION, Text},
    words::Words,
};
use api::{
    ThreadId, TurnId,
    accounts::{Period, QuotaAlert},
    messages::{Part, Role},
    push::{self, Kind, excerpt},
    questions::told,
    threads::{self, GetParams, Snapshot, ThreadStatus},
    turns::{Operation, Turn, TurnStatus},
};
use std::{collections::HashSet, mem, sync::Arc};

pub const NEEDS_ANSWER: Text = Text("Needs your answer", "Attend votre réponse");
pub const FIVE_HOUR: Text = Text("5-hour limit: {}% left", "Limite 5 h\u{a0}: {}\u{a0}% restants");
pub const WEEKLY: Text = Text("Weekly limit: {}% left", "Limite hebdo\u{a0}: {}\u{a0}% restants");
pub const UNABLE: Text = Text(
    "This computer cannot show notifications. Install a notification service, then turn them on again.",
    "Cet ordinateur ne peut pas afficher de notifications. Installez un service de notifications, puis réactivez-les.",
);

/// What the first message of a turn that ends can be behind: its pictures are messages too.
const TAIL: usize = 8;

/// Shows what it is given, and says what comes of it.
pub type Desk = Box<dyn FnMut(Errand, &Hears)>;
pub type Hears = Arc<dyn Fn(Heard) + Send + Sync>;

/// What a desk is asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Errand {
    Show(Notice),
    /// What it was about is over.
    Close(String),
    /// How many conversations wait for the person.
    Count(usize),
    /// All that waits for an answer on this machine, which has no name when it is that of the window.
    Waits {
        core: String,
        all: Vec<String>,
    },
    /// Only whether it can show any.
    Try,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// One takes the place of an older one with the same.
    pub id: String,
    pub title: String,
    pub body: String,
    /// What a press on it does, in a few words, and where it leads.
    pub press: String,
    pub to: (Seat, Shown),
    /// What the group calls the machine it is of, when that is another one.
    pub machine: Option<String>,
}

pub enum Heard {
    Pressed((Seat, Shown)),
    /// The same for one that another page showed, on the machine that the group calls so.
    #[cfg(afar)]
    PressedOn(String, Shown),
    /// Nothing on this machine shows them.
    Unable,
    /// A turn ended with these words, if it had any.
    Ended(ThreadId, TurnId, Option<String>),
    Limit(Box<QuotaAlert>),
}

/// The lists of what waits. What the first of each holds was there before the window.
#[derive(Clone, Copy)]
pub enum List {
    Permissions,
    Questions,
    Secrets,
}

/// What a notice depends on besides what it says.
#[derive(Clone, Copy)]
pub struct On<'a> {
    pub seat: Seat,
    pub store: &'a Store,
    pub kept: &'a kept::Notices,
    pub words: &'static Words,
    /// The conversation that a person has in front of them, in a window that has the keyboard.
    pub here: Option<ThreadId>,
}

impl On<'_> {
    /// What the group calls this one, unless it is that of the window.
    fn machine(&self) -> Option<String> {
        (self.seat != HOME).then(|| self.store.core.clone())
    }

    fn wants(&self, kind: Kind, thread: ThreadId) -> bool {
        let kind = kind.wide();
        // An open conversation does not prove that its person saw what it asks.
        let asks = matches!(kind, Kind::Approvals | Kind::Questions);
        self.kept.has(kind) && (asks || self.here != Some(thread))
    }
}

/// What a person was told of what waits on one machine.
#[derive(Default)]
pub struct Known {
    /// Which lists were heard.
    heard: [bool; 3],
    /// The same since the machine is there again. What it says until then can be of before.
    read: [bool; 3],
    /// What waits for an answer, and which of these were shown.
    waiting: HashSet<String>,
    shown: HashSet<String>,
}

impl Known {
    /// The core is new, or was away.
    pub const fn again(&mut self) {
        self.read = [false; 3];
    }
}

#[derive(Default)]
pub struct Notices {
    desk: Option<(Desk, Hears)>,
    /// What it knows of the machine in front.
    pub known: Known,
    /// How many conversations wait for the person, as it was last said, and what of the list that was read in.
    count: usize,
    version: Option<u64>,
}

impl Notices {
    /// From now on, what is worth it is shown there.
    pub fn show_on(&mut self, desk: Desk, hears: Hears) {
        self.desk = Some((desk, hears));
    }

    pub fn send(&mut self, errand: Errand) {
        if let Some((desk, hears)) = &mut self.desk {
            desk(errand, hears);
        }
    }

    /// Something that waits changed, maybe because the whole of a list was read.
    pub fn waits(&mut self, on: On, list: Option<List>) {
        let first = list.filter(|list| !mem::replace(&mut self.known.heard[*list as usize], true));
        list.into_iter().for_each(|list| self.known.read[list as usize] = true);
        let requests = on.store.requests.iter().rev().filter_map(|asked| {
            let (list, id, kind, said) = match asked {
                Request::Permission(asked) => {
                    (List::Permissions, asked.id.to_string(), Kind::Approvals, push::permission(asked))
                }
                Request::Question(asked) => {
                    (List::Questions, asked.id.to_string(), push::question(asked), told::head(&asked.text))
                }
                Request::Window(..) => return None,
            };
            Some((list, id, asked.thread(), kind, said))
        });
        let secrets = on.store.secrets.iter();
        // Only that somebody is wanted.
        let secrets =
            secrets.map(|asked| (List::Secrets, asked.id.to_string(), asked.thread_id, Kind::Questions, String::new()));
        let mut waiting = HashSet::new();
        for (list, id, thread, kind, said) in requests.chain(secrets) {
            let id = format!("request-{id}");
            let was_there = first.is_some_and(|first| first as usize == list as usize);
            if !self.known.waiting.contains(&id) && !was_there && on.wants(kind, thread) {
                let said = Some(excerpt(&said)).filter(|said| !said.is_empty());
                self.known.shown.insert(id.clone());
                self.show(on, id.clone(), thread, said.unwrap_or_else(|| on.words.say(NEEDS_ANSWER).into()));
            }
            waiting.insert(id);
        }
        let known = &mut self.known;
        known.waiting = waiting;
        for over in known.shown.extract_if(|id| !known.waiting.contains(id)).collect::<Vec<_>>() {
            self.send(Errand::Close(over));
        }
        if self.known.read == [true; 3] {
            let mut all: Vec<_> = self.known.waiting.iter().cloned().collect();
            all.sort_unstable();
            self.send(Errand::Waits { core: on.machine().unwrap_or_default(), all });
        }
    }

    /// A turn is over. What it says last is read first, since that is what the notice says.
    pub fn ended(&mut self, on: On, link: &Link, turn: &Turn) {
        if self.desk.is_none() || !is_news(on.store, turn) {
            return;
        }
        let (thread, id) = (turn.thread_id, turn.id);
        if turn.status == TurnStatus::Error {
            // Its own words are often those of a program.
            if on.wants(Kind::Errors, thread) {
                self.show(on, format!("turn-{id}"), thread, on.words.say(FAILED).into());
            }
        } else if on.wants(Kind::Finished, thread) {
            let params = GetParams { limit: Some(TAIL), ..GetParams::page(thread) };
            link.try_ask::<threads::Get>(params, move |answer| {
                let snapshot = answer.ok().and_then(|snapshot| snapshot.read().ok());
                News::Notice(Heard::Ended(thread, id, snapshot.and_then(|snapshot| last(&snapshot, id))))
            });
        }
    }

    /// The same, once its last words are known.
    pub fn said(&mut self, on: On, (thread, turn): (ThreadId, TurnId), said: Option<String>) {
        let mut asks = on.store.requests.iter().filter_map(Request::question).filter(|asked| asked.turn_id == turn);
        let covered = asks.any(|asked| on.kept.has(push::question(asked).wide()));
        let is_direct = on.store.thread(thread).is_some_and(|thread| thread.agent_session_id.is_some());
        // The person may have come meanwhile. The words of a mochi are for them, so none is no news.
        if !covered && on.wants(Kind::Finished, thread) && !(is_direct && said.is_none()) {
            self.show(on, format!("turn-{turn}"), thread, said.unwrap_or_else(|| on.words.say(DONE).into()));
        }
    }

    /// A plan is nearly used up, which is about no conversation.
    pub fn limit(&mut self, on: On, alert: &QuotaAlert) {
        if on.kept.has(Kind::Limits) {
            let left = (100.0 - alert.window.used_percent).floor().max(0.0);
            let text = match alert.period {
                Period::Weekly => WEEKLY,
                Period::FiveHour => FIVE_HOUR,
            };
            self.send(Errand::Show(Notice {
                id: format!("limit-{}-{}", alert.account_id, alert.window.id),
                title: push::limit(alert),
                body: on.words.fill(text, left),
                press: on.words.say(crate::texts::OPEN).into(),
                to: (on.seat, Shown::Settings(Page::Limits)),
                machine: on.machine(),
            }));
        }
    }

    /// How many conversations wait for the person on all of the machines, when that is no longer what it was.
    pub fn count<'a>(&mut self, stores: impl Iterator<Item = &'a Store> + Clone) -> Option<usize> {
        let version = stores.clone().map(|store| store.version).sum();
        if self.version.replace(version) == Some(version) {
            return None;
        }
        let count = stores.flat_map(|store| store.threads.iter()).filter(|thread| calls(thread)).count();
        if mem::replace(&mut self.count, count) == count {
            return None;
        }
        self.send(Errand::Count(count));
        Some(count)
    }

    fn show(&mut self, on: On, id: String, thread: ThreadId, body: String) {
        let title = on.store.thread(thread).map_or_else(|| "Boite".into(), |thread| thread.title.clone());
        // What a subagent asks is answered in the conversation it works for.
        let to = (on.seat, Shown::Thread(on.store.root(thread)));
        let press = on.words.say(OPEN_CONVERSATION).into();
        self.send(Errand::Show(Notice { id, title, body, press, to, machine: on.machine() }));
    }
}

/// Whether the end of a turn is worth a word at all. A stop is the person's own doing, and the result of a subagent is
/// for the conversation that asked.
fn is_news(store: &Store, turn: &Turn) -> bool {
    let run = &turn.execution;
    let about = store.thread(turn.thread_id);
    if about.is_some_and(|thread| thread.parent_thread_id.is_some())
        || matches!(run.operation, Some(Operation::Compact | Operation::Keepalive))
    {
        return false;
    }
    match turn.status {
        TurnStatus::Error => true,
        TurnStatus::Done => {
            let is_mochi = about.is_some_and(|thread| thread.agent_session_id.is_some());
            let at_work = |child: &&threads::Thread| {
                // The core has a mochi go over its memory once its turn is over: nothing waits for that.
                let upkeep = is_mochi && turn.finished_at.is_some_and(|end| child.created_at >= end);
                let waits = matches!(child.background_wait, Some(threads::BackgroundWait::Waiting { .. }));
                let runs = matches!(child.status, ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting);
                child.parent_thread_id == Some(turn.thread_id) && !child.archived && !upkeep && (runs || waits)
            };
            turn.quiet != Some(true)
                && run.defer_notification != Some(true)
                && !store.threads.iter().any(|child| at_work(&child))
        }
        _ => false,
    }
}

/// The last words of an agent in a turn, as one line.
fn last(snapshot: &Snapshot, turn: TurnId) -> Option<String> {
    let messages = page(&snapshot.shown.messages);
    let own = |message: &&Message| message.head.turn_id == turn && message.head.role == Role::Assistant;
    let mut said = messages
        .iter()
        .rev()
        .filter(own)
        .flat_map(|message| message.parts.iter().rev())
        .filter_map(|part| if let Part::Text(part) = part { Some(excerpt(&part.text)) } else { None });
    said.find(|said| !said.is_empty())
}
