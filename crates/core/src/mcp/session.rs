//! What the agent of a conversation has of its servers, from the moment it greets them until it ends. A server is
//! greeted with what this agent is able to, so what it asks for comes to the agent, and what it remembers is of one
//! conversation. A program starts when something is asked that is not [known](super::kept) of it.

use super::{
    door::{failure, fault},
    kept::{Kept, field, keep, kept, refresh},
    link::{Answer, Ear, Link, Target, Trouble, VERSIONS},
};
use crate::{App, error::Result as Told, shared::Shared, store::Document, token, update};
use api::{ThreadId, code, mcp::Server};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot,
    },
    time::timeout,
};

/// A first start may fetch the whole program.
const PATIENCE: Duration = Duration::from_secs(60);
/// A program that keeps something has the time to write it down.
const GRACE: Duration = Duration::from_secs(3);

/// The variables an agent was started with.
pub type Env = Vec<(String, Option<String>)>;

#[derive(Default)]
pub struct Sessions {
    all: Mutex<Vec<Arc<Session>>>,
    /// What an agent was started with goes for the servers of its own file too.
    env: Mutex<HashMap<ThreadId, Arc<Env>>>,
}

pub struct Session {
    pub app: &'static App,
    pub thread: ThreadId,
    /// The entry it is for, which is empty for the [search](super::search).
    pub entry: String,
    pub id: String,
    /// The edition of its server. The search has none.
    pub edition: u64,
    /// What the agent said of itself.
    hello: Value,
    folder: String,
    state: Mutex<State>,
    opening: Shared<String, Result<Arc<Link>, Trouble>>,
}

#[derive(Default)]
struct State {
    is_over: bool,
    open: HashMap<String, Arc<Link>>,
    /// Where the agent listens to all that comes, and where to what comes while it waits for an answer.
    listens: Vec<UnboundedSender<Value>>,
    waits: Vec<UnboundedSender<Value>>,
    /// What runs, by the name it has for the agent. It goes on until its sender is gone.
    running: HashMap<String, oneshot::Sender<()>>,
    /// What servers asked the agent, by the number it was given: the server, and its own name for that.
    asked: HashMap<u64, (String, Value)>,
    count: u64,
    level: Option<Value>,
    /// The tools of a server that does not run were enough.
    is_served: bool,
    /// The servers whose own instructions the agent already found.
    told: HashSet<String>,
}

impl Sessions {
    /// An agent starts, and what another one of the conversation left is gone.
    pub fn begin(&self, thread: ThreadId, env: Env) {
        self.leave(thread);
        self.env.lock().insert(thread, Arc::new(env));
    }

    pub fn leave(&self, thread: ThreadId) {
        self.env.lock().remove(&thread);
        let left = self.all.lock().extract_if(.., |session| session.thread == thread).collect::<Vec<_>>();
        left.iter().for_each(|session| session.end());
    }

    /// Ends some sessions. Their names are kept for as long as their agents run, who are told so when they come back.
    pub fn end(&self, which: impl Fn(&Session) -> bool) {
        self.all.lock().iter().filter(|session| which(session)).for_each(|session| session.end());
    }

    pub fn threads(&self) -> Vec<ThreadId> {
        self.all.lock().iter().map(|session| session.thread).collect()
    }

    pub fn env(&self, thread: ThreadId) -> Option<Arc<Env>> {
        self.env.lock().get(&thread).cloned()
    }

    pub fn find(&self, thread: ThreadId, entry: &str, id: &str) -> Option<Arc<Session>> {
        let is_it = |session: &&Arc<Session>| session.thread == thread && session.entry == entry && session.id == id;
        // The last one, for an agent that gives no name begins again under none.
        self.all.lock().iter().rfind(is_it).cloned()
    }

    /// A session of an agent that says who it is. One that this core never saw goes on under the name it has, for the
    /// agent may be older than the core.
    pub fn open(
        &self,
        app: &'static App,
        (thread, entry, edition, folder): (ThreadId, &str, u64, &str),
        id: Option<String>,
        hello: Value,
    ) -> Arc<Session> {
        let session = Arc::new(Session {
            app,
            thread,
            entry: entry.into(),
            id: id.unwrap_or_else(|| token::id::<32>("")),
            edition,
            hello,
            folder: folder.into(),
            state: Mutex::default(),
            opening: Shared::default(),
        });
        self.all.lock().push(session.clone());
        session
    }

    /// A server is not what it was, or not for everybody any more: whoever has it starts again.
    pub fn close(&self, server: &str, which: impl Fn(&Session) -> bool) {
        self.end(|session| session.entry == server && which(session));
        for session in self.all.lock().iter().filter(|session| which(session)) {
            if let Some(link) = session.state.lock().open.remove(server) {
                link.end();
            }
        }
    }
}

impl Session {
    pub fn is_over(&self) -> bool {
        self.state.lock().is_over
    }

