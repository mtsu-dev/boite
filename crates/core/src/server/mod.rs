//! The door of the core: one port for the [connections](socket) of the clients, the [pages](assets) of the app, and
//! the few words a script or an installer needs.

mod about;
mod answers;
mod assets;
mod lock;
mod proxies;
mod reach;
mod relay;
mod sealed;
mod socket;
mod strangers;
mod who;

use crate::{
    App, Caller,
    artifacts::views,
    browser, contacts,
    disk::write_private,
    error::{Error, log},
    group::{
        self,
        ask::{PEER, named},
    },
    import::{Import, Mode, keeper},
    incognito, logs, mcp,
    mochis::{self, triggers::webhook},
    policy,
    providers::updates,
    router::Routes,
    settings, speech,
    store::Tx,
    tickets, token, turns, update,
};
use answers::{too_many, too_old};
use anyhow::{Context, Result};
use api::{
    DONE, Done, Time,
    core::{CoreInfo, Endpoint, Restart, Shutdown},
    policy::Rule,
};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{ACCESS_CONTROL_ALLOW_ORIGIN, ALLOW, CONTENT_TYPE, HeaderMap, HeaderValue, ORIGIN, RETRY_AFTER, VARY},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use lock::Lock;
use reach::{Door, Listening};
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    convert::Infallible,
    env, fs,
    io::{self, Write},
    net::IpAddr,
    path::{Path, PathBuf},
    time::Duration,
};
use strangers::Strangers;
use tokio::{net::TcpStream, sync::watch, time::timeout};

pub use about::{hostname, machine_name};
pub use answers::{Body, reply, text, whole};
pub use reach::{Reach, rank};
pub(crate) use who::LOOPBACK;
pub use who::bearer;

struct Server {
    app: &'static App,
    /// Whoever has it is the owner.
    token: String,
    /// What the other side of a connection is told of this core.
    info: CoreInfo,
    ui: PathBuf,
    strangers: Strangers,
}

/// What ends with the core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The agents too.
    All,
    /// Nothing else: the next core finds the agents where this one left them.
    Core,
    /// The same, and this process has to become [the one that brings the next](update::change).
    Update,
}

/// Ends the core only if no agent works.
const IF_IDLE: &str = "/shutdown-if-idle";

pub fn routes(routes: &mut Routes) {
    routes.write::<Shutdown>(|tx, _| Ok(end(tx, Ending::All)));
    // Whoever started it does it again: the desktop app, or a service.
    routes.write::<Restart>(|tx, _| Ok(end(tx, Ending::Core)));
}

/// Whether a path is how machines come into a group, and clients go from one to another. What machines ask of each other
/// is looked at [there](group::hear): some are linked without a group.
fn is_of_group(path: &str) -> bool {
    path == group::JOIN || path.starts_with(relay::ROUTE)
}

fn end(tx: &mut Tx, what: Ending) -> Done {
    tx.then(move |app| {
        app.ending.send_replace(Some(what));
    });
    DONE
}

/// How this core is found, in the data folder. The next one keeps its token and its port, so that the clients come
/// back by themselves.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    host: String,
    port: u16,
    token: String,
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    started_at: Time,
    /// The window knows this core again by it, where the system has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_key: Option<String>,
    #[serde(default)]
    version: String,
}

/// How a core starts.
#[derive(Default)]
pub struct Start<'a> {
    pub port: Option<u16>,
    /// The only address it answers at, whatever the settings say. `0.0.0.0` is all of them.
    pub host: Option<String>,
    /// How a proxy in front of it is reached.
    pub public_url: Option<String>,
    /// The data folder of the Boite it takes over from.
    pub import: Option<Import<'a>>,
    /// Which of the Boites of this machine it is, `stable` or `dev`: a client tells them apart by it.
    pub channel: String,
}

