//! The conversation on screen: what was said in it, and what the core tells of it while it is.

use super::{Said, Threads, changes::put, page, readable};
use crate::{
    pictures::{Came, Picture},
    shown::{Frame, Held, Which},
    team::Team,
    toasts::files::Moved,
};
use api::{
    MessageId, RunId, ThreadId, TurnId,
    activity::{Activity, ActivityKind, Course, CourseStatus, Suggestion},
    messages::{self, Head, MessageState, Part, Prompt, Role},
    pulls::LinkedPullRequest,
    team::{Child, Native},
    threads::{BackgroundRecord, BackgroundTask, Command, Snapshot, Thread},
    trace::{MemoryEvent, MemoryNews},
    turns::{Turn, TurnStatus, unmarked},
    workflows::Run,
};
use egui::{ColorImage, Vec2};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

pub struct Conversation {
    pub thread: ThreadId,
    pub messages: Vec<Message>,
    /// It is as this device kept it, or as it was before the line was cut: the machine has yet to say what it is now.
    pub stood: bool,
    /// Where the page before these ends.
    pub before: Option<MessageId>,
    /// The start of each prompt of all of it, once that was read: these may be only the last ones.
    pub prompts: Option<Vec<Prompt>>,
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
    /// The subagents it gave work to, and the steps of its workflows.
    pub team: Option<Team>,
    /// What the core said of them, last.
    pub told: Vec<(Thread, Child)>,
    /// Those that its provider runs by itself.
    pub natives: Vec<Native>,
    /// Its workflows, the first one first, and another number at each change of them.
    pub runs: Vec<Run>,
    pub flows: u64,
    /// The conversation of each of their steps, with the workflow it is of.
    pub steps: HashMap<ThreadId, RunId>,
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
    /// The size of each picture of shapes, which only what draws it knows. It has none when it was given up.
    pub shapes: HashMap<Which, Option<Vec2>>,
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
    /// The same, but for the words of a thought too: where the parts stand is read again.
    pub made: u64,
}

/// What a change did to a message.
enum Did {
    /// Its words are others.
    Said,
    /// A thought that was there already goes on.
    Thought,
    Made,
}

/// The messages before those that are known, with their turns, and before which there is more.
pub struct Older {
    pub messages: Vec<Message>,
    pub turns: Vec<Turn>,
    pub before: Option<MessageId>,
}

/// Another number each time, never used before.
pub fn revision() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Relaxed) + 1
}

impl From<Snapshot> for Conversation {
    fn from(Snapshot { thread, shown }: Snapshot) -> Self {
        Self {
            thread: thread.id,
            messages: page(&shown.messages),
            stood: false,
            before: shown.messages_before,
            prompts: None,
            turns: shown.turns,
            commands: shown.commands,
            waits: false,
            taken: None,
            moved: None,
            suggestion: shown.suggestion,
            pulls: Vec::new(),
            team: None,
            told: Vec::new(),
            natives: Vec::new(),
            runs: Vec::new(),
            flows: 0,
            steps: HashMap::new(),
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
            shapes: HashMap::new(),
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
            stood: false,
            before: None,
            prompts: None,
            turns,
            commands: Vec::new(),
            waits: false,
            taken: None,
            moved: None,
            suggestion: None,
            pulls: Vec::new(),
            team: None,
            told: Vec::new(),
            natives: Vec::new(),
            runs: Vec::new(),
            flows: 0,
            steps: HashMap::new(),
            paused: false,
            cut: false,
            doing: Doing::default(),
            stopped: None,
            files: HashMap::new(),
            frames: HashMap::new(),
            shapes: HashMap::new(),
        }
    }

    /// Whether the agent waits for the person.
    pub fn waits(&self) -> bool {
        self.waits
    }

