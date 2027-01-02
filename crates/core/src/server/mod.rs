//! The door of the core: one port for the [connections](socket) of the clients, the [pages](assets) of the app, and
//! the few words a script or an installer needs.

mod about;
mod agents;
mod answers;
mod assets;
mod lock;
mod magic_dns;
mod opening;
mod others;
mod pieces;
mod proxies;
mod quiet;
mod reach;
mod relay;
mod sealed;
mod socket;
mod strangers;
mod who;

use crate::{
    App,
    artifacts::views,
    aside, browser, builds, contacts, desktop,
    disk::write_private,
    drafts,
    error::{Error, log},
    gateway, git,
    group::{
        self,
        ask::{PEER, named},
    },
    import::{Import, Mode, keeper},
    incognito, keys, logs, mcp,
    mochis::{self, triggers::webhook},
    policy,
    providers::updates,
    router::Routes,
    settings, speech,
    store::Tx,
    terminals, tickets, token, transcripts, turns, update,
};
use answers::too_old;
use anyhow::{Context, Result};
use api::{
    DONE, Done, Time,
    core::{CoreInfo, Endpoint, Restart, Shutdown},
    policy::Rule,
};
use host::Wish;
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{ALLOW, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use lock::Lock;
use opening::Opening;
use reach::{Door, Listening};
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    convert::Infallible,
    env, fs,
    io::{self, Write},
    net::IpAddr,
    path::{Path, PathBuf},
    process,
    time::Duration,
};
use strangers::Strangers;
use tokio::{net::TcpStream, sync::watch, time::timeout};

pub use about::{hostname, machine_name};
pub use answers::{Body, reply, text, whole};
pub use reach::{Reach, rank};
pub(crate) use who::LOOPBACK;
pub use who::bearer;
use who::elsewhere;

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
    /// The agents too: a person closed Boite, and their turns wait for one.
    All,
    /// The agents too, whose turns the next core takes up: the service of this one is stopped.
    Stop,
    /// Nothing else: the next core finds the agents where this one left them.
    Core,
    /// The same, and this process has to become [the one that brings the next](update::change).
    Update,
}

impl Ending {
    /// Whether nothing that this core started outlives it.
    pub fn is_whole(self) -> bool {
        matches!(self, Self::All | Self::Stop)
    }
}

/// How long the host may take to end with all that it runs. It gives every child two seconds.
const HOST_ENDS_WITHIN: Duration = Duration::from_secs(10);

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
    path == group::JOIN || path == builds::ROUTE || path.starts_with(relay::ROUTE)
}

/// Whether another machine or a contact asks there, which knows this one by its keys.
fn is_from_afar(path: &str) -> bool {
    is_of_group(path) || [group::ASK, contacts::JOIN, contacts::LINK].contains(&path)
}

fn end(tx: &mut Tx, what: Ending) -> Done {
    tx.then(move |app| {
        app.ending.send_replace(Some(what));
    });
    DONE
}

/// How this core is found, in the data folder. The next one keeps its token and its port, so that the clients come
/// back by themselves.
#[derive(Clone, Serialize, Deserialize)]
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

impl Record {
    fn write(&self, path: &Path) -> Result<()> {
        Ok(write_private(path, &serde_json::to_vec(self)?)?)
    }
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
    let before = last.as_ref().map(|last| last.port);
    let listener = reach::listen(&start, before).await?;
    let address = listener.local_addr()?;
    let mut written = Record {
        host: address.ip().to_string(),
        port: address.port(),
        token: last.map_or_else(token::new, |last| last.token),
        pid: process::id(),
        started_at: Time::now(),
        start_key: host::start_key(),
        version: update::VERSION.clone(),
    };
    let token = written.token.clone();
    let opening = Opening::begin(listener, &record, &written, opening::patience(program, dir));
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
    let listener = opening.end().await?;
    let info = about::info(app, dir, Endpoint { host: written.host.clone(), port: written.port });
    written.started_at = info.started_at;
    written.write(&record)?;
    // Whatever fails before this, a new core gives the place back.
    update::settle(app).map_err(Error::into_anyhow)?;
    // The host says nothing before this.
    terminals::are_back(app).await;
    let chosen = env::var_os("BOITE_UI_DIR").filter(|ui| !ui.is_empty());
    let ui = chosen.map_or_else(|| program.with_file_name("ui"), PathBuf::from);
    let server: &'static Server = Box::leak(Box::new(Server { app, token, info, ui, strangers: Strangers::new() }));
    log!(Info, "Boite {} started on {address}, process {}", server.info.version, server.info.pid);
    // The phones look for it where it was.
    if let Some(before) = before.filter(|before| start.port.is_none() && *before != written.port) {
        log!("port {before} of the previous run is taken, listening on {}", written.port);
    }
    // Whoever started it may have stopped listening.
    let _ = writeln!(io::stdout(), "boite-core ready {}", app.url);
    let here = Listening::open(server, listener, Door::Everybody);
    host::task::spawn(reach::follow(server, host.is_some()));
    let ending = server.ended().await;
    // Whoever asks twice does not want to wait. A terminal that closes asks for nothing.
    host::task::spawn(async {
        while host::told_to_end().await == Wish::Gone {}
        process::exit(1);
    });
    close(app, ending, here).await;
    Ok(ending)
}

fn same_file(one: &Path, other: &Path) -> bool {
    host::real(one).is_ok_and(|one| host::real(other).is_ok_and(|other| one == other))
}

