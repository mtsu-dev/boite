//! What the window knows of the core: a copy that each piece of news changes, and nothing else does.

use crate::{app::Shown, pictures::Picture, team::Team};
use api::{
    Event, Json, MessageId, Problem, ProjectId, QuestionId, RequestId, ThreadId, Time, TurnId,
    accounts::{self, Account},
    branches::{Restored, Truncated},
    git::{GitChange, GitDiff},
    messages::{self, Head, MessageState, Part, Role},
    permissions::{self, Permission},
    projects::{self, Project},
    providers::Provider,
    pulls::{self, LinkedPullRequest},
    questions::{self, Question},
    steps::{Stepped, Work},
    team,
    threads::{self, Opened, Snapshot, Thread, ThreadStatus},
    turns::{self, Turn, TurnStatus},
};
use client::Told;
use serde::de::DeserializeOwned;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Something the core said.
pub enum News {
    Connected,
    Lost,
    Projects(Vec<Project>),
    Project(Project),
    ProjectGone(ProjectId),
    Accounts(Vec<Account>),
    Account(Account),
    Providers(Vec<Provider>),
    Threads(Vec<Thread>),
    Thread(Box<Thread>),
    ThreadGone(ThreadId),
    Progress(threads::ProgressChanged),
    /// The conversation this window created for the prompt of a draft.
    Created(Box<Thread>, String),
    Opened(Box<Conversation>),
    Older(ThreadId, Vec<Message>, Option<MessageId>),
    Message(Box<messages::Message>),
    Delta(messages::Delta),
    Part(ThreadId, MessageId, usize, Box<Part>),
    /// Someone took back what was said, or gave it back, maybe from another device.
    Turned(ThreadId),
    MessageEnded(messages::Completed),
    Turn(Box<Turn>),
    Asked(Box<Question>),
    Answered(QuestionId),
    Requested(Permission),
    Resolved(RequestId),
    /// The person took back a prompt, which is written again, and all that followed it.
    TakenBack(Box<Conversation>, String),
    /// The same, for a prompt that is sent again as it was.
    Again(Box<Conversation>, String),
    Forked(Box<Thread>),
    Pulls(ThreadId, Vec<LinkedPullRequest>),
    /// The team of a conversation changed: who is in it, then what each of them did.
    Stirred(ThreadId),
    Team(ThreadId, Box<team::Team>),
    Worked(ThreadId, Vec<Work>),
    Stepped(Stepped),
    /// The files the agent changed, and one of them.
    Changed(ThreadId, Vec<GitChange>),
    Diff(ThreadId, Box<GitDiff>),
    /// A picture, or nothing when there is none to show.
    Picture(Picture, Option<egui::ColorImage>),
    /// A prompt the core did not take: it goes back where it was typed.
    NotSent(Shown, String, String),
    Refused(String),
    /// An answer that says nothing the events do not.
    Done,
}

#[derive(Default)]
pub struct Store {
    pub connected: bool,
    pub projects: Vec<Project>,
    pub accounts: Vec<Account>,
    pub providers: Vec<Provider>,
    /// The most recent first.
    pub threads: Vec<Thread>,
    /// The conversation on screen.
    pub open: Option<Conversation>,
    /// What went wrong last, until it is dismissed.
    pub problem: Option<String>,
}

