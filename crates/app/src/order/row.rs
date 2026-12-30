//! A conversation as the list shows it.

use super::{Awaited, State, asleep_until, state, waits};
use crate::{
    app::{Seat, View},
    store::Store,
};
use api::{MochiId, ThreadId, Time, threads::Thread};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub thread: ThreadId,
    pub state: State,
    /// Something came since the person last looked.
    pub unread: bool,
    /// Since when, for what counts its time.
    pub since: Option<Time>,
    /// How many of its subagents did not end, and how many of those wait for the person.
    pub crew: usize,
    pub asking: usize,
    /// The machine it is on.
    pub seat: Seat,
    /// It stands beside those of other machines, without its project.
    pub mixed: bool,
    /// It says its project: it stands among those of several.
    pub placed: bool,
    /// The mochi that has it in hand.
    pub mochi: Option<MochiId>,
    /// It comes back later, and says when.
    pub asleep: bool,
    /// The mochi that it is under, as one that has it in hand. It is in its project as well.
    pub desk: Option<(Seat, MochiId)>,
    /// Its agent put it in Done before the person read it.
    pub filed: bool,
}

impl Row {
    /// How a conversation stands, with what its subagents make of it.
    pub fn of(thread: &Thread, crew: &[Self]) -> Self {
        let at_work: Vec<_> = crew.iter().filter(|row| row.state.is_busy()).collect();
        // One that asks may have no row here: a subagent of a subagent, or one on another machine.
        let has_row = |id| crew.iter().any(|row| row.thread == id);
        let apart = thread.subagent_questions.iter().filter(|asked| !has_row(asked.thread_id)).count();
        let asking = crew.iter().filter(|row| row.state == State::Waits).count() + apart;
        let (state, since) = match state(thread) {
            _ if thread.archived => (State::Rests, None),
            (state, _) if asking > 0 && state != State::Failed => (State::Waits, None),
            (State::Awaits(_) | State::Stopped | State::New | State::Rests, _) if !at_work.is_empty() => {
                (State::Awaits(Awaited::Crew), at_work.iter().filter_map(|row| row.since).min())
            }
            own => own,
        };
        Self {
            thread: thread.id,
            state,
            unread: thread.unread,
            since,
            crew: crew.iter().filter(|row| row.state.goes_on()).count() + apart,
            asking,
            seat: Seat::default(),
            mixed: false,
            placed: false,
            mochi: None,
            asleep: asleep_until(thread, Time::now()).is_some(),
            desk: None,
            filed: thread.agent_done_at.is_some(),
        }
    }

    /// The same for a conversation alone, outside of the list.
    pub fn one(store: &Store, thread: &Thread) -> Self {
        let own = store.threads.iter().filter(|other| other.parent_thread_id == Some(thread.id) && !other.archived);
        Self::of(thread, &own.map(|other| Self::of(other, &[])).collect::<Vec<_>>())
    }

    /// Whether it waits for the person.
    pub fn needs(&self) -> bool {
        waits(self.state, self.unread)
    }

    /// Whether it is news, which goes once it is read: a failure, or what its agent put in Done. That one ended its turn
    /// is none, its row says it.
    pub fn is_news(&self) -> bool {
        self.unread && (self.state == State::Failed || self.state == State::New && self.filed)
    }

    /// Whether it says more than its name and how it stands, on a second line.
    pub fn is_tall(&self, view: &View) -> bool {
        let pull = || view.machines.store(self.seat).is_some_and(|store| store.pull(self.thread).is_some());
        self.mochi.is_some() || self.placed || self.asleep || self.tells(view) || pull()
    }

    /// Whether it says which machine it is on: no card does it for it.
    pub fn tells(&self, view: &View) -> bool {
        self.mixed && view.machines.tells(self.seat)
    }
}