    fn end(&self) {
        let mut state = self.state.lock();
        let State { open, .. } = std::mem::replace(&mut *state, State { is_over: true, ..State::default() });
        open.values().for_each(|link| link.end());
    }

    /// What is known without the server, unless it runs.
    pub fn known(&self, server: &Server, method: &str, params: &Value) -> Told<Option<Value>> {
        let mut state = self.state.lock();
        if state.open.get(&server.id).is_some_and(|link| !link.is_over()) {
            return Ok(None);
        }
        match method {
            "ping" => return Ok(Some(json!({}))),
            "logging/setLevel" => {
                state.level = Some(params["level"].clone());
                return Ok(Some(json!({})));
            }
            _ => {}
        }
        let kept = |id: &str| self.app.read(|view| Kept::of(view, id.into()));
        if method == "initialize" {
            let Kept { asked, about, .. } = kept(&server.id)?;
            return Ok(about.filter(|_| asked.as_deref() == params["protocolVersion"].as_str()));
        }
        let Some(field) = field(method).filter(|_| params["cursor"].is_null()) else { return Ok(None) };
        let list = kept(&server.id)?.lists.remove(method);
        state.is_served |= list.is_some() && method == "tools/list";
        Ok(list.map(|list| json!({ field: list })))
    }

    /// Has a server answer. One that was started again since did nothing of this, and is asked once more.
    pub async fn ask(self: &Arc<Self>, server: &Server, method: &str, params: Value) -> Answer {
        let link = self.link(server).await?;
        if method == "initialize" {
            return Ok(link.about.clone());
        }
        match link.ask(method, params.clone()).await {
            Err(trouble) if trouble.is_forgotten() => {
                self.state.lock().open.retain(|_, open| !Arc::ptr_eq(open, &link));
                self.link(server).await?.ask(method, params).await
            }
            answer => answer,
        }
        .map_err(|trouble| match trouble {
            Trouble::Gone { last, .. } => {
                let last = if last.is_empty() { last } else { format!(": {last}") };
                fault(code::INTERNAL, &format!("the MCP server {} exited{last}", server.name))
            }
            trouble => trouble,
        })
    }

    /// All the tools of a server, from what is known of it if anything is.
    pub async fn tools(self: &Arc<Self>, server: &Server) -> Result<Vec<Value>, Trouble> {
        const METHOD: &str = "tools/list";
        let known = kept(self.app, &server.id)?;
        if let Some(tools) = known.lists.get(METHOD) {
            return Ok(tools.clone());
        }
        let tools = self.link(server).await?.all(METHOD, "tools").await?;
        keep(self.app, &server.id, known.edition, |kept| drop(kept.lists.insert(METHOD.into(), tools.clone())))?;
        Ok(tools)
    }

    /// The server at work for this agent. The first who needs it starts it, and the others wait for that.
    async fn link(self: &Arc<Self>, server: &Server) -> Result<Arc<Link>, Trouble> {
        let opened = self.opening.get(server.id.clone(), async {
            if let Some(link) = self.state.lock().open.get(&server.id).filter(|link| !link.is_over()) {
                return Ok(Ok(link.clone()));
            }
            Ok(self.open(server).await)
        });
        opened.await?
    }

    async fn open(self: &Arc<Self>, server: &Server) -> Result<Arc<Link>, Trouble> {
        let app = self.app;
        let edition = kept(app, &server.id)?.edition;
        let (session, id) = (Arc::downgrade(self), server.id.clone());
        let ear: Ear = Arc::new(move |message| session.upgrade()?.hear(&id, message));
        let env = super::own::is_own(&server.id).then(|| app.mcp.sessions.env(self.thread)).flatten();
        let to = Target {
            server,
            own: app.mcp.safe.of(&server.id),
            folder: &self.folder,
            grace: GRACE,
            env,
            agent: Some(self.thread),
        };
        let mut hello = self.hello.clone();
        if !hello["protocolVersion"].is_string() {
            hello = greeting(VERSIONS[0]);
        }
        let asked = hello["protocolVersion"].as_str().map(str::to_string);
        let opened = timeout(PATIENCE, Box::pin(Link::open(app, to, hello, ear))).await;
        let late = || Trouble::silent(&format!("no answer to initialize within {} s", PATIENCE.as_secs()));
        let link = opened.unwrap_or_else(|_| Err(late())).map_err(|trouble| match trouble {
            Trouble::Failed { why, status, text } => {
                Trouble::Failed { why, status, text: format!("the MCP server {} did not start: {text}", server.name) }
            }
            trouble => {
                let text = format!("the MCP server {} did not start: {}", server.name, trouble.text());
                fault(code::INTERNAL, &text)
            }
        })?;
        let link = Arc::new(link);
        let level = {
            let mut state = self.state.lock();
            if state.is_over {
                link.end();
                return Err(Trouble::cut());
            }
            state.open.insert(server.id.clone(), link.clone());
            state.level.clone().filter(|_| link.about["capabilities"]["logging"].is_object())
        };
        keep(app, &server.id, edition, |kept| (kept.about, kept.asked) = (Some(link.about.clone()), asked))?;
        let (session, id, runs) = (self.clone(), server.id.clone(), link.clone());
        host::task::spawn(async move {
            if let Some(level) = level {
                let _ = runs.ask("logging/setLevel", json!({ "level": level })).await;
            }
            session.read_again(&id, edition, &runs).await;
        });
        Ok(link)
    }

