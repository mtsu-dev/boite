//! The door of the core: one port for the [connections](socket) of the clients, the [pages](assets) of the app, and
//! the few words a script or an installer needs.

mod assets;
mod socket;

use crate::{App, Caller, tickets, token};
use anyhow::{Context, Result, bail};
use api::{
    PROTOCOL, Time,
    core::{CoreInfo, Endpoint, Principal, Welcome},
};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HeaderMap, HeaderValue, ORIGIN},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    convert::Infallible,
    env,
    fs::{self, File},
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
    process,
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::watch,
    time::timeout,
};

/// Where a core of this channel listens when nobody says: the first of these that is free.
const PORTS: std::ops::RangeInclusive<u16> = 7347..=7356;
pub(crate) const CHANNEL: &str = "dev";

pub type Body = UnsyncBoxBody<Bytes, io::Error>;

struct Server {
    app: &'static App,
    /// Whoever has it is the owner.
    token: String,
    /// What the other side of a connection is told of this core.
    info: CoreInfo,
    ui: PathBuf,
    /// Set once the core has to end.
    ending: watch::Sender<Option<Ending>>,
}

/// Whoever said who they are.
struct Known {
    caller: Caller,
    /// The hash of the token that proves it.
    key: String,
}

/// What ends with the core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    /// The agents too.
    All,
    /// Nothing else: the next core finds the agents where this one left them.
    Core,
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

/// Runs the core of the data folder `dir` until it is told to end.
pub async fn run(dir: &Path, program: &Path, port: Option<u16>) -> Result<()> {
    host::private_folder(dir).with_context(|| format!("could not create {}", dir.display()))?;
    let lock = File::create(dir.join("core.lock"))?;
    if lock.try_lock().is_err() {
        bail!("another core already runs on {}", dir.display());
    }
    let record = dir.join("core.json");
    let last = fs::read(&record).ok().and_then(|text| serde_json::from_slice::<Record>(&text).ok());
    let listener = listen(port, last.as_ref().map(|last| last.port)).await?;
    let address = listener.local_addr()?;
    let token = last.map_or_else(token::new, |last| last.token);

    let app = App::open(dir, program, format!("http://127.0.0.1:{}", address.port())).await?;
    let started_at = Time::now();
    let version = env!("CARGO_PKG_VERSION").to_string();
    let endpoint = Endpoint { host: address.ip().to_string(), port: address.port() };
    let written = Record {
        host: endpoint.host.clone(),
        port: endpoint.port,
        token: token.clone(),
        pid: process::id(),
        started_at,
        version,
    };
    write_private(&record, &serde_json::to_vec(&written)?)?;
    let server: &'static Server = Box::leak(Box::new(Server {
        app,
        token,
        info: CoreInfo {
            version: written.version,
            protocol_version: PROTOCOL,
            features: features(),
            core_id: app.read(|view| view.document("journal")).map_err(crate::error::Error::into_anyhow)?,
            hostname: hostname(),
            os: env::consts::OS.into(),
            channel: CHANNEL.into(),
            pid: process::id(),
            started_at,
            now: started_at,
            endpoint,
            data_dir: dir.to_string_lossy().into(),
            trace: json!({ "os": env::consts::OS, "mode": "poll", "reason": "children", "note": "" }),
        },
        ui: env::var_os("BOITE_UI_DIR")
            .filter(|ui| !ui.is_empty())
            .map_or_else(|| program.with_file_name("ui"), PathBuf::from),
        ending: watch::Sender::new(None),
    }));
    println!("boite-core ready http://{address}");
    let ending = server.accept(listener).await;
    app.hub.lock().close();
    if ending == Ending::All {
        crate::turns::abandon(app);
        app.host.stop().await;
    }
    // Every connection holds on to this until it said goodbye.
    let _ = timeout(Duration::from_secs(1), server.ending.closed()).await;
    Ok(())
}

/// What the answers of this core have that those of an older one did not.
fn features() -> Map<String, serde_json::Value> {
    [
        "threadSnapshots",
        "readingPages",
        "deferredToolParts",
        "deferredThinking",
        "loadEvents",
        "listChanges",
        "threadListPages",
        "attachmentUploads",
        "chunkedUploads",
    ]
    .into_iter()
    .map(|name| (name.to_string(), true.into()))
    .collect()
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

/// A file that only this user can read, written whole or not at all.
fn write_private(path: &Path, content: &[u8]) -> Result<()> {
    use std::io::Write;
    let draft = path.with_extension("new");
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&draft)?.write_all(content)?;
    Ok(fs::rename(&draft, path)?)
}

pub fn hostname() -> String {
    let name = env::var("COMPUTERNAME").ok().or_else(|| fs::read_to_string("/etc/hostname").ok());
    name.map_or_else(|| "this machine".into(), |name| name.trim().into())
}

