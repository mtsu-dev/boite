//! The door of the core: one port for the [connections](socket) of the clients, the [pages](assets) of the app, and
//! the few words a script or an installer needs.

mod about;
mod answers;
mod assets;
mod reach;
mod relay;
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
    import::Import,
    incognito, logs, mcp, mochis, policy,
    router::Routes,
    store::Tx,
    tickets, token, turns,
    update::{self, Place},
};
use answers::{too_many, too_old};
use anyhow::{Context, Result, bail};
use api::{
    DONE, Done, Time,
    core::{CoreInfo, Endpoint, Restart, Shutdown},
    policy::Rule,
};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{ACCESS_CONTROL_ALLOW_ORIGIN, HeaderMap, ORIGIN},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use reach::Listening;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    convert::Infallible,
    env,
    fs::{self, File},
    io::{self, Write},
    net::IpAddr,
    path::{Path, PathBuf},
    process,
    time::Duration,
};
use strangers::Strangers;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::watch,
    time::{sleep, timeout},
};

pub use about::{hostname, machine_name};
pub use answers::{Body, reply, text, whole};
pub use reach::Reach;
pub(crate) use who::LOOPBACK;
pub use who::bearer;

/// Where a core of this channel listens when nobody says: the first of these that is free.
const PORTS: std::ops::RangeInclusive<u16> = 7347..=7356;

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

pub fn routes(routes: &mut Routes) {
    routes.write::<Shutdown>(|tx, _| Ok(end(tx, Ending::All)));
    // Whoever started it does it again: the desktop app, or a service.
    routes.write::<Restart>(|tx, _| Ok(end(tx, Ending::Core)));
}

/// Whether a path is how machines of a group reach one another.
fn is_of_group(path: &str) -> bool {
    matches!(path, group::ASK | group::JOIN) || path.starts_with(relay::ROUTE)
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
    #[serde(default)]
    version: String,
}

/// How a core starts.
#[derive(Default)]
pub struct Start<'a> {
    pub port: Option<u16>,
    /// The data folder of the Boite it takes over from.
    pub import: Option<Import<'a>>,
    /// Which of the Boites of this machine it is, `stable` or `dev`: a client tells them apart by it.
    pub channel: String,
}

/// Runs the core of the data folder `dir` until it is told to end, and says how.
pub async fn run(dir: &Path, program: &Path, start: Start<'_>) -> Result<Ending> {
    // Of the program in use, for what is started later.
    let program = Place::of(program).map_or_else(|| program.into(), |place| place.program());
    let done = serve(dir, &program, start).await;
    done.inspect_err(|error| update::explain(dir, error))
}

async fn serve(dir: &Path, program: &Path, Start { port, import, channel }: Start<'_>) -> Result<Ending> {
    host::private_folder(dir).with_context(|| format!("could not create {}", dir.display()))?;
    let record = dir.join("core.json");
    let last = fs::read(&record).ok().and_then(|text| serde_json::from_slice::<Record>(&text).ok());
    // Until this ends.
    let _lock = hold(dir, last.as_ref().map(|last| last.pid)).await?;
    let listener = listen(port, last.as_ref().map(|last| last.port)).await?;
    let address = listener.local_addr()?;
    let token = last.map_or_else(token::new, |last| last.token);

    let app = App::open(dir, program, format!("http://127.0.0.1:{}", address.port()), channel, import).await?;
    update::settle(app).map_err(Error::into_anyhow)?;
    let info = about::info(app, dir, Endpoint { host: address.ip().to_string(), port: address.port() });
    let written = Record {
        host: info.endpoint.host.clone(),
        port: info.endpoint.port,
        token: token.clone(),
        pid: info.pid,
        started_at: info.started_at,
        version: info.version.clone(),
    };
    write_private(&record, &serde_json::to_vec(&written)?)?;
    let chosen = env::var_os("BOITE_UI_DIR").filter(|ui| !ui.is_empty());
    let ui = chosen.map_or_else(|| program.with_file_name("ui"), PathBuf::from);
    let server: &'static Server = Box::leak(Box::new(Server { app, token, info, ui, strangers: Strangers::new() }));
    log!(Info, "Boite {} started on {address}, process {}", server.info.version, server.info.pid);
    // Whoever started it may have stopped listening.
    let _ = writeln!(io::stdout(), "boite-core ready http://{address}");
    let here = Listening::open(server, listener);
    tokio::spawn(reach::follow(server));
    let ending = server.ended().await;
    close(app, ending, here).await;
    Ok(ending)
}