pub struct Conversation {
    pub thread: ThreadId,
    pub messages: Vec<Message>,
    /// Where the page before these ends.
    pub before: Option<MessageId>,
    pub turns: Vec<Turn>,
    pub permissions: Vec<Permission>,
    pub questions: Vec<Question>,
    /// From which message on the person took back what was said. It comes back until something else is.
    pub taken: Option<MessageId>,
    /// The pull requests it is about.
    pub pulls: Vec<LinkedPullRequest>,
    /// The subagents it gave work to.
    pub team: Option<Team>,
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

impl News {
    /// What an event says, or nothing when this window shows nothing of it.
    pub fn hear(told: &Told) -> Option<Self> {
        fn read<E: Event + DeserializeOwned>(told: &Told) -> Option<E> {
            told.is::<E>().then(|| told.read().ok()).flatten()
        }
        if let Some(delta) = read::<messages::Delta>(told) {
            return Some(Self::Delta(delta));
        }
        if let Some(changed) = read::<messages::PartChanged>(told) {
            let part = Box::new(changed.part.read().ok()?);
            return Some(Self::Part(changed.thread_id, changed.message_id, changed.part_index, part));
        }
        read(told)
            .map(|threads::Updated(row)| row)
            .or_else(|| read(told).map(|threads::Created(row)| row))
            .and_then(|row| Some(Self::Thread(Box::new(row.read().ok()?))))
            .or_else(|| read(told).map(|gone: threads::Removed| Self::ThreadGone(gone.thread_id)))
            .or_else(|| read(told).map(Self::Progress))
            .or_else(|| read(told).map(|messages::Started(message)| Self::Message(Box::new(message))))
            .or_else(|| read(told).map(Self::MessageEnded))
            .or_else(|| read(told).map(|turns::Started(turn)| Self::Turn(turn.into())))
            .or_else(|| read(told).map(|turns::Finished(turn)| Self::Turn(turn.into())))
            .or_else(|| read(told).map(|questions::Asked(question)| Self::Asked(question.into())))
            .or_else(|| read(told).map(|answered: questions::Answered| Self::Answered(answered.question_id)))
            .or_else(|| read(told).map(|permissions::Requested(asked)| Self::Requested(asked)))
            .or_else(|| read(told).map(|resolved: permissions::Resolved| Self::Resolved(resolved.request_id)))
            .or_else(|| read(told).map(|projects::Added(project)| Self::Project(project)))
            .or_else(|| read(told).map(|projects::Updated(project)| Self::Project(project)))
            .or_else(|| read(told).map(|gone: projects::Removed| Self::ProjectGone(gone.project_id)))
            .or_else(|| read(told).map(|accounts::Updated(account)| Self::Account(account)))
            .or_else(|| read(told).map(Self::Stepped))
            .or_else(|| read(told).map(|Truncated(at)| Self::Turned(at.thread_id)))
            .or_else(|| read(told).map(|Restored(at)| Self::Turned(at.thread_id)))
            .or_else(|| read(told).map(|changed: team::Changed| Self::Stirred(changed.thread_id)))
            .or_else(|| read(told).map(|links: pulls::LinksChanged| Self::Pulls(links.thread_id, links.pull_requests)))
    }

    /// The same for an answer that is a record, which this build may be unable to read.
    pub fn read<T: DeserializeOwned>(answer: Result<Json<T>, Problem>, news: impl FnOnce(T) -> Self) -> Self {
        let record = answer.map_err(|problem| problem.message);
        match record.and_then(|record| record.read().map_err(|error| error.to_string())) {
            Ok(record) => news(record),
            Err(reason) => Self::Refused(reason),
        }
    }

    /// The answer as news, or why there is none.
    pub fn or_refused<T>(answer: Result<T, Problem>, news: impl FnOnce(T) -> Self) -> Self {
        answer.map_or_else(|problem| Self::Refused(problem.message), news)
    }
}

/// When the person last spoke in a conversation. `updated_at` moves with every event: rows would jump.
pub fn spoken(thread: &Thread) -> Time {
    thread.last_user_message_at.unwrap_or(thread.created_at)
}

/// The records of a list this build can read.
pub fn readable<T: DeserializeOwned>(list: &[Json<T>]) -> Vec<T> {
    list.iter().filter_map(|item| item.read().ok()).collect()
}

/// The messages of a page.
pub fn page(messages: &[Json<messages::Message>]) -> Vec<Message> {
    readable(messages).into_iter().map(Message::from).collect()
}

impl Store {
    pub fn apply(&mut self, news: News) {
        match news {
            News::Connected => (self.connected, self.problem) = (true, None),
            News::Lost => self.connected = false,
            News::Projects(projects) => self.projects = projects,
            News::Project(project) => put(&mut self.projects, project, |project| project.id),
            News::ProjectGone(id) => self.projects.retain(|project| project.id != id),
            News::Accounts(accounts) => self.accounts = accounts,
            News::Account(account) => put(&mut self.accounts, account, |account| account.id),
            News::Providers(providers) => self.providers = providers,
            News::Threads(threads) => {
                self.threads = threads;
                self.sort();
            }
            News::Thread(thread) | News::Created(thread, _) | News::Forked(thread) => {
                put(&mut self.threads, *thread, |thread| thread.id);
                self.sort();
            }
            News::ThreadGone(id) => {
                self.threads.retain(|thread| thread.id != id);
                self.open.take_if(|open| open.thread == id);
            }
            News::Progress(changed) => {
                if let Some(thread) = self.threads.iter_mut().find(|thread| thread.id == changed.thread_id) {
                    thread.progress = Some(changed.progress);
                }
            }
            News::Opened(conversation) | News::TakenBack(conversation, _) | News::Again(conversation, _) => {
                self.open = Some(*conversation);
            }
            News::NotSent(_, _, reason) | News::Refused(reason) => self.problem = Some(reason),
            // What a panel or a picture shows is kept there.
            News::Done
            | News::Stirred(_)
            | News::Turned(_)
            | News::Changed(..)
            | News::Diff(..)
            | News::Picture(..) => {}
            News::Older(..)
            | News::Message(_)
            | News::Delta(_)
            | News::Part(..)
            | News::MessageEnded(_)
            | News::Turn(_)
            | News::Asked(_)
            | News::Answered(_)
            | News::Requested(_)
            | News::Resolved(_)
            | News::Pulls(..)
            | News::Team(..)
            | News::Worked(..)
            | News::Stepped(_) => {
                if let Some(open) = &mut self.open {
                    open.apply(news);
                }
            }
        }
    }