/// Runs the core of the data folder `dir` until it is told to end, and says how.
pub async fn run(dir: &Path, program: &Path, start: Start<'_>) -> Result<Ending> {
    host::private_folder(dir).with_context(|| format!("could not create {}", dir.display()))?;
    let record = dir.join("core.json");
    let last = fs::read(&record).ok().and_then(|text| serde_json::from_slice::<Record>(&text).ok());
    // Until this ends.
    let _lock = Lock::take(dir, last.as_ref().map(|last| last.pid)).await?;
    let listener = reach::listen(&start, last.as_ref().map(|last| last.port)).await?;
    let address = listener.local_addr()?;
    let token = last.map_or_else(token::new, |last| last.token);
    // Whoever had this folder before this core left it all that is here.
    let is_own = |import: &Import| same_file(import.folder, dir);
    let import = start.import.filter(|import| !is_own(import)).or_else(|| Import::next(dir));
    if import.is_some_and(|import| import.mode == Mode::Next) {
        keeper::release(dir).await;
    }

    let Start { host, public_url, channel, .. } = start;
    let endpoint = (format!("http://{}", reach::here(address)), token.clone());
    let app = App::open(dir, program, endpoint, channel, import).await?;
    if let Some(url) = public_url {
        let change = Map::from_iter([("publicUrl".into(), url.into())]);
        app.write(|tx| settings::set(tx, change)).map_err(Error::into_anyhow)?;
    }
    let info = about::info(app, dir, Endpoint { host: address.ip().to_string(), port: address.port() });
    let written = Record {
        host: info.endpoint.host.clone(),
        port: info.endpoint.port,
        token: token.clone(),
        pid: info.pid,
        started_at: info.started_at,
        start_key: host::start_key(),
        version: info.version.clone(),
    };
    write_private(&record, &serde_json::to_vec(&written)?)?;
    // Whatever fails before this, a new core gives the place back.
    update::settle(app).map_err(Error::into_anyhow)?;
    let chosen = env::var_os("BOITE_UI_DIR").filter(|ui| !ui.is_empty());
    let ui = chosen.map_or_else(|| program.with_file_name("ui"), PathBuf::from);
    let server: &'static Server = Box::leak(Box::new(Server { app, token, info, ui, strangers: Strangers::new() }));
    log!(Info, "Boite {} started on {address}, process {}", server.info.version, server.info.pid);
    // Whoever started it may have stopped listening.
    let _ = writeln!(io::stdout(), "boite-core ready {}", app.url);
    let here = Listening::open(server, listener, Door::Everybody);
    tokio::spawn(reach::follow(server, host.is_some()));
    let ending = server.ended().await;
    close(app, ending, here).await;
    Ok(ending)
}

fn same_file(one: &Path, other: &Path) -> bool {
    host::real(one).is_ok_and(|one| host::real(other).is_ok_and(|other| one == other))
}

async fn close(app: &'static App, ending: Ending, here: Listening) {
    // No door lets anybody in from here on.
    app.ending.send_replace(Some(ending));
    app.hub.lock().close();
    app.secrets.wipe();
    browser::stop(app).await;
    if ending == Ending::All {
        turns::abandon(app);
        app.host.stop().await;
        let _ = incognito::sweep(app).await;
    }
    // Every connection holds on to this until it said goodbye.
    let _ = tokio::join!(timeout(Duration::from_secs(1), app.ending.closed()), app.telemetry.close());
    drop(here);
    if ending != Ending::All {
        // The host goes on with the agents. A voice model is of no use to anybody, and holds gigabytes and our file.
        speech::close(app).await;
    }
    log!(Info, "ended: {ending:?}");
    logs::close().await;
}

impl Server {
    async fn ended(&self) -> Ending {
        let mut ending = self.app.ending.subscribe();
        tokio::select! {
            Ok(ending) = ending.wait_for(Option::is_some) => ending.unwrap_or(Ending::All),
            () = told_to_end() => Ending::Core,
        }
    }

    /// `closed` changes when the door this came through does.
    async fn connect(&'static self, stream: TcpStream, from: IpAddr, mut closed: watch::Receiver<()>, door: Door) {
        // Words of an answer are worth more at once than together.
        let _ = stream.set_nodelay(true);
        let ending = closed.clone();
        let answer = service_fn(move |request: Request<Incoming>| {
            let ending = ending.clone();
            async move {
                let is_let_in = door == Door::Everybody || contacts::lets_in(request.uri().path(), from);
                let answer = if is_let_in {
                    self.answer(request, from, ending).await
                } else {
                    reply(StatusCode::NOT_FOUND, &json!({ "error": "not found" }))
                };
                Ok::<_, Infallible>(answer)
            }
        });
        let connection = http1::Builder::new().timer(TokioTimer::new()).serve_connection(TokioIo::new(stream), answer);
        // A client that goes away in the middle is no concern of ours.
        tokio::select! {
            _ = connection.with_upgrades() => {}
            _ = closed.changed() => {}
        }
    }