/// Makes this the only core of its folder.
async fn hold(dir: &Path, last: Option<u32>) -> Result<File> {
    let mut lock = File::options().write(true).create(true).truncate(false).open(dir.join("core.lock"))?;
    // A program that the last core was starting when it died holds it a moment longer.
    let free = async {
        while lock.try_lock().is_err() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    if timeout(Duration::from_secs(1), free).await.is_err() {
        bail!(
            "another core is already running on {}{}. Close it, or give this one another folder with BOITE_DATA_DIR.",
            dir.display(),
            last.map_or_else(String::new, |pid| format!(" (pid {pid})")),
        );
    }
    // For a core that has no other way to know who holds it, as those before this one.
    lock.set_len(0)?;
    write!(lock, "{}", json!({ "pid": process::id(), "osLock": true }))?;
    Ok(lock)
}

async fn close(app: &'static App, ending: Ending, here: Listening) {
    // No door lets anybody in from here on.
    app.ending.send_replace(Some(ending));
    app.hub.lock().close();
    app.secrets.wipe();
    browser::stop(app).await;
    if ending == Ending::All {
        turns::abandon(app);
        incognito::sweep(app);
        app.host.stop().await;
    }
    // Every connection holds on to this until it said goodbye.
    let _ = timeout(Duration::from_secs(1), app.ending.closed()).await;
    drop(here);
    log!(Info, "ended: {ending:?}");
    logs::close().await;
}

async fn listen(port: Option<u16>, last: Option<u16>) -> Result<TcpListener> {
    if let Some(port) = port {
        return TcpListener::bind(("127.0.0.1", port))
            .await
            .with_context(|| format!("could not listen on port {port}"));
    }
    for port in last.into_iter().chain(PORTS) {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await {
            return Ok(listener);
        }
    }
    Ok(TcpListener::bind(("127.0.0.1", 0)).await?)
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
    async fn connect(&'static self, stream: TcpStream, from: IpAddr, mut closed: watch::Receiver<()>) {
        // Words of an answer are worth more at once than together.
        let _ = stream.set_nodelay(true);
        let door = closed.clone();
        let answer = service_fn(move |request| {
            let door = door.clone();
            async move { Ok::<_, Infallible>(self.answer(request, from, door).await) }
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
            (&Method::GET, "/health") => reply(
                StatusCode::OK,
                &json!({ "ok": true, "version": self.info.version, "pid": self.info.pid, "bundleHash": null }),
            ),
            (&Method::POST, path @ ("/shutdown" | "/shutdown-for-update" | "/shutdown-if-idle")) => {
                let near = self.origin(request.headers(), from).is_none();
                self.end(path, request.headers(), near)
            }
            (&Method::POST, group::ASK | group::JOIN) => self.machine(request, from).await,
            (&Method::POST, contacts::JOIN) | (&Method::GET, contacts::LINK) => self.contact(request, from, door).await,
            (&Method::GET, mcp::signin::ROUTE) => mcp::signin::come_back(self.app, request.uri()).await,
            (_, path) if path.starts_with(mochis::remote::ROUTE) => mochis::remote::answer(self.app, request).await,
            (_, path) if mcp::door::is_here(path) => self.mcp(request, from).await,
            (&Method::GET, path) if path.starts_with(tickets::ROUTE) => {
                let headers = request.headers();
                let Some(mut answer) = tickets::answer(self.app, &path[tickets::ROUTE.len()..], headers).await else {
                    return too_old();
                };
                // A page of the owner on another address copies the pixels of a picture.
                if let Some(page) = headers.get(ORIGIN).filter(|_| self.trusts(headers)) {
                    answer.headers_mut().insert(ACCESS_CONTROL_ALLOW_ORIGIN, page.clone());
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
                    return heard.answer(self.app).await;
                }
                Err(refusal) => refusal,
            }
        };
        if refusal.status() == StatusCode::FORBIDDEN {
            knock.refused().await;
        }
        refusal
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

    fn end(&self, path: &str, headers: &HeaderMap, near: bool) -> Response<Body> {
        if !near || !bearer(headers).is_some_and(|token| self.is_owner(token)) {
            return reply(
                StatusCode::UNAUTHORIZED,
                &json!({ "error": "Only the owner can end the core, and only from this machine." }),
            );
        }
        let busy = || self.app.read(|view| turns::schedule(view)).is_ok_and(|schedule| !schedule.running.is_empty());
        if path == "/shutdown-if-idle" && busy() {
            return reply(StatusCode::CONFLICT, &json!({ "error": "An agent is running." }));
        }
        self.app.ending.send_replace(Some(if path == "/shutdown" { Ending::All } else { Ending::Core }));
        reply(StatusCode::ACCEPTED, &json!({ "ok": true, "pid": self.info.pid }))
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
