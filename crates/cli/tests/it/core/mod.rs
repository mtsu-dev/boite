//! A core for one test, and what tests do with it.

use api::{
    Event, Json, Method, ProjectId, ThreadId, TurnId, accounts, code,
    messages::{self, Message, Part},
    projects,
    threads::{self, Thread},
    turns::{self, Turn},
};
use client::{Client, Events, Told};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
    time::timeout,
};

/// Longer than anything here takes, even on a machine that does ten other things.
pub const PATIENCE: Duration = Duration::from_secs(90);

/// What would lead a core to the real folders of whoever runs the tests, where it writes links.
const PROFILES: [&str; 8] = [
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GEMINI_HOME",
    "GROK_HOME",
    "PI_CODING_AGENT_DIR",
    "VIBE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
];

/// A folder that goes with the test.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let folder =
            std::env::temp_dir().join(format!("boite-it-{}-{}", std::process::id(), MADE.fetch_add(1, Relaxed)));
        fs::create_dir_all(folder.join("project")).unwrap();
        Self(folder)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Where the core keeps everything.
    pub fn data(&self) -> PathBuf {
        self.0.join("data")
    }

    /// The journal, for what no client can do to it.
    pub fn journal(&self) -> rusqlite::Connection {
        let journal = rusqlite::Connection::open(self.data().join("boite.db")).unwrap();
        journal.busy_timeout(PATIENCE).unwrap();
        journal
    }

    /// The files outside the core's own folder that hold some words.
    pub fn holding(&self, words: &str) -> Vec<PathBuf> {
        fn look(folder: &Path, words: &str) -> Vec<PathBuf> {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            let held = entries.flat_map(|entry| match entry.file_type() {
                Ok(kind) if kind.is_dir() => look(&entry.path(), words),
                Ok(kind) if kind.is_file() && has(&entry.path(), words) => vec![entry.path()],
                _ => vec![],
            });
            held.collect()
        }
        fn has(file: &Path, words: &str) -> bool {
            fs::read(file).is_ok_and(|bytes| bytes.windows(words.len()).any(|part| part == words.as_bytes()))
        }
        look(self.path(), words).into_iter().filter(|file| !file.starts_with(self.data())).collect()
    }

    /// Has every conversation be one its agent never heard of, by the name of `session`.
    pub fn lose(&self, session: &str) {
        self.journal().execute("UPDATE threads SET data = json_set(data, '$.sessionId', ?1)", [session]).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A core that runs, and a client of it.
pub struct Core {
    /// `None` for one that took the place of another by itself.
    process: Option<Child>,
    said: Lines<BufReader<ChildStdout>>,
    pub url: String,
    pub token: String,
    pub client: Client,
    pub events: Events,
}

impl Core {
    pub async fn start(folder: &Folder) -> Self {
        Self::start_with(folder, []).await
    }

    /// With variables of its own, which its agents have too.
    pub async fn start_with(folder: &Folder, env: impl IntoIterator<Item = (&str, String)>) -> Self {
        Self::start_as(folder, &[], env).await
    }

    /// It finds no login of whoever runs the tests, and nobody to show one to.
    pub async fn start_as(folder: &Folder, args: &[&str], env: impl IntoIterator<Item = (&str, String)>) -> Self {
        Self::start_from(Path::new(env!("CARGO_BIN_EXE_boite")), folder, args, env).await
    }

    /// From a program that is installed somewhere.
    pub async fn start_from(
        program: &Path,
        folder: &Folder,
        args: &[&str],
        env: impl IntoIterator<Item = (&str, String)>,
    ) -> Self {
        let mut command = Command::new(program);
        command.args(["core", "--port", "0"]).args(args);
        Self::run(command, folder, env).await
    }

    /// The Boite that this one takes over from, where it is installed: it has to get on with it.
    pub async fn shipped(folder: &Folder) -> Option<Self> {
        Self::shipped_with(folder, []).await
    }

    pub async fn shipped_with(folder: &Folder, own: impl IntoIterator<Item = (&str, String)>) -> Option<Self> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let program = home.join(".local/lib/boite/boite-core");
        let nowhere = "http://127.0.0.1:9";
        let mut command = Command::new(&program);
        command.args(["--port", "0"]).env("PATH", "/usr/bin:/bin").env("BOITE_KEEPER", "0");
        let addresses = ["BOITE_ANNOUNCEMENTS_URL", "BOITE_MODEL_PRICES_URL", "BOITE_TELEMETRY_URL"];
        let env = addresses.map(|name| (name, nowhere.to_string())).into_iter().chain(own);
        if program.exists() { Some(Self::run(command, folder, env).await) } else { None }
    }

    async fn run(mut command: Command, folder: &Folder, env: impl IntoIterator<Item = (&str, String)>) -> Self {
        let home = folder.path().join("home");
        fs::create_dir_all(&home).unwrap();
        for name in PROFILES {
            command.env_remove(name);
        }
        let mut process = command
            .env("BOITE_DATA_DIR", folder.data())
            .env("BOITE_ECHO", "1")
            .env("BOITE_WEB", "127.0.0.1:9")
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            // Nothing here is worth keeping the machine of a developer awake.
            .env("BOITE_KEEP_AWAKE", "0")
            // Nor worth an address that others reach.
            .env("BOITE_TAILNET", "0")
            .envs(env)
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
        let ready = timeout(PATIENCE, lines.next_line()).await.expect("a core starts at once").unwrap();
        assert!(ready.expect("it says it is ready").starts_with("boite-core ready http://"));
        let (url, token) = Self::written(folder);
        let (client, _, events) = Client::connect(&url, &token, "test").await.unwrap();
        Self { process: Some(process), said: lines, url, token, client, events }
    }

    /// Where the core of a folder is, and the token of its owner.
    fn written(folder: &Folder) -> (String, String) {
        let record: Value = serde_json::from_slice(&fs::read(folder.data().join("core.json")).unwrap()).unwrap();
        (format!("http://127.0.0.1:{}", record["port"]), record["token"].as_str().unwrap().into())
    }

    /// Another core takes the place of this one: one that this one starts, or itself again.
    pub async fn follow(&mut self, folder: &Folder) {
        if timeout(PATIENCE, self.said.next_line()).await.expect("it comes back").unwrap().is_none() {
            self.wait().await;
            self.process = None;
        }
        (self.url, self.token) = Self::written(folder);
        (self.client, _, self.events) = Client::connect(&self.url, &self.token, "test").await.unwrap();
    }

    /// Another client of it.
    pub async fn another(&self) -> (Client, Events) {
        let (client, _, events) = Client::connect(&self.url, &self.token, "another").await.unwrap();
        (client, events)
    }

    #[cfg(target_os = "linux")]
    pub fn pid(&self) -> u32 {
        self.process.as_ref().and_then(Child::id).expect("it runs")
    }

    pub async fn call<M: Method>(&self, params: M::Params) -> M::Answer {
        let answer = self.client.call::<M>(&params).await;
        let answer = answer.unwrap_or_else(|problem| panic!("{}: {problem:?}", M::NAME));
        record("result", M::NAME, &serde_json::to_string(&answer).unwrap());
        answer
    }

    /// The next event of a kind that satisfies `wanted`. Those before it are gone.
    pub async fn hear<E: Event + DeserializeOwned>(&mut self, mut wanted: impl FnMut(&E) -> bool) -> E {
        let heard = async {
            loop {
                let told = self.events.next().await.expect("the core still runs");
                record("event", &told.name, told.text());
                if told.is::<E>() {
                    let event = told.read::<E>().unwrap();
                    if wanted(&event) {
                        return event;
                    }
                }
            }
        };
        timeout(PATIENCE, heard).await.unwrap_or_else(|_| panic!("no {} came", E::NAME))
    }

    /// Everything that was said until now.
    pub fn heard(&mut self) -> Vec<Told> {
        let heard: Vec<Told> = std::iter::from_fn(|| self.events.try_next()).collect();
        heard.iter().for_each(|told| record("event", &told.name, told.text()));
        heard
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
        let accounts = self.call::<accounts::List>(api::Empty {}).await;
        let account = match accounts.into_iter().find(|account| account.provider_id == provider) {
            Some(account) => account,
            // An agent that nobody signed in on this machine has none by itself.
            None => {
                let (provider_id, label) = (provider.into(), String::new());
                self.call::<accounts::Add>(accounts::AddParams { provider_id, label, use_default_location: true }).await
            }
        };
        let params = json!({ "projectId": project, "providerId": provider, "accountId": account.id,
            "incognito": incognito, "subscribe": true });
        self.call::<threads::Create>(serde_json::from_value(params).unwrap()).await.read().unwrap()
    }

    pub async fn prompt(&self, thread_id: ThreadId, prompt: &str) -> Turn {
        let params = turns::StartParams {
            thread_id,
            prompt: prompt.into(),
            attachments: vec![],
            attachment_ids: vec![],
            expected_selection_version: None,
            client_request_id: None,
        };
        self.call::<turns::Start>(params).await
    }

    /// The same request twice is one turn.
    pub async fn prompt_as(&self, request: &str, thread_id: ThreadId, prompt: &str) -> Turn {
        let params = json!({ "threadId": thread_id, "prompt": prompt, "clientRequestId": request });
        self.call::<turns::Start>(serde_json::from_value(params).unwrap()).await
    }

    /// A conversation as the app receives it when a person opens it.
    pub async fn open(&self, thread: ThreadId) -> Value {
        let params = json!({ "threadId": thread, "open": {} });
        let snapshot = self.call::<threads::Get>(serde_json::from_value(params).unwrap()).await;
        serde_json::from_str(snapshot.text()).unwrap()
    }

    pub async fn finished(&mut self, turn: TurnId) -> Turn {
        self.hear::<turns::Finished>(|event| event.0.id == turn).await.0
    }

    /// The end of a turn whose provider has no room, for a person who does not wait for it.
    pub async fn given_up(&mut self, turn: &Turn) -> Turn {
        self.hear::<threads::Updated>(|threads::Updated(row)| json!(row)["retry"]["kind"] == "capacity").await;
        self.call::<turns::CancelRetry>(threads::ThreadParams { thread_id: turn.thread_id }).await;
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
        let params =
            messages::ListParams { thread_id, before: None, after: None, from, limit: Some(100), max_bytes: None };
        self.call::<messages::List>(params).await.messages.iter().map(|message| message.read().unwrap()).collect()
    }

    /// The text of the last message of a conversation.
    pub async fn last_words(&self, thread: ThreadId) -> String {
        self.messages(thread).await.last().map_or_else(String::new, |message| words(&message.parts))
    }

    /// Ends the core as a crash would, and leaves everything else.
    pub async fn crash(mut self) {
        self.process.as_mut().expect("it is a child of the test").kill().await.unwrap();
    }

    /// Ends the core, the host and the agents.
    pub async fn stop(self) {
        assert!(shut_down(&self.url, &self.token), "the core takes the order");
        self.ended().await;
    }

    /// It was told to end, and does.
    pub async fn ended(mut self) {
        self.wait().await;
    }

    async fn wait(&mut self) {
        match &mut self.process {
            Some(process) => assert!(timeout(PATIENCE, process.wait()).await.expect("it ends").unwrap().success()),
            None => while timeout(PATIENCE, self.events.next()).await.expect("it ends").is_some() {},
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.heard();
        // A test that failed leaves no agent behind.
        if self.process.as_mut().is_none_or(|process| process.try_wait().is_ok_and(|ended| ended.is_none())) {
            shut_down(&self.url, &self.token);
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

pub fn shut_down(url: &str, token: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect(url.trim_start_matches("http://")) else { return false };
    let request = format!(
        "POST /shutdown HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\n\r\n"
    );
    let mut answer = [0; 12];
    stream.write_all(request.as_bytes()).is_ok() && stream.read_exact(&mut answer).is_ok() && answer.ends_with(b"202")
}

/// Keeps what the core said for `scripts/port/wire.ts`, which holds it against the contract.
pub fn record(kind: &str, name: &str, said: &str) {
    if let Some(file) = std::env::var_os("BOITE_WIRE") {
        let mut file = fs::OpenOptions::new().create(true).append(true).open(file).unwrap();
        file.write_all(format!("{kind}\t{name}\t{said}\n").as_bytes()).unwrap();
    }
}

/// Everything the text parts of a message say.
pub fn words(parts: &[Json<Part>]) -> String {
    let texts = parts.iter().filter_map(|part| match part.read().unwrap() {
        Part::Text(text) => Some(text.text),
        _ => None,
    });
    texts.collect()
}

#[tokio::test]
async fn a_stranger_is_turned_away() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    assert!(Client::connect(&core.url, "not the token", "stranger").await.is_err());
    struct Nothing;
    impl Method for Nothing {
        const NAME: &'static str = "nothing.such";
        const CALLERS: api::Callers = api::OWNER;
        type Params = api::Empty;
        type Answer = api::Empty;
    }
    assert_eq!(core.client.call::<Nothing>(&api::Empty {}).await.unwrap_err().code, code::UNKNOWN_METHOD);
    core.stop().await;
}