    async fn answer(
        &'static self,
        mut request: Request<Incoming>,
        from: IpAddr,
        door: watch::Receiver<()>,
    ) -> Response<Body> {
        match (request.method(), request.uri().path()) {
            (_, "/rpc") => socket::upgrade(self, request, from, door, None),
            (&Method::POST, group::ASK) if contacts::is_one(self.app, named(request.headers(), PEER)) => {
                self.contact(request, from, door).await
            }
            (_, path) if is_of_group(path) && policy::forbids(Rule::NetworkGroups) => {
                reply(StatusCode::FORBIDDEN, &json!({ "error": "forbidden" }))
            }
            (_, path) if path.starts_with(relay::ROUTE) => relay::answer(self, request, from, door).await,
            (_, path) if path.starts_with(api::browser::STREAM) => {
                let shown = self.trusts(request.headers()).then(|| browser::upgrade(self.app, &mut request, door));
                shown
                    .flatten()
                    .unwrap_or_else(|| reply(StatusCode::NOT_FOUND, &json!({ "error": "This link is too old." })))
            }
            (_, "/health") => {
                // Whoever asks from elsewhere is only told that it is there.
                let near = self.origin(request.headers(), from).is_none();
                let info =
                    json!({ "ok": true, "version": self.info.version, "pid": self.info.pid, "bundleHash": null });
                reply(StatusCode::OK, &if near { info } else { json!({ "ok": true }) })
            }
            (method, "/shutdown" | "/shutdown-for-update" | IF_IDLE) if method != Method::POST => {
                let mut answer = reply(StatusCode::METHOD_NOT_ALLOWED, &json!({ "error": "POST only" }));
                answer.headers_mut().insert(ALLOW, HeaderValue::from_static("POST"));
                answer
            }
            (_, "/shutdown" | "/shutdown-for-update" | IF_IDLE) => self.end(&request, from),
            (&Method::POST, group::ASK | group::JOIN) => self.machine(request, from).await,
            (&Method::POST, contacts::JOIN) | (&Method::GET, contacts::LINK) => self.contact(request, from, door).await,
            (_, path) if path.starts_with(mochis::remote::ROUTE) => self.outsider(request, from).await,
            (_, path) if path.starts_with(webhook::ROUTE) => self.webhook(request, from).await,
            (_, path) if mcp::door::is_here(path) => self.mcp(request, from).await,
            (&Method::GET, path) if path.starts_with(tickets::ROUTE) => {
                let headers = request.headers();
                let Some(mut answer) = tickets::answer(self.app, &path[tickets::ROUTE.len()..], headers).await else {
                    return too_old();
                };
                let is_picture = |kind: &HeaderValue| kind.as_bytes().starts_with(b"image/");
                if answer.status().is_success() && answer.headers().get(CONTENT_TYPE).is_some_and(is_picture) {
                    // A page of the owner on another address copies its pixels. Without one, the answer is another.
                    answer.headers_mut().append(VARY, HeaderValue::from_static("Origin"));
                    if let Some(page) = headers.get(ORIGIN).filter(|_| self.trusts(headers)) {
                        answer.headers_mut().insert(ACCESS_CONTROL_ALLOW_ORIGIN, page.clone());
                    }
                }
                answer
            }
            (&Method::GET, path) if path.starts_with(views::ROUTE) => {
                views::answer(self.app, &path[views::ROUTE.len()..]).await.unwrap_or_else(too_old)
            }
            (&Method::GET | &Method::HEAD, _) => assets::answer(&self.ui, &request).await,
            _ => reply(StatusCode::METHOD_NOT_ALLOWED, &json!({ "error": "This path has no such method." })),
        }
    }

    /// Who speaks at a door that is open to anybody, through a proxy of the owner or not. None is this machine.
    fn sender(&self, headers: &HeaderMap, from: IpAddr) -> Option<IpAddr> {
        proxies::behind(self.app, headers, from).or_else(|| self.origin(headers, from))
    }

    /// A service outside says what happened. One that is wrong too often is heard no more, from however many addresses
    /// of its network it comes.
    async fn webhook(&'static self, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
        let distant = self.sender(request.headers(), from);
        if distant.is_some_and(|distant| self.strangers.knock(distant).is_none()) {
            return too_many();
        }
        let answer = webhook::answer(self.app, request, distant.unwrap_or(from)).await;
        // To come too soon, or twice, is no mistake.
        let is_wrong = matches!(answer.status().as_u16(), 400 | 401 | 404 | 405 | 408 | 413)
            || answer.status() == StatusCode::TOO_MANY_REQUESTS && !answer.headers().contains_key(RETRY_AFTER);
        if let Some(knock) = distant.filter(|_| is_wrong).and_then(|distant| self.strangers.knock(distant)) {
            knock.refused().await;
        }
        answer
    }