    pub fn thread(&self, id: ThreadId) -> Option<&Thread> {
        self.threads.iter().find(|thread| thread.id == id)
    }

    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    /// The name of an agent, or what identifies it when it is gone.
    pub fn agent<'a>(&'a self, provider: &'a str) -> &'a str {
        self.provider(provider).map_or(provider, |provider| &provider.short_name)
    }

    /// The conversation the person spoke in last, which a new one takes its choices from.
    pub fn last(&self) -> Option<&Thread> {
        self.threads.iter().max_by_key(|thread| spoken(thread))
    }

    /// The agent of a new conversation: the one of the last, or the first that can run.
    pub fn first_provider(&self) -> &str {
        let last = self.last().map(|thread| &*thread.provider_id);
        let first = || self.providers.iter().find(|provider| provider.available).map(|provider| &*provider.id);
        last.or_else(first).unwrap_or_default()
    }

    fn sort(&mut self) {
        self.threads.sort_by_key(|thread| {
            let state = match thread.status {
                ThreadStatus::Waiting => 0,
                ThreadStatus::Error => 1,
                ThreadStatus::Running | ThreadStatus::Queued => 2,
                ThreadStatus::Idle => 3,
            };
            (!thread.pinned, state, std::cmp::Reverse(spoken(thread)))
        });
    }
}

/// Replaces the one with the same id, or adds it.
fn put<T, I: PartialEq>(list: &mut Vec<T>, item: T, id: impl Fn(&T) -> I) {
    match list.iter_mut().find(|known| id(known) == id(&item)) {
        Some(known) => *known = item,
        None => list.push(item),
    }
}

impl From<Snapshot> for Conversation {
    fn from(Snapshot { thread, shown }: Snapshot) -> Self {
        let Opened { permissions, questions } = shown.opened.unwrap_or_default();
        Self {
            thread: thread.id,
            messages: page(&shown.messages),
            before: shown.messages_before,
            turns: shown.turns,
            permissions,
            questions,
            taken: None,
            pulls: Vec::new(),
            team: None,
        }
    }
}

impl Conversation {
    /// Whether the agent waits for the person.
    pub fn waits(&self) -> bool {
        !self.permissions.is_empty() || !self.questions.is_empty()
    }

    /// Events of another conversation come too: some go to everybody, and the last ones of the one just left.
    fn apply(&mut self, news: News) {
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
            News::Asked(question) if question.thread_id == self.thread => {
                put(&mut self.questions, *question, |question| question.id);
            }
            News::Answered(id) => self.questions.retain(|question| question.id != id),
            News::Requested(asked) if asked.thread_id == self.thread => {
                put(&mut self.permissions, asked, |asked| asked.id);
            }
            News::Resolved(id) => self.permissions.retain(|asked| asked.id != id),
            News::Team(thread, team) if thread == self.thread => {
                let before = self.team.take();
                self.team = Team::of(self, &team, before);
            }
            News::Worked(thread, works) if thread == self.thread => {
                self.team.iter_mut().for_each(|team| team.read(works.clone()));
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

/// Whether an agent works in it.
pub fn busy(thread: &Thread) -> bool {
    match thread.status {
        ThreadStatus::Running | ThreadStatus::Queued | ThreadStatus::Waiting => true,
        ThreadStatus::Idle | ThreadStatus::Error => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::messages::Text;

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
        let (turns, permissions, questions) = (Vec::new(), Vec::new(), Vec::new());
        let open = Conversation {
            thread,
            messages,
            before: None,
            turns,
            permissions,
            questions,
            taken: None,
            pulls: Vec::new(),
            team: None,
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