    async fn read_again(&self, server: &str, edition: u64, link: &Link) {
        let is_other = refresh(self.app, server, edition, link).await;
        let mut state = self.state.lock();
        if is_other && state.is_served {
            state.say(json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
        }
    }

    /// Hears what a server says by itself. What the agent cannot hear is answered here.
    fn hear(self: Arc<Self>, server: &str, mut message: Value) -> Option<Value> {
        let method = message["method"].as_str().unwrap_or_default().to_string();
        let mut state = self.state.lock();
        if message["id"].is_null() {
            if method.ends_with("/list_changed") {
                if let Some(link) = state.open.get(server).cloned() {
                    let (session, server) = (self.clone(), server.to_string());
                    host::task::spawn(async move {
                        if let Ok(Kept { edition, .. }) = kept(session.app, &server) {
                            refresh(session.app, &server, edition, &link).await;
                        }
                    });
                }
                if self.entry.is_empty() {
                    // The tools of the search are the same.
                    return None;
                }
            }
            if method == "notifications/cancelled" {
                let is_it = |(from, id): &(String, Value)| from == server && *id == message["params"]["requestId"];
                let number = *state.asked.iter().find(|(_, asked)| is_it(asked))?.0;
                state.asked.remove(&number);
                message["params"]["requestId"] = number.into();
            }
            state.say(message);
            return None;
        }
        if method == "ping" {
            return deaf(&message);
        }
        let id = message["id"].clone();
        state.count += 1;
        let number = state.count;
        message["id"] = number.into();
        if !state.say(message) {
            let why = "the client has no stream open for server requests";
            return Some(failure(&id, code::UNKNOWN_METHOD.into(), why));
        }
        state.asked.insert(number, (server.into(), id));
        None
    }

    /// What the agent says without waiting for an answer: that it gives up, some news, or what a server asked for.
    pub fn told(self: &Arc<Self>, mut message: Value) {
        let mut state = self.state.lock();
        let to = match message["method"].as_str() {
            // It was said for it.
            Some("notifications/initialized") => return,
            Some("notifications/cancelled") => {
                state.running.remove(&message["params"]["requestId"].to_string());
                return;
            }
            Some(_) => state.open.values().cloned().collect(),
            None => {
                let asked = message["id"].as_u64().and_then(|number| state.asked.remove(&number));
                let Some((server, id)) = asked else { return };
                message["id"] = id;
                state.open.get(&server).cloned().into_iter().collect::<Vec<_>>()
            }
        };
        for link in to {
            let message = message.clone();
            host::task::spawn(async move { drop(link.tell(message).await) });
        }
    }

    /// Everything that comes from now on.
    pub fn listen(&self) -> UnboundedReceiver<Value> {
        let (says, hears) = unbounded_channel();
        self.state.lock().listens.push(says);
        hears
    }

    /// What comes while the agent waits for an answer, and what ends once it does not wait any more.
    pub fn wait(&self, id: &Value) -> (UnboundedReceiver<Value>, oneshot::Receiver<()>) {
        let ((says, hears), (goes_on, stopped)) = (unbounded_channel(), oneshot::channel());
        let mut state = self.state.lock();
        if !state.is_over {
            state.waits.push(says);
            state.running.insert(id.to_string(), goes_on);
        }
        (hears, stopped)
    }

    /// Whether the agent did not find the instructions of a server yet.
    pub fn is_new(&self, server: &str) -> bool {
        self.state.lock().told.insert(server.into())
    }
}

impl State {
    /// Says something to the agent, if it hears anything at all.
    fn say(&mut self, message: Value) -> bool {
        self.listens.retain(|to| !to.is_closed());
        self.waits.retain(|to| !to.is_closed());
        self.listens.first().or(self.waits.last()).is_some_and(|to| to.send(message).is_ok())
    }
}

/// What a server is answered when no agent hears it.
pub fn deaf(message: &Value) -> Option<Value> {
    let id = message.get("id").filter(|id| !id.is_null())?;
    Some(match message["method"].as_str() {
        Some("ping") => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        _ => failure(id, code::UNKNOWN_METHOD.into(), "Boite offers nothing of the kind."),
    })
}

/// How Boite itself greets a server.
pub fn greeting(version: &str) -> Value {
    json!({ "protocolVersion": version, "capabilities": {},
        "clientInfo": { "name": "Boite", "version": *update::VERSION } })
}