    /// Another machine of the group speaks, or one that comes with an invitation.
    async fn machine(&'static self, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
        let from = self.origin(request.headers(), from).unwrap_or(from);
        let Some(knock) = self.strangers.knock(from) else { return too_many() };
        let refusal = if request.uri().path() == group::JOIN {
            match group::welcome(self.app, request).await {
                Some(answer) => return answer,
                None => group::unknown(),
            }
        } else {
            match group::hear(self.app, request).await {
                Ok(heard) => {
                    drop(knock);
                    return heard.answer(self.app).await.reply();
                }
                Err(refusal) => refusal,
            }
        };
        if refusal.status() == StatusCode::FORBIDDEN {
            knock.refused().await;
        }
        refusal
    }

    /// An agent outside Boite speaks to a mochi.
    async fn outsider(&'static self, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
        let Some(from) = self.sender(request.headers(), from) else {
            return mochis::remote::answer(self.app, request).await;
        };
        let Some(knock) = self.strangers.knock(from) else { return too_many() };
        let answer = mochis::remote::answer(self.app, request).await;
        let wrong = [StatusCode::UNAUTHORIZED, StatusCode::NOT_FOUND, StatusCode::METHOD_NOT_ALLOWED];
        if wrong.contains(&answer.status()) {
            knock.refused().await;
        }
        answer
    }

    /// The machine of somebody else speaks: a contact, or one that comes with an invitation.
    async fn contact(
        &'static self,
        request: Request<Incoming>,
        from: IpAddr,
        door: watch::Receiver<()>,
    ) -> Response<Body> {
        let from = self.origin(request.headers(), from).unwrap_or(from);
        let Some(knock) = self.strangers.knock(from) else { return too_many() };
        let answer = match request.uri().path() {
            contacts::JOIN => contacts::welcome(self.app, request).await,
            contacts::LINK => contacts::greet(self.app, request, door),
            _ => match contacts::hear(self.app, request).await {
                Ok(heard) => {
                    drop(knock);
                    return heard.answer(self.app).await.reply();
                }
                Err(refusal) => refusal,
            },
        };
        if answer.status() == StatusCode::FORBIDDEN {
            knock.refused().await;
        }
        answer
    }

    /// An agent of this machine speaks to its MCP servers.
    async fn mcp(&self, request: Request<Incoming>, from: IpAddr) -> Response<Body> {
        let near = self.origin(request.headers(), from).is_none();
        let token = bearer(request.headers()).filter(|_| near).map(token::hash);
        match token.and_then(|token| self.holder(&token).ok()?) {
            Some(Caller::Agent(thread)) => mcp::door::answer(self.app, thread, request).await,
            _ => reply(StatusCode::UNAUTHORIZED, &json!({ "error": "Only an agent of this machine is let in." })),
        }
    }

    /// Ends the core for its owner, who speaks from this machine and names the process that is to end: another one may
    /// have taken its place since they looked.
    fn end(&self, request: &Request<Incoming>, from: IpAddr) -> Response<Body> {
        let no = |status, why| reply(status, &json!({ "error": why }));
        if self.origin(request.headers(), from).is_some() {
            return no(StatusCode::FORBIDDEN, "The core only ends from its own machine.");
        }
        if !bearer(request.headers()).is_some_and(|token| self.is_owner(token)) {
            return no(StatusCode::UNAUTHORIZED, "Only the owner can end the core.");
        }
        let (path, ending) = (request.uri().path(), *self.app.ending.borrow());
        let is_now = path == "/shutdown";
        let pid = request.uri().query().and_then(|query| query.split('&').find_map(|pair| pair.strip_prefix("pid=")));
        if !is_now && pid != Some(&self.info.pid.to_string()) {
            return no(StatusCode::PRECONDITION_FAILED, "pid must name this core process");
        }
        if path == IF_IDLE && (ending == Some(Ending::All) || ending.is_none() && self.is_busy()) {
            return no(StatusCode::CONFLICT, "Agents are at work. Try again once they are done.");
        }
        if !is_now && !updates::are_done(self.app) {
            return no(StatusCode::CONFLICT, "An agent is being updated. Try again once it is.");
        }
        self.app.ending.send_replace(Some(if is_now { Ending::All } else { ending.unwrap_or(Ending::Core) }));
        reply(StatusCode::ACCEPTED, &json!({ "ok": true, "pid": self.info.pid }))
    }

    /// Whether a turn runs or waits to, or something that an agent left running does.
    fn is_busy(&self) -> bool {
        let is_quiet = self.app.read(|view| Ok(turns::is_quiet(view)? && turns::schedule(view)?.queued.is_empty()));
        !is_quiet.unwrap_or(false)
    }
}

/// The system asks the core to end. The agents stay for the next one: this is how a service restarts.
async fn told_to_end() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut end = signal(SignalKind::terminate()).expect("signals can be heard");
        tokio::select! {
            _ = end.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
