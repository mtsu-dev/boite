//! What waits on the person.

use super::{Change, Store};
use api::{
    QuestionId, RequestId, ThreadId, Time,
    messages::Part,
    permissions::Permission,
    questions::Question,
    threads::{Thread, ThreadStatus},
    windows::{Ask, PATIENCE},
};

/// What an agent waits for a person to answer.
#[derive(Clone, Debug)]
pub enum Request {
    Permission(Permission),
    Question(Box<Question>),
    /// To look at a window, in this conversation.
    Window(ThreadId, Box<Ask>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    Permission(RequestId),
    Question(QuestionId),
    Window(RequestId),
}

impl Request {
    pub fn which(&self) -> Which {
        match self {
            Self::Permission(asked) => Which::Permission(asked.id),
            Self::Question(asked) => Which::Question(asked.id),
            Self::Window(_, asked) => Which::Window(asked.request_id),
        }
    }

    pub fn thread(&self) -> ThreadId {
        match self {
            Self::Permission(asked) => asked.thread_id,
            Self::Question(asked) => asked.thread_id,
            Self::Window(thread, _) => *thread,
        }
    }

    pub fn question(&self) -> Option<&Question> {
        match self {
            Self::Permission(_) | Self::Window(..) => None,
            Self::Question(asked) => Some(asked),
        }
    }

    pub fn since(&self) -> Time {
        match self {
            Self::Permission(asked) => asked.created_at,
            Self::Question(asked) => asked.created_at,
            Self::Window(_, asked) => Time(asked.expires_at.0 - PATIENCE.as_millis() as i64),
        }
    }

    /// Whether its agent does nothing until it is answered.
    pub fn holds(&self) -> bool {
        self.question().is_none_or(|asked| asked.r#async != Some(true))
    }

    const fn is_window(&self) -> bool {
        matches!(self, Self::Window(..))
    }
}

impl Store {
    /// What waits in a conversation or for one of its subagents, the first that was asked.
    pub fn request(&self, thread: ThreadId) -> Option<&Request> {
        self.requests.iter().rfind(|asked| self.is_under(asked.thread(), thread))
    }

    /// The questions that wait in a conversation or for one of its subagents: its own first, those that hold their agent
    /// before those that do not, then the first that was asked.
    pub fn questions(&self, thread: ThreadId) -> Vec<&Request> {
        let waits = |asked: &&Request| asked.question().is_some() && self.is_under(asked.thread(), thread);
        let mut all: Vec<_> = self.requests.iter().filter(waits).collect();
        all.sort_by_key(|asked| (asked.thread() != thread, !asked.holds(), asked.since().0));
        all
    }

    /// Whether a conversation asks something else than it did. The core says what only to a window that has it open.
    pub fn asks_anew(&self, change: &Change) -> bool {
        let Change::Thread(now) = change else { return false };
        let asks = |thread: &Thread| (thread.status == ThreadStatus::Waiting, thread.open_questions);
        asks(now) != self.threads.get(now.id).map_or((false, 0), asks)
    }

    /// Reads in the conversation on screen which windows its agent waits to look at: only its messages say so. Says
    /// whether that is another number of them.
    pub(super) fn looks(&mut self) -> bool {
        let Some(open) = &self.open else { return false };
        let (thread, before) = (open.thread, self.requests.len());
        let parts = open.messages.iter().flat_map(|message| &message.parts);
        let asked = parts.filter_map(|part| match part {
            Part::WindowConsent(ask) if ask.answer.is_none() => Some(Request::Window(thread, Box::new(ask.clone()))),
            _ => None,
        });
        let asked: Vec<_> = asked.collect();
        self.looked(thread);
        self.requests.extend(asked);
        self.requests.len() != before
    }

    /// No window waits to be looked at for this conversation any more.
    pub(super) fn looked(&mut self, thread: ThreadId) {
        self.requests.retain(|asked| !(asked.is_window() && asked.thread() == thread));
    }
}
