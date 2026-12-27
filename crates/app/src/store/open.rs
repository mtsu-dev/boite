//! The conversation on screen: what was said in it, and what the core tells of it while it is.

use super::{Said, changes::put, page, readable};
use crate::{
    shown::{Frame, Held, Which},
    team::Team,
    toasts::files::Moved,
};
use api::{
    MessageId, ThreadId, TurnId,
    activity::{Activity, ActivityKind, Course, Suggestion},
    messages::{self, Head, MessageState, Part, Role},
    pulls::LinkedPullRequest,
    threads::{BackgroundRecord, BackgroundTask, Command, Snapshot},
    trace::{MemoryEvent, MemoryNews},
    turns::{Turn, TurnStatus},
};
use std::{
    collections::HashMap,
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
    /// What became of its files, when it was just read because of that.
    pub moved: Option<Moved>,
    /// What its agent thinks the person says next.
    pub suggestion: Option<Suggestion>,
    /// The pull requests it is about.
    pub pulls: Vec<LinkedPullRequest>,
    /// The subagents it gave work to.
    pub team: Option<Team>,
    /// They are paused: none begins until a person lets them go on.
    pub paused: bool,
    /// It writes to no other conversation, and hears none, until a person lets it.
    pub cut: bool,
    pub doing: Doing,
    /// What was stopped last for want of memory.
    pub stopped: Option<MemoryEvent>,
    /// Those of its files that a person asked for.
    pub files: HashMap<Which, Held>,
    /// The pages that its agent published, as they stand in its answers.
    pub frames: HashMap<Which, Frame>,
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

impl Doing {
    pub fn course(&self, kind: ActivityKind) -> Option<&Course> {
        match kind {
            ActivityKind::Goal => self.activity.goal.as_ref().map(|goal| &goal.course),
            ActivityKind::Loop => self.activity.r#loop.as_ref().map(|again| &again.course),
        }
    }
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
            moved: None,
            suggestion: shown.suggestion,
            pulls: Vec::new(),
            team: None,
            paused: false,
            cut: false,
            doing: Doing {
                activity: shown.activity,
                running: shown.background,
                ended: shown.background_history,
                revision: revision(),
            },
            stopped: shown.memory_events.into_iter().rfind(killed),
            files: HashMap::new(),
            frames: HashMap::new(),
        }
    }
}

fn killed(event: &MemoryEvent) -> bool {
    matches!(event.what, MemoryNews::Killed { .. })
}

impl Conversation {
    #[cfg(test)]
    pub fn holding(thread: ThreadId, messages: Vec<Message>, turns: Vec<Turn>) -> Self {
        Self {
            thread,
            messages,
            before: None,
            turns,
            commands: Vec::new(),
            waits: false,
            taken: None,
            moved: None,
            suggestion: None,
            pulls: Vec::new(),
            team: None,
            paused: false,
            cut: false,
            doing: Doing::default(),
            stopped: None,
            files: HashMap::new(),
            frames: HashMap::new(),
        }
    }

    /// Whether the agent waits for the person.
    pub fn waits(&self) -> bool {
        self.waits
    }

    pub(super) fn hear(&mut self, said: Said) {
        match said {
            Said::Older(mut older, before) => {
                older.append(&mut self.messages);
                (self.messages, self.before) = (older, before);
            }
            Said::Message(message) => {
                self.taken = None;
                self.touch();
                put(&mut self.messages, Message::from(*message), |message| message.head.id);
            }
            Said::Delta(delta) => {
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
            Said::Part(message, index, part) => {
                self.change(message, |message| {
                    match message.parts.get_mut(index) {
                        Some(known) => *known = *part,
                        None => message.parts.push(*part),
                    }
                    true
                });
            }
            Said::Ended(ended) => {
                self.change(ended.message_id, |message| {
                    message.head.state = ended.state;
                    false
                });
            }
            Said::Turn(turn) => {
                // Its messages show what is over with it, and the last one how long it took.
                let now = revision();
                let its = self.messages.iter_mut().filter(|message| message.head.turn_id == turn.id);
                its.for_each(|message| (message.revision, message.done) = (now, now));
                put(&mut self.turns, *turn, |turn| turn.id);
            }
            Said::Switched(now) => {
                if let Some(turn) = self.turns.iter_mut().find(|turn| turn.id == now.turn_id) {
                    turn.switched = now.switched;
                    turn.execution.effort = now.effort.unwrap_or(turn.execution.effort.take());
                    let turn = turn.clone();
                    self.hear(Said::Turn(Box::new(turn)));
                }
            }
            Said::Commands(changed) => self.commands = changed.commands,
            Said::Activity(changed) => {
                (self.doing.activity, self.doing.revision) = (changed.activity, revision());
            }
            Said::Suggested(suggestion) => self.suggestion = suggestion,
            Said::Background(changed) => {
                (self.doing.running, self.doing.ended) = (changed.tasks, changed.history);
                self.doing.revision = revision();
            }
            Said::Memory(event) => self.stopped = Some(*event).filter(killed).or(self.stopped.take()),
            Said::Pulls(pulls) => {
                self.pulls = pulls;
                self.touch();
            }
            Said::Team(team) => {
                let config = &team.config;
                self.paused = team.root_thread_id == self.thread && config.enabled && config.paused;
                let before = self.team.take();
                self.team = Team::of(self, &team, before);
            }
            Said::Cut(cut) => self.cut = cut,
            Said::File(which, held) => {
                match held {
                    Some(held) => drop(self.files.insert(which, held)),
                    None => drop(self.files.remove(&which)),
                }
                self.again(which.0);
            }
            Said::Frame(which, frame) => {
                self.frames.insert(which, frame);
                self.again(which.0);
            }
            Said::Worked(works) => {
                if let Some(team) = &mut self.team {
                    team.read(works);
                }
            }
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

    /// Lays a turn out again. What one of its messages holds may stand in another.
    fn again(&mut self, id: MessageId) {
        let turn = self.messages.iter().find(|message| message.head.id == id).map(|message| message.head.turn_id);
        let its = self.messages.iter_mut().filter(|message| Some(message.head.turn_id) == turn);
        its.for_each(|message| message.revision = revision());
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

    /// The place of a message among those that are known.
    pub fn item(&self, id: MessageId) -> Option<usize> {
        self.messages.iter().position(|message| message.head.id == id)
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
        let open = Conversation::holding(thread, messages, Vec::new());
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
        store.said(thread, Said::Message(Box::new(coming)));
        let before = store.open.as_ref().unwrap().messages[0].revision;
        store.said(
            thread,
            Said::Delta(messages::Delta { thread_id: thread, message_id: id, part_index: 0, text: " two".into() }),
        );
        store.said(thread, Said::Part(id, 1, Box::new("Three".to_string().into())));
        // What another conversation says goes nowhere.
        let elsewhere = ThreadId::new();
        let delta = messages::Delta { thread_id: elsewhere, message_id: id, part_index: 0, text: "no".into() };
        store.said(elsewhere, Said::Delta(delta));
        assert_eq!(said(&store, 0), ["One two", "Three"]);
        assert!(store.open.as_ref().unwrap().messages[0].revision > before, "it is laid out again");
        assert!(store.open.as_ref().unwrap().messages[0].streams());
    }

    #[test]
    fn older_messages_go_before_the_known_ones() {
        let (thread, mut store) = open(Vec::new());
        store.said(thread, Said::Message(Box::new(message(thread, MessageState::Complete, "new"))));
        store.said(thread, Said::Older(vec![message(thread, MessageState::Complete, "old").into()], None));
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
