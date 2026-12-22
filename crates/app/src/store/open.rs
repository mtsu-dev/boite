//! The conversation on screen: what was said in it, and what the core tells of it while it is.

use super::{News, page, put, readable};
use crate::team::Team;
use api::{
    MessageId, ThreadId, TurnId,
    activity::Activity,
    messages::{self, Head, MessageState, Part, Role},
    pulls::LinkedPullRequest,
    threads::{BackgroundChanged, BackgroundRecord, BackgroundTask, Command, Snapshot},
    turns::{Turn, TurnStatus},
};
use std::{
    mem::take,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

pub struct Conversation {
    pub thread: ThreadId,
    pub messages: Vec<Message>,
    /// Where the page before these ends.
    pub before: Option<MessageId>,
    pub turns: Vec<Turn>,
    /// What its agent does when a prompt begins with `/` and one of these.
    pub commands: Vec<Command>,
    /// Its agent waits for the person.
    pub(super) waits: bool,
    /// From which message on the person took back what was said. It comes back until something else is.
    pub taken: Option<MessageId>,
    /// The pull requests it is about.
    pub pulls: Vec<LinkedPullRequest>,
    /// The subagents it gave work to.
    pub team: Option<Team>,
    pub doing: Doing,
}

/// What its agent set itself to do, and what it left running in the background.
#[derive(Default)]
pub struct Doing {
    pub activity: Activity,
    pub running: Vec<BackgroundTask>,
    pub ended: Vec<BackgroundRecord>,
    /// Another number at each change.
    pub revision: u64,
}

pub struct Message {
    pub head: Head,
    pub parts: Vec<Part>,
    /// Another number at each change, never used before: what was laid out for an older one is laid out again.
    pub revision: u64,
    /// The one of the last change that was not a word more: what was done in it is read again.
    pub done: u64,
}

fn revision() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Relaxed) + 1
}

impl From<Snapshot> for Conversation {
    fn from(Snapshot { thread, shown }: Snapshot) -> Self {
        Self {
            thread: thread.id,
            messages: page(&shown.messages),
            before: shown.messages_before,
            turns: shown.turns,
            commands: shown.commands,
            waits: false,
            taken: None,
            pulls: Vec::new(),
            team: None,
            doing: Doing {
                activity: shown.activity,
                running: shown.background,
                ended: shown.background_history,
                revision: revision(),
            },
        }
    }
}

impl Conversation {
    /// Whether the agent waits for the person.
    pub fn waits(&self) -> bool {
        self.waits
    }

    /// Events of another conversation come too: some go to everybody, and the last ones of the one just left.
    pub(super) fn apply(&mut self, news: News) {
        match news {
            News::Older(thread, mut older, before) if thread == self.thread => {
                older.append(&mut self.messages);
                (self.messages, self.before) = (older, before);
            }
            News::Message(message) if message.head.thread_id == self.thread => {
                self.taken = None;
                self.touch();
                put(&mut self.messages, Message::from(*message), |message| message.head.id);
            }
            News::Delta(delta) if delta.thread_id == self.thread => {
                self.change(delta.message_id, |message| match message.parts.get_mut(delta.part_index) {
                    Some(Part::Text(part)) => {
                        part.text.push_str(&delta.text);
                        false
                    }
                    Some(Part::Thinking(part)) => {
                        part.text.push_str(&delta.text);
                        true
                    }
                    _ => false,
                });
            }
            News::Part(thread, message, index, part) if thread == self.thread => {
                self.change(message, |message| {
                    match message.parts.get_mut(index) {
                        Some(known) => *known = *part,
                        None => message.parts.push(*part),
                    }
                    true
                });
            }
            News::MessageEnded(ended) if ended.thread_id == self.thread => {
                self.change(ended.message_id, |message| {
                    message.head.state = ended.state;
                    false
                });
            }
            News::Turn(turn) if turn.thread_id == self.thread => {
                // Its messages show what is over with it, and the last one how long it took.
                let now = revision();
                let its = self.messages.iter_mut().filter(|message| message.head.turn_id == turn.id);
                its.for_each(|message| (message.revision, message.done) = (now, now));
                put(&mut self.turns, *turn, |turn| turn.id);
            }
            News::Commands(changed) if changed.thread_id == self.thread => self.commands = changed.commands,
            News::Team(thread, team) if thread == self.thread => {
                let before = self.team.take();
                self.team = Team::of(self, &team, before);
            }
            News::Worked(thread, works) if thread == self.thread => {
                self.team.iter_mut().for_each(|team| team.read(works.clone()));
            }
            News::Activity(changed) if changed.thread_id == self.thread => {
                (self.doing.activity, self.doing.revision) = (changed.activity, revision());
            }
            News::Background(changed) if changed.thread_id == self.thread => {
                let BackgroundChanged { tasks: running, history: ended, .. } = changed;
                self.doing = Doing { activity: take(&mut self.doing.activity), running, ended, revision: revision() };
            }
            News::Stepped(step) => self.team.iter_mut().for_each(|team| team.step(step)),
            News::Pulls(thread, pulls) if thread == self.thread => {
                self.pulls = pulls;
                self.touch();
            }
            _ => {}
        }
    }