impl Server {
    async fn accept(&'static self, listener: TcpListener) -> Ending {
        let mut ending = self.ending.subscribe();
        loop {
            tokio::select! {
                Ok((stream, from)) = listener.accept() => drop(tokio::spawn(self.connect(stream, from))),
                _ = ending.changed() => {}
                () = told_to_end() => return Ending::Core,
            }
            if let Some(ending) = *ending.borrow_and_update() {
                return ending;
            }
        }
    }

    async fn connect(&'static self, stream: TcpStream, from: SocketAddr) {
        // Words of an answer are worth more at once than together.
        let _ = stream.set_nodelay(true);
        let answer = service_fn(move |request| async move { Ok::<_, Infallible>(self.answer(request, from).await) });
        let connection = http1::Builder::new().timer(TokioTimer::new()).serve_connection(TokioIo::new(stream), answer);
        // A client that goes away in the middle is no concern of ours.
        let _ = connection.with_upgrades().await;
    }

    async fn answer(&'static self, request: Request<Incoming>, from: SocketAddr) -> Response<Body> {
        match (request.method(), request.uri().path()) {
            (_, "/rpc") => socket::upgrade(self, request, from.ip().is_loopback()),
            (&Method::GET, "/health") => reply(
                StatusCode::OK,
                &json!({ "ok": true, "version": self.info.version, "pid": self.info.pid, "bundleHash": null }),
            ),
            (&Method::POST, path @ ("/shutdown" | "/shutdown-for-update" | "/shutdown-if-idle")) => {
                self.end(path, request.headers())
            }
            (&Method::GET, path) if path.starts_with(tickets::ROUTE) => {
                let answer = tickets::answer(self.app, &path[tickets::ROUTE.len()..], request.headers()).await;
                answer.unwrap_or_else(|| reply(StatusCode::NOT_FOUND, &json!({ "error": "This link is too old." })))
            }
            (&Method::GET | &Method::HEAD, _) => assets::answer(&self.ui, &request).await,
            _ => reply(StatusCode::METHOD_NOT_ALLOWED, &json!({ "error": "This path has no such method." })),
        }
    }

    fn end(&self, path: &str, headers: &HeaderMap) -> Response<Body> {
        let given = headers.get(AUTHORIZATION).and_then(|given| given.to_str().ok()?.strip_prefix("Bearer "));
        if !given.is_some_and(|token| self.is_owner(token)) {
            return reply(StatusCode::UNAUTHORIZED, &json!({ "error": "Only the owner can end the core." }));
        }
        let busy =
            || self.app.read(|view| crate::turns::schedule(view)).is_ok_and(|schedule| !schedule.running.is_empty());
        if path == "/shutdown-if-idle" && busy() {
            return reply(StatusCode::CONFLICT, &json!({ "error": "An agent is running." }));
        }
        self.ending.send_replace(Some(if path == "/shutdown" { Ending::All } else { Ending::Core }));
        reply(StatusCode::ACCEPTED, &json!({ "ok": true }))
    }

    /// Takes the same time however much of the token is right.
    fn is_owner(&self, token: &str) -> bool {
        token.len() == self.token.len()
            && token.bytes().zip(self.token.bytes()).fold(0, |wrong, (a, b)| wrong | (a ^ b)) == 0
    }

    /// Whether a page that opens a connection is ours: a browser says which site it is on. Programs say nothing.
    fn trusts(&self, headers: &HeaderMap) -> bool {
        let Some(origin) = headers.get(ORIGIN) else { return true };
        let Ok(origin) = origin.to_str() else { return false };
        if ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"].contains(&origin) {
            return true;
        }
        let name =
            origin.strip_prefix("http://").and_then(|site| site.strip_suffix(&format!(":{}", self.info.endpoint.port)));
        name.is_some_and(|name| ["127.0.0.1", "localhost", "[::1]"].contains(&name))
    }

    /// Who has this token, if it is worth anything.
    fn whose(&self, token: &str) -> crate::error::Result<Option<Known>> {
        let key = token::hash(token);
        if self.is_owner(token) {
            return Ok(Some(Known { caller: Caller::Owner, key }));
        }
        let agent = self.app.read(|view| view.one("SELECT id FROM runs WHERE token = ?1", [&key]))?;
        Ok(agent.map(|thread| Known { caller: Caller::Agent(thread), key }))
    }

    fn welcome(&self, caller: Caller) -> Welcome {
        let (principal, thread_id) = match caller {
            Caller::Core | Caller::Owner => (Principal::Owner, None),
            Caller::Device => (Principal::Session, None),
            Caller::Agent(thread) => (Principal::Agent, Some(thread)),
        };
        Welcome { core: CoreInfo { now: Time::now(), ..self.info.clone() }, principal, thread_id }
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

fn whole(content: impl Into<Bytes>) -> Body {
    Full::new(content.into()).map_err(|never| match never {}).boxed_unsync()
}

fn reply(status: StatusCode, content: &impl Serialize) -> Response<Body> {
    let mut response = Response::new(whole(serde_json::to_vec(content).expect("an answer serialises")));
    *response.status_mut() = status;
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