    pub(super) fn hear(&mut self, said: Said) {
        match said {
            Said::Older(mut older) => {
                older.messages.append(&mut self.messages);
                // A turn cut by the page is known already, and better.
                older.turns.retain(|turn| self.turns.iter().all(|known| known.id != turn.id));
                older.turns.append(&mut self.turns);
                (self.messages, self.turns, self.before) = (older.messages, older.turns, older.before);
            }
            Said::Prompts(prompts) => self.prompts = prompts.or(self.prompts.take()).or(Some(Vec::new())),
            Said::Message(message) => {
                self.taken = None;
                self.touch();
                put(&mut self.messages, Message::from(*message), |message| message.head.id);
            }
            Said::Delta(delta) => {
                self.change(delta.message_id, |message| match message.parts.get_mut(delta.part_index) {
                    Some(Part::Text(part)) => {
                        part.text.push_str(&delta.text);
                        Did::Said
                    }
                    Some(Part::Thinking(part)) => {
                        // Its first words have it show.
                        let shows = !part.text.trim().is_empty();
                        part.text.push_str(&delta.text);
                        if shows { Did::Thought } else { Did::Made }
                    }
                    _ => Did::Said,
                });
            }
            Said::Part(message, index, part) => {
                self.change(message, |message| {
                    match message.parts.get_mut(index) {
                        Some(known) => *known = *part,
                        None => message.parts.push(*part),
                    }
                    Did::Made
                });
            }
            Said::Ended(ended) => {
                self.change(ended.message_id, |message| {
                    message.head.state = ended.state;
                    Did::Said
                });
            }
            Said::Turn(turn) => {
                // Its messages show what is over with it, and the last one how long it took.
                let now = revision();
                let its = self.messages.iter_mut().filter(|message| message.head.turn_id == turn.id);
                its.for_each(|message| (message.revision, message.done, message.made) = (now, now, now));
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
                // Of a subagent, it is the team that it is in: those of its provider are not its own.
                let is_own = team.root_thread_id == self.thread;
                self.natives = if is_own { team.native_agents } else { Vec::new() };
                self.told =
                    team.agents.into_iter().filter_map(|child| Some((child.thread.read().ok()?, child))).collect();
            }
            Said::Runs(mut runs) => {
                runs.retain(|run| run.root_thread_id == self.thread);
                runs.sort_by_key(|run| run.created_at.0);
                let steps = runs.iter().flat_map(|run| run.nodes.iter().map(move |node| (run.id, node)));
                let steps = steps.flat_map(|(run, node)| {
                    let before = node.previous.iter().flatten().chain(&node.instances);
                    before.filter_map(move |one| Some((one.thread_id?, run)))
                });
                self.steps = steps.collect();
                (self.runs, self.flows) = (runs, revision());
            }
            Said::Cut(cut) => self.cut = cut,
            Said::File(which, held) => {
                match held {
                    Some(held) => drop(self.files.insert(which, held)),
                    None => drop(self.files.remove(&which)),
                }
                self.again(which.0);
            }
            Said::Film(which) => self.again(which.0),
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

    /// Has those who work for it as the list of conversations has them.
    pub fn follow(&mut self, threads: &Threads) {
        let before = self.team.take();
        self.team = Team::of(self, threads.iter(), before);
    }

    /// Changes a message, and follows what that did to it.
    fn change(&mut self, id: MessageId, change: impl FnOnce(&mut Message) -> Did) {
        // The one that changes is nearly always the last.
        if let Some(message) = self.messages.iter_mut().rfind(|message| message.head.id == id) {
            let did = change(message);
            message.revision = revision();
            if !matches!(did, Did::Said) {
                message.done = message.revision;
            }
            if matches!(did, Did::Made) {
                message.made = message.revision;
            }
        }
    }

    /// Lays one of shapes out as large as it is, or as another file when it cannot be drawn.
    pub fn drew(&mut self, picture: Picture, came: &Came) {
        let which = (picture.message, picture.part);
        let size = came.image.as_ref().map(ColorImage::source_size);
        if came.shapes.is_some() && picture.document.is_none() && self.shapes.insert(which, size) != Some(size) {
            self.again(which.0);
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

    /// All that its agent said in the last turn where it said something. What a mochi writes for the core is not in it.
    pub fn answer(&self, is_of_mochi: bool) -> Option<String> {
        let said = |message: &Message| {
            let words = message.parts.iter().filter_map(|part| match part {
                Part::Text(text) if is_of_mochi => Some(unmarked(&text.text).trim().to_string()),
                Part::Text(text) => Some(text.text.trim().to_string()),
                _ => None,
            });
            words.filter(|words| !words.is_empty()).collect::<Vec<_>>()
        };
        let answers = self.messages.iter().filter(|message| message.head.role == Role::Assistant);
        let turn = answers.clone().rfind(|message| !said(message).is_empty())?.head.turn_id;
        let all = answers.filter(|message| message.head.turn_id == turn).flat_map(said);
        Some(all.collect::<Vec<_>>().join("\n\n"))
    }

    /// The place of a message among those that are known.
    pub fn item(&self, id: MessageId) -> Option<usize> {
        self.messages.iter().position(|message| message.head.id == id)
    }

    pub fn running(&self) -> Option<&Turn> {
        self.turns.iter().find(|turn| turn.status == TurnStatus::Running)
    }

    /// Whether there is something to stop: a turn, or a goal or a loop between two of them.
    pub fn is_going(&self) -> bool {
        let is_on = |kind| self.doing.course(kind).is_some_and(|course| course.status == CourseStatus::Active);
        self.running().is_some() || is_on(ActivityKind::Goal) || is_on(ActivityKind::Loop)
    }
}

impl From<messages::Message> for Message {
    fn from(message: messages::Message) -> Self {
        let revision = revision();
        Self { head: message.head, parts: readable(&message.parts), revision, done: revision, made: revision }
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
    use api::{AccountId, Json, Time, messages::Text};
    use serde_json::json;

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

    /// As when the connection was cut: only what draws one says how large it is, and that is done.
    #[test]
    fn shapes_keep_their_size_when_their_conversation_is_read_again() {
        let (thread, mut store) = open(Vec::new());
        let [drawn, given_up, elsewhere] = [0, 1, 2].map(|part| (MessageId::new(), part));
        let size = Some(Vec2::splat(9.0));
        store.open.as_mut().unwrap().shapes = HashMap::from([(drawn, size), (given_up, None)]);
        store.open(Conversation::holding(thread, Vec::new(), Vec::new()));
        assert_eq!(store.open.as_ref().unwrap().shapes, HashMap::from([(drawn, size)]), "the other is tried again");
        let mut another = Conversation::holding(ThreadId::new(), Vec::new(), Vec::new());
        another.shapes.insert(elsewhere, None);
        store.open(another);
        assert_eq!(store.open.unwrap().shapes, HashMap::from([(elsewhere, None)]));
    }

    /// What a conversation shows is read again as a whole when a part begins to show, not at each word of it.
    #[test]
    fn a_thought_shows_from_its_first_words_on() {
        let (thread, mut store) = open(Vec::new());
        let thought = json!({ "type": "thinking", "text": "" });
        let mut coming = message(thread, MessageState::Streaming, "One");
        coming.parts = vec![serde_json::from_value(thought).unwrap()];
        let id = coming.head.id;
        store.said(thread, Said::Message(Box::new(coming)));
        let mut hears = |text: &str| {
            let text = text.to_string();
            store.said(thread, Said::Delta(messages::Delta { thread_id: thread, message_id: id, part_index: 0, text }));
            let message = &store.open.as_ref().unwrap().messages[0];
            (message.made, message.done)
        };
        let nothing = hears(" ");
        let first = hears("I look");
        assert!(first.0 > nothing.0, "its first words");
        let more = hears(" at it");
        assert_eq!(more.0, first.0);
        assert!(more.1 > first.1, "its own words are laid out again");
    }

    #[test]
    fn older_messages_go_before_the_known_ones() {
        let (thread, mut store) = open(Vec::new());
        store.said(thread, Said::Message(Box::new(message(thread, MessageState::Complete, "new"))));
        let messages = vec![message(thread, MessageState::Complete, "old").into()];
        store.said(thread, Said::Older(Older { messages, turns: Vec::new(), before: None }));
        assert_eq!((said(&store, 0), said(&store, 1)), (vec!["old"], vec!["new"]));
    }

    #[test]
    fn older_turns_come_too_and_never_in_place_of_a_known_one() {
        let turn = |id: TurnId, status: &str| -> Turn {
            let execution = json!({ "providerId": "echo", "accountId": AccountId::new(), "model": null, "effort": null,
                "speed": null, "permissionMode": "default", "sessionId": null, "sessionGeneration": 0,
                "selectionVersion": 0, "operation": null });
            let turn = json!({ "id": id, "threadId": ThreadId::new(), "status": status, "queuedAt": 0, "startedAt": 0,
                "finishedAt": null, "usage": null, "error": null, "execution": execution });
            serde_json::from_value(turn).unwrap()
        };
        let (thread, mut store) = open(Vec::new());
        let (old, cut) = (TurnId::new(), TurnId::new());
        store.open.as_mut().unwrap().turns = vec![turn(cut, "done")];
        let turns = vec![turn(old, "done"), turn(cut, "running")];
        store.said(thread, Said::Older(Older { messages: Vec::new(), turns, before: None }));
        let known: Vec<_> = store.open.as_ref().unwrap().turns.iter().map(|turn| (turn.id, turn.status)).collect();
        assert_eq!(known, [(old, TurnStatus::Done), (cut, TurnStatus::Done)]);
    }

    #[test]
    fn a_snapshot_of_the_core_is_read() {
        let message = message(ThreadId::new(), MessageState::Complete, "Hi");
        let text = serde_json::to_string(&message).unwrap();
        let read: messages::Message = serde_json::from_str(&text).unwrap();
        assert_eq!((read.head.id, read.parts.len()), (message.head.id, 1));
    }
}