    /// Changes a message, and says whether more than its words did.
    fn change(&mut self, id: MessageId, change: impl FnOnce(&mut Message) -> bool) {
        // The one that changes is nearly always the last.
        if let Some(message) = self.messages.iter_mut().rfind(|message| message.head.id == id) {
            let done = change(message);
            message.revision = revision();
            if done {
                message.done = message.revision;
            }
        }
    }

    /// Lays its last message out again: that one shows what came of the turn.
    fn touch(&mut self) {
        self.messages.last_mut().into_iter().for_each(|message| message.revision = revision());
    }

    pub fn part(&self, message: MessageId, part: usize) -> Option<&Part> {
        self.messages.iter().find(|known| known.head.id == message)?.parts.get(part)
    }

    /// What the person said to begin a turn.
    pub fn prompt(&self, turn: TurnId) -> Option<MessageId> {
        let said = |message: &&Message| message.head.turn_id == turn && message.head.role == Role::User;
        self.messages.iter().find(said).map(|message| message.head.id)
    }

    /// The last thing its agent said.
    pub fn answer(&self) -> Option<String> {
        let said = |message: &Message| {
            let words = message
                .parts
                .iter()
                .filter_map(|part| if let Part::Text(text) = part { Some(&*text.text) } else { None });
            let words = words.collect::<Vec<_>>().join("\n");
            (message.head.role == Role::Assistant && !words.trim().is_empty()).then_some(words)
        };
        self.messages.iter().rev().find_map(said)
    }

    pub fn running(&self) -> Option<&Turn> {
        self.turns.iter().find(|turn| turn.status == TurnStatus::Running)
    }
}

impl From<messages::Message> for Message {
    fn from(message: messages::Message) -> Self {
        let revision = revision();
        Self { head: message.head, parts: readable(&message.parts), revision, done: revision }
    }
}

impl Message {
    pub fn streams(&self) -> bool {
        self.head.state == MessageState::Streaming
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use api::{Json, Time, messages::Text};

    fn message(thread: ThreadId, state: MessageState, text: &str) -> messages::Message {
        let turn_id = TurnId::new();
        let head = Head {
            id: MessageId::new(),
            thread_id: thread,
            turn_id,
            role: Role::Assistant,
            state,
            created_at: Time(0),
        };
        messages::Message { head, parts: vec![Json::new(&Part::from(text.to_string()))] }
    }

    fn open(messages: Vec<Message>) -> (ThreadId, Store) {
        let thread = ThreadId::new();
        let open = Conversation {
            thread,
            messages,
            before: None,
            turns: Vec::new(),
            commands: Vec::new(),
            waits: false,
            taken: None,
            pulls: Vec::new(),
            team: None,
            doing: Doing::default(),
        };
        (thread, Store { open: Some(open), ..Store::default() })
    }

    fn said(store: &Store, message: usize) -> Vec<&str> {
        let parts = &store.open.as_ref().unwrap().messages[message].parts;
        parts.iter().map(|part| if let Part::Text(Text { text, .. }) = part { &**text } else { "" }).collect()
    }

    #[test]
    fn an_answer_grows_where_it_belongs() {
        let (thread, mut store) = open(Vec::new());
        let coming = message(thread, MessageState::Streaming, "One");
        let id = coming.head.id;
        store.apply(News::Message(Box::new(coming)));
        let before = store.open.as_ref().unwrap().messages[0].revision;
        store.apply(News::Delta(messages::Delta {
            thread_id: thread,
            message_id: id,
            part_index: 0,
            text: " two".into(),
        }));
        store.apply(News::Part(thread, id, 1, Box::new("Three".to_string().into())));
        // What another conversation says goes nowhere.
        let elsewhere =
            messages::Delta { thread_id: ThreadId::new(), message_id: id, part_index: 0, text: "no".into() };
        store.apply(News::Delta(elsewhere));
        assert_eq!(said(&store, 0), ["One two", "Three"]);
        assert!(store.open.as_ref().unwrap().messages[0].revision > before, "it is laid out again");
        assert!(store.open.as_ref().unwrap().messages[0].streams());
    }

    #[test]
    fn older_messages_go_before_the_known_ones() {
        let (thread, mut store) = open(Vec::new());
        store.apply(News::Message(Box::new(message(thread, MessageState::Complete, "new"))));
        store.apply(News::Older(thread, vec![message(thread, MessageState::Complete, "old").into()], None));
        assert_eq!((said(&store, 0), said(&store, 1)), (vec!["old"], vec!["new"]));
    }

    #[test]
    fn a_snapshot_of_the_core_is_read() {
        let message = message(ThreadId::new(), MessageState::Complete, "Hi");
        let text = serde_json::to_string(&message).unwrap();
        let read: messages::Message = serde_json::from_str(&text).unwrap();
        assert_eq!((read.head.id, read.parts.len()), (message.head.id, 1));
    }
}