async fn close(app: &'static App, ending: Ending, here: Listening) {
    // No door lets anybody in from here on.
    app.ending.send_replace(Some(ending));
    drafts::ready::close(app).await;
    app.hub.lock().close();
    app.secrets.wipe();
    turns::leave(app, ending).await;
    let mut marks = vec![];
    if ending.is_whole() {
        incognito::forget_all(app);
        marks = desktop::marks(app);
        // Before anything ends: whoever waits for an agent or a command takes its end for a failure of that one.
        app.store.close();
    }
    browser::stop(app).await;
    desktop::pointer::close(app).await;
    desktop::computer::close(app).await;
    turns::close_copies(app);
    if ending.is_whole() {
        // A child that not even a kill ends, on a folder that no longer answers, would keep this one and its lock.
        if timeout(HOST_ENDS_WITHIN, app.host.stop()).await.is_err() {
            log!(Warn, "the host did not end in time");
        }
        let _ = host::task::spawn_blocking(move || marks.iter().for_each(|mark| host::desktop::clear(mark))).await;
        let _ = incognito::erase_all(app).await;
    }
    // The agents that had it are gone by now.
    transcripts::erase_last(app).await;
    // Every connection holds on to this until it said goodbye.
    let _ = tokio::join!(timeout(Duration::from_secs(1), app.ending.closed()), app.telemetry.close());
    drop(here);
    if !ending.is_whole() {
        // The host goes on with the agents. A voice model is of no use to anybody, and holds gigabytes and our file.
        speech::close(app).await;
    }
    app.store.close();
    if let Err(error) = host::task::spawn_blocking(|| app.store.gather()).await.unwrap_or_else(|end| Err(end.into())) {
        log!("the last of the journal stays in its log, boite.db-wal: {error:?}");
    }
    log!(Info, "ended: {ending:?}");
    logs::close().await;
    git::close().await;
}

impl Server {
    async fn ended(&self) -> Ending {
        let mut ending = self.app.ending.subscribe();
        tokio::select! {
            Ok(ending) = ending.wait_for(Option::is_some) => ending.unwrap_or(Ending::All),
            wish = host::told_to_end() => match wish {
                Wish::Close | Wish::Gone => Ending::All,
                Wish::Stop => Ending::Stop,
                Wish::Restart => Ending::Core,
            },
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
            // Nobody outside is to take this core for another one.
            (_, path) if is_from_afar(path) && keys::check().is_err() => {
                reply(StatusCode::SERVICE_UNAVAILABLE, &json!({ "error": "The keys of this machine cannot be read." }))
            }
            (_, "/rpc") => socket::upgrade(self, request, from, door, None),
            (&Method::POST, group::ASK) if contacts::is_one(self.app, named(request.headers(), PEER)) => {
                self.contact(request, from, door).await
            }
            (&Method::GET, path) if path.starts_with(builds::NEAR) => {
                if elsewhere(request.headers(), from).is_some() {
                    return reply(StatusCode::FORBIDDEN, &json!({ "error": "This is for programs of this machine." }));
                }
                builds::near(self.app, request, |token| self.is_owner(token), door)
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
            (&Method::GET, builds::ROUTE) => builds::accept(self.app, request, door),
            (_, "/health") => about::health(request.headers(), from),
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
            (&Method::POST, path) if path.starts_with(gateway::dsh::DOOR) => self.dsh(request, from).await,
            (&Method::GET, path) if path.starts_with(tickets::ROUTE) => {
                match tickets::answer(self.app, &path[tickets::ROUTE.len()..], request.headers()).await {
                    Some(answer) => self.readable(request.headers(), answer),
                    None => too_old(),
                }
            }
            (&Method::GET, path) if path.starts_with(views::ROUTE) => {
                let is_packed = assets::reads(request.headers(), "gzip");
                views::answer(self.app, &path[views::ROUTE.len()..], is_packed).await.unwrap_or_else(too_old)
            }
            (&Method::GET | &Method::HEAD, _) => assets::answer(&self.ui, &request).await,
            _ => reply(StatusCode::METHOD_NOT_ALLOWED, &json!({ "error": "This path has no such method." })),
        }
    }

    /// Ends the core for its owner, who speaks from this machine and names the process that is to end: another one may
    /// have taken its place since they looked.
    fn end(&self, request: &Request<Incoming>, from: IpAddr) -> Response<Body> {
        let no = |status, why| reply(status, &json!({ "error": why }));
        if elsewhere(request.headers(), from).is_some() {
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
        if path == IF_IDLE && (ending.is_some_and(Ending::is_whole) || ending.is_none() && self.is_busy()) {
            return no(StatusCode::CONFLICT, "Agents are at work. Try again once they are done.");
        }
        if !is_now && !updates::are_done(self.app) {
            return no(StatusCode::CONFLICT, "An agent is being updated. Try again once it is.");
        }
        self.app.ending.send_replace(Some(if is_now { Ending::All } else { ending.unwrap_or(Ending::Core) }));
        reply(StatusCode::ACCEPTED, &json!({ "ok": true, "pid": self.info.pid }))
    }

    /// Whether a turn runs or waits to, something that an agent left running does, or a side question is answered.
    fn is_busy(&self) -> bool {
        let is_quiet = self.app.read(|view| Ok(turns::is_quiet(view)? && turns::schedule(view)?.queued.is_empty()));
        !is_quiet.unwrap_or(false) || aside::is_asked(self.app)
    }
}
