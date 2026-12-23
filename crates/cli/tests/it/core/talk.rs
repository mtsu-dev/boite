//! What tests do with a conversation.

use super::{Core, Folder, soon};
use api::{
    Json, ProjectId, RequestId, ThreadId, TurnId,
    accounts::{self, Account},
    composer,
    messages::{self, Decision, Light, Message, Part, Role, Tool},
    permissions::{self, Permission},
    projects, providers,
    questions::{self, Question, QuestionAnswer},
    threads::{self, SubscribeParams, Thread, ThreadParams, ThreadStatus, Updated},
    turns::{self, Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::fmt::Display;

/// The smallest picture there is.
pub const PIXEL: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// What a page leaves out for every interface: the bytes of files, which it fetches when it shows them.
fn light() -> Light {
    Light { compact_images: true, compact_files: true, ..Light::default() }
}

impl Core {
    /// Another core on the folder of one that ended, whose conversation this client hears.
    pub async fn reopen(folder: &Folder, thread: ThreadId) -> Self {
        let core = Self::start(folder).await;
        core.subscribe(thread).await;
        core
    }

    /// A conversation with the test agent, whose events this client hears.
    pub async fn thread(&self, folder: &Folder) -> Thread {
        self.thread_with(folder, "echo").await
    }

    /// The same with another agent.
    pub async fn thread_with(&self, folder: &Folder, provider: &str) -> Thread {
        let path = folder.path().join("project").to_string_lossy().into_owned();
        let project = self.call::<projects::Add>(projects::AddParams { path, name: None }).await;
        self.create(project.id, provider, false).await
    }

    /// An incognito conversation, in the drafts.
    pub async fn incognito(&self, provider: &str) -> Thread {
        let drafts = self.call::<projects::Drafts>(api::Empty {}).await;
        self.create(drafts.id, provider, true).await
    }

    async fn create(&self, project: ProjectId, provider: &str, incognito: bool) -> Thread {
        let account = match self.account(provider).await {
            Some(account) => account,
            // An agent that nobody signed in on this machine has none by itself.
            None => {
                let params = json!({ "providerId": provider, "label": "", "useDefaultLocation": true });
                self.ask::<accounts::Add>(params).await
            }
        };
        let params = json!({ "projectId": project, "providerId": provider, "accountId": account.id,
            "incognito": incognito, "subscribe": true });
        self.ask::<threads::Create>(params).await.read().unwrap()
    }

    pub async fn account(&self, provider: &str) -> Option<Account> {
        let accounts = self.call::<accounts::List>(api::Empty {}).await;
        accounts.into_iter().find(|account| account.provider_id == provider)
    }

    /// An agent stays between two turns. Otherwise it leaves with the first one.
    pub async fn keep_agents(&self) {
        self.set(json!({ "warmProcessMinutes": 5 })).await;
    }

    /// Closes a conversation: what happens in it is news from here on.
    pub async fn unsubscribe(&self, thread_id: ThreadId) {
        self.call::<threads::Unsubscribe>(ThreadParams { thread_id }).await;
    }

    /// Hears what goes on in a conversation from here on.
    pub async fn subscribe(&self, thread_id: ThreadId) {
        self.call::<threads::Subscribe>(SubscribeParams { thread_id, channels: None }).await;
    }

    /// Changes the choices of a conversation, as its menus do.
    pub async fn change(&self, thread: ThreadId, mut change: Value) -> Thread {
        change["threadId"] = json!(thread);
        self.ask::<threads::Update>(change).await.read().unwrap()
    }

    /// A model of its account that a conversation does not start on.
    pub async fn other_model(&self, thread: &Thread) -> String {
        let asked = json!({ "providerId": thread.provider_id, "accountId": thread.account_id });
        let models = self.ask::<providers::Probe>(asked).await.models.read().unwrap();
        models.into_iter().find(|model| !model.default && model.id != "default").unwrap().id
    }

    pub async fn prompt(&self, thread_id: ThreadId, prompt: &str) -> Turn {
        let params = turns::StartParams {
            thread_id,
            prompt: prompt.into(),
            attachments: vec![],
            attachment_ids: vec![],
            preview_references: vec![],
            expected_selection_version: None,
            client_request_id: None,
        };
        self.call::<turns::Start>(params).await
    }

    /// The same request twice is one turn.
    pub async fn prompt_as(&self, request: &str, thread_id: ThreadId, prompt: &str) -> Turn {
        let params = json!({ "threadId": thread_id, "prompt": prompt, "clientRequestId": request });
        self.ask::<turns::Start>(params).await
    }

    /// A prompt for a conversation at work, which goes once that is over.
    pub async fn queue_up(&self, thread: ThreadId, prompt: &str) {
        let asked = json!({ "threadId": thread, "prompt": prompt, "clientRequestId": TurnId::new() });
        assert_eq!(self.ask::<composer::Enqueue>(asked).await.status, composer::Standing::Queued);
    }

    /// The next turn that ends in a conversation.
    pub async fn next_end(&mut self, thread: ThreadId) -> Turn {
        self.hear::<turns::Finished>(|event| event.0.thread_id == thread).await.0
    }

    /// Waits until a conversation has nothing to do, not even what others wrote to it.
    pub async fn rests(&self, thread: ThreadId) {
        soon("it rests", async || self.row(thread).await.status == ThreadStatus::Idle).await;
    }

    /// A prompt, and its turn once that is over.
    pub async fn turn(&mut self, thread: ThreadId, prompt: &str) -> Turn {
        let turn = self.prompt(thread, prompt).await;
        self.finished(turn.id).await
    }

    /// What an agent answers to a prompt, whatever it hears from others meanwhile.
    pub async fn answer(&mut self, thread: ThreadId, prompt: &str) -> String {
        let turn = self.turn(thread, prompt).await.id;
        let messages = self.messages(thread).await;
        words(&messages.iter().rfind(|message| message.head.turn_id == turn).unwrap().parts)
    }

    /// A conversation as the app receives it when a person opens it.
    pub async fn open(&self, thread: ThreadId) -> Value {
        let snapshot = self.ask::<threads::Get>(json!({ "threadId": thread, "open": {} })).await;
        serde_json::from_str(snapshot.text()).unwrap()
    }

    /// The same, for what every conversation has.
    pub async fn row(&self, thread: ThreadId) -> Thread {
        serde_json::from_value(self.open(thread).await).unwrap()
    }

    /// What every conversation is at, for whoever waited in vain.
    pub async fn standing(&self) -> String {
        let mut said = String::new();
        for thread in self.ask::<threads::List>(json!({})).await.read().unwrap() {
            said += &format!("\n{} {:?} {}", thread.id, thread.status, thread.title);
            for turn in self.open(thread.id).await["turns"].as_array().into_iter().flatten() {
                let told = ["id", "status", "execution", "queuedAt", "startedAt", "finishedAt", "error"];
                said += &format!("\n   {}", told.map(|field| turn[field].to_string()).join(" "));
            }
            let last: String = self.last_words(thread.id).await.chars().take(600).collect();
            said += &format!("\n   the last words: {last}");
        }
        said
    }

    pub async fn finished(&mut self, turn: TurnId) -> Turn {
        self.hear::<turns::Finished>(|event| event.0.id == turn).await.0
    }

    /// The end of a turn that the core before this one began. It can be over before anybody asks this one.
    pub async fn finished_since(&mut self, turn: &Turn) -> Turn {
        self.subscribe(turn.thread_id).await;
        let turns: Vec<Turn> = serde_json::from_value(self.open(turn.thread_id).await["turns"].take()).unwrap();
        match turns.into_iter().find(|known| known.id == turn.id && known.finished_at.is_some()) {
            Some(turn) => turn,
            None => self.finished(turn.id).await,
        }
    }

    /// The end of a turn that went well.
    pub async fn done(&mut self, turn: TurnId) -> Turn {
        let turn = self.finished(turn).await;
        assert_eq!((turn.status, turn.error.as_deref()), (TurnStatus::Done, None));
        turn
    }

    /// Something more for a turn that runs, which takes it.
    pub async fn steer(&self, turn: &Turn, prompt: &str) {
        let request = prompt.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
        let more =
            json!({ "threadId": turn.thread_id, "turnId": turn.id, "prompt": prompt, "clientRequestId": request });
        assert!(self.ask::<turns::Steer>(more).await.accepted);
    }

    pub async fn stop_turn(&mut self, turn: &Turn) -> Turn {
        let stop = turns::StopParams { thread_id: turn.thread_id, expected_turn_id: Some(turn.id) };
        assert!(self.call::<turns::Stop>(stop).await.stopped);
        self.finished(turn.id).await
    }

    /// The end of a turn whose provider has no room, for a person who does not wait for it.
    pub async fn given_up(&mut self, turn: &Turn) -> Turn {
        self.hear::<Updated>(|Updated(row)| json!(row)["retry"]["kind"] == "capacity").await;
        self.call::<turns::CancelRetry>(ThreadParams { thread_id: turn.thread_id }).await;
        self.finished(turn.id).await
    }

    pub async fn messages(&self, thread_id: ThreadId) -> Vec<Message> {
        self.page(thread_id, None).await
    }

    /// The first ones, asked for as a Boite that did not change yet wants it: from where on.
    pub async fn first_messages(&self, thread_id: ThreadId) -> Vec<Message> {
        self.page(thread_id, Some(0)).await
    }

    async fn page(&self, thread_id: ThreadId, from: Option<usize>) -> Vec<Message> {
        let (before, after, limit, max_bytes, light) = (None, None, Some(100), None, light());
        let params = messages::ListParams { thread_id, before, after, from, limit, max_bytes, light };
        self.call::<messages::List>(params).await.messages.iter().map(|message| message.read().unwrap()).collect()
    }

    /// What the last message of a conversation is made of.
    pub async fn parts(&self, thread: ThreadId) -> Vec<Part> {
        self.messages(thread).await.last().unwrap().parts.iter().map(|part| part.read().unwrap()).collect()
    }

    /// What people said in a conversation.
    pub async fn said(&self, thread: ThreadId) -> Vec<String> {
        let messages = self.messages(thread).await;
        messages.iter().filter(|said| said.head.role == Role::User).map(|said| words(&said.parts)).collect()
    }

    /// The text of the last message of a conversation.
    pub async fn last_words(&self, thread: ThreadId) -> String {
        self.messages(thread).await.last().map_or_else(String::new, |message| words(&message.parts))
    }

    /// The agent has begun to write.
    pub async fn writes(&mut self) {
        self.hear::<messages::PartChanged>(|part| matches!(part.part.read(), Ok(Part::Text(_)))).await;
    }

    /// Answers a question in words.
    pub async fn reply(&self, asked: &Question, text: &str) {
        let answer = QuestionAnswer { text: Some(text.into()), ..QuestionAnswer::default() };
        let params = questions::AnswerParams::new(asked.thread_id, asked.id, answer);
        self.call::<questions::Answer>(params).await;
    }

    pub async fn allow(&self, request_id: RequestId) {
        let answer = permissions::AnswerParams { request_id, decision: Decision::Allow, always: false, scope: None };
        self.call::<permissions::Answer>(answer).await;
    }

    /// Answers the next permission, and gives what it was for.
    pub async fn decide(&mut self, decision: Decision) -> Permission {
        let asked = self.hear::<permissions::Requested>(|_| true).await.0;
        let answer = permissions::AnswerParams { request_id: asked.id, decision, always: false, scope: None };
        self.call::<permissions::Answer>(answer).await;
        asked
    }
}

/// A prompt that has the test agent run these commands of Boite.
pub fn commands(lines: impl IntoIterator<Item = impl Display>) -> String {
    lines.into_iter().map(|line| format!("/run boite {line}\n")).collect()
}

/// Everything the text parts of a message say.
pub fn words(parts: &[Json<Part>]) -> String {
    let texts = parts.iter().filter_map(|part| match part.read().unwrap() {
        Part::Text(text) => Some(text.text),
        _ => None,
    });
    texts.collect()
}

/// The calls of tools among the parts of a message.
pub fn tools(parts: Vec<Part>) -> Vec<Tool> {
    let tool = |part| if let Part::Tool(tool) = part { Some(tool) } else { None };
    parts.into_iter().filter_map(tool).collect()
}

/// The conversation that an event tells of.
pub fn shown(Updated(row): &Updated) -> Thread {
    serde_json::from_value(json!(row)).unwrap()
}

pub fn holds(said: &str, expected: &[&str]) {
    for expected in expected {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
}
