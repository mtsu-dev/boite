//! The door of the core: one port for the [connections](socket) of the clients, the [pages](assets) of the app, and
//! the few words a script or an installer needs.

mod assets;
mod reach;
mod relay;
mod socket;
mod strangers;

use crate::{
    App, Caller,
    artifacts::views,
    browser,
    devices::{self, Known},
    error::{Error, Result as Answer, log},
    group,
    import::Import,
    incognito, logs, mcp, mochis, policy,
    router::Routes,
    settings::settings,
    store::Tx,
    tickets, token,
    update::{self, Place},
};
use anyhow::{Context, Result, bail};
use api::{
    DONE, Done, PROTOCOL, Time,
    core::{CoreInfo, DeviceHello, Endpoint, Hello, Principal, Restart, Shutdown, Welcome},
    devices::Role,
    policy::Rule,
};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{
        ACCESS_CONTROL_ALLOW_ORIGIN, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HOST, HeaderMap, HeaderName,
        HeaderValue, ORIGIN,
    },
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use reach::Listening;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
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

pub use reach::Reach;

/// Where a core of this channel listens when nobody says: the first of these that is free.
const PORTS: std::ops::RangeInclusive<u16> = 7347..=7356;
/// What this machine calls itself.
pub(crate) const LOOPBACK: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

pub type Body = UnsyncBoxBody<Bytes, io::Error>;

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
    let mut lock = File::options().write(true).create(true).truncate(false).open(dir.join("core.lock"))?;
    let record = dir.join("core.json");
    let last = fs::read(&record).ok().and_then(|text| serde_json::from_slice::<Record>(&text).ok());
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
            last.map_or_else(String::new, |last| format!(" (pid {})", last.pid)),
        );
    }
    // For a core that has no other way to know who holds it, as those before this one.
    lock.set_len(0)?;
    write!(lock, "{}", json!({ "pid": process::id(), "osLock": true }))?;
    let listener = listen(port, last.as_ref().map(|last| last.port)).await?;
    let address = listener.local_addr()?;
    let token = last.map_or_else(token::new, |last| last.token);

    let app = App::open(dir, program, format!("http://127.0.0.1:{}", address.port()), channel, import).await?;
    update::settle(app).map_err(Error::into_anyhow)?;
    let started_at = Time::now();
    let version = update::VERSION.clone();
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
    let (mode, reason, note) = host::FOLLOWS;
    let server: &'static Server = Box::leak(Box::new(Server {
        app,
        token,
        info: CoreInfo {
            version: written.version,
            protocol_version: PROTOCOL,
            features: features(),
            core_id: app.keys.id.clone(),
            hostname: machine_name(),
            os: env::consts::OS.into(),
            channel: app.channel.clone(),
            pid: process::id(),
            started_at,
            now: started_at,
            endpoint,
            data_dir: dir.to_string_lossy().into(),
            trace: json!({ "os": env::consts::OS, "mode": mode, "reason": reason, "note": note }),
        },
        ui: env::var_os("BOITE_UI_DIR")
            .filter(|ui| !ui.is_empty())
            .map_or_else(|| program.with_file_name("ui"), PathBuf::from),
        strangers: Strangers::new(),
    }));
    log!(Info, "Boite {} started on {address}, process {}", server.info.version, server.info.pid);
    // Whoever started it may have stopped listening.
    let _ = writeln!(io::stdout(), "boite-core ready http://{address}");
    let here = Listening::open(server, listener);
    tokio::spawn(reach::follow(server));
    let ending = server.ended().await;
    // No door lets anybody in from here on.
    app.ending.send_replace(Some(ending));
    app.hub.lock().close();
    app.secrets.wipe();
    browser::stop(app).await;
    if ending == Ending::All {
        crate::turns::abandon(app);
        incognito::sweep(app);
        app.host.stop().await;
    }
    // Every connection holds on to this until it said goodbye.
    let _ = timeout(Duration::from_secs(1), app.ending.closed()).await;
    drop(here);
    log!(Info, "ended: {ending:?}");
    logs::close().await;
    Ok(ending)
}

/// What the answers of this core have that those of an older one did not.
fn features() -> Map<String, serde_json::Value> {
    [
        "threadSnapshots",
        "readingPages",
        "messagePositions",
        "deferredToolParts",
        "deferredThinking",
        "loadEvents",
        "listChanges",
        "threadListPages",
        "attachmentUploads",
        "browserStream",
        "catalogDrops",
        "chunkedUploads",
        "chunkedAnswers",
        "composerPersistence",
        "composerPages",
        "deviceKeys",
        "settingsHome",
        "botsHome",
        "botMove",
        "botMoveQueue",
        "botMoveBrain",
        "threadMachineMove",
        "messageSearch",
        "deviceProjects",
        "deviceAgentSettings",
        "boiteInstructions",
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
pub(crate) fn write_private(path: &Path, content: &[u8]) -> Result<()> {
    let draft = path.with_extension("new");
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&draft)?.write_all(content)?;
    Ok(fs::rename(&draft, path)?)
}

/// What the apps and the other machines call this one: as its owner named it, else as its host is called.
pub fn machine_name() -> String {
    let given = env::var("BOITE_MACHINE_NAME").unwrap_or_default();
    match given.trim() {
        "" => hostname(),
        given => given.chars().take(100).collect(),
    }
}

/// What the network calls this machine.
pub fn hostname() -> String {
    let name = env::var("COMPUTERNAME").ok().or_else(|| fs::read_to_string("/etc/hostname").ok());
    name.map_or_else(|| "this machine".into(), |name| name.trim().into())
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
            (_, path) if is_of_group(path) && policy::forbids(Rule::NetworkGroups) => {
                reply(StatusCode::FORBIDDEN, &json!({ "error": "forbidden" }))
            }
            (_, path) if path.starts_with(relay::ROUTE) => relay::answer(self, request, from, door).await,
            (_, path) if path.starts_with(browser::ROUTE) => {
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
        let busy =
            || self.app.read(|view| crate::turns::schedule(view)).is_ok_and(|schedule| !schedule.running.is_empty());
        if path == "/shutdown-if-idle" && busy() {
            return reply(StatusCode::CONFLICT, &json!({ "error": "An agent is running." }));
        }
        self.app.ending.send_replace(Some(if path == "/shutdown" { Ending::All } else { Ending::Core }));
        reply(StatusCode::ACCEPTED, &json!({ "ok": true, "pid": self.info.pid }))
    }

    /// Takes the same time however much of the token is right.
    fn is_owner(&self, token: &str) -> bool {
        token.len() == self.token.len()
            && token.bytes().zip(self.token.bytes()).fold(0, |wrong, (a, b)| wrong | (a ^ b)) == 0
    }

    /// Where a request really comes from: `None` for this machine. What Tailscale or another program passes on
    /// arrives from here as well, but asks for another host, or says from whom in the last word of a header.
    fn origin(&self, headers: &HeaderMap, from: IpAddr) -> Option<IpAddr> {
        let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
        let host = text(HOST).unwrap_or_default();
        let name = host.rsplit_once(':').filter(|(_, port)| !port.contains(']')).map_or(host, |(name, _)| name);
        let passed = text(HeaderName::from_static("x-forwarded-for"));
        match from.to_canonical() {
            from if !from.is_loopback() => Some(from),
            _ if LOOPBACK.contains(&name) && passed.is_none() => None,
            from => Some(passed.and_then(|passed| passed.rsplit(',').next()?.trim().parse().ok()).unwrap_or(from)),
        }
    }

    /// Whether nobody reads along on the way of a distant client: a program of this machine, such as Tailscale, took
    /// it in over HTTPS. The page it opened says so, or the name it asked for, which is the public address.
    fn is_sealed(&self, headers: &HeaderMap, from: IpAddr) -> bool {
        let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
        let public = self.app.read(|view| settings(view)).ok().and_then(|settings| settings.public_url);
        let is_public = |site: String| public.as_ref().is_some_and(|own| own.0 == site);
        from.to_canonical().is_loopback()
            && (text(ORIGIN).is_some_and(|page| page.starts_with("https://") && !page.ends_with("tauri.localhost"))
                || text(HOST).is_some_and(|host| is_public(format!("https://{}", host.to_ascii_lowercase()))))
    }

    /// Whether a page that opens a connection is ours: a browser says which site it is on. Programs say nothing.
    fn trusts(&self, headers: &HeaderMap) -> bool {
        let Some(origin) = headers.get(ORIGIN) else { return true };
        let Ok(origin) = origin.to_str() else { return false };
        self.serves(origin) || self.app.read(|view| Ok(group::trusts(view, origin))).unwrap_or_default()
    }

    /// Whether a page of `origin` comes from this very machine or its app, as its owner has it.
    fn serves(&self, origin: &str) -> bool {
        if ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"].contains(&origin) {
            return true;
        }
        let reach = &self.app.reach;
        let here = |name: &str| {
            LOOPBACK.contains(&name) || reach.has(name) || reach.is_open() && name.eq_ignore_ascii_case(&hostname())
        };
        let port = format!(":{}", self.info.endpoint.port);
        let name = origin.strip_prefix("http://").and_then(|site| site.strip_suffix(&port));
        name.is_some_and(here)
            || self.app.read(|view| settings(view)).is_ok_and(|settings| {
                settings.public_url.is_some_and(|own| own.0 == origin)
                    || settings.browser_origins.0.iter().any(|own| own.0 == origin)
            })
    }

    /// Where a page of this very machine was opened, if it is an address that others may reach.
    fn page(&self, headers: &HeaderMap) -> Option<String> {
        let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
        let page = text(ORIGIN)?;
        let host = page.strip_prefix("https://").or_else(|| page.strip_prefix("http://"))?;
        let name = host.rsplit_once(':').filter(|(_, port)| !port.contains(']')).map_or(host, |(name, _)| name);
        (text(HOST) == Some(host) && !LOOPBACK.contains(&name) && self.serves(page)).then(|| page.into())
    }

    /// Who says hello, if they can prove it.
    fn whose(&self, hello: &Hello) -> Answer<Known> {
        match (&hello.grant, &hello.device, &hello.ticket, &hello.token) {
            (Some(grant), ..) => devices::admit(self.app, grant, hello),
            (_, Some(DeviceHello::Proof { id, at, nonce, sig }), ..) => {
                group::sign_in(self.app, id, *at, nonce, sig, &hello.client)
            }
            (_, _, Some(ticket), _) => group::enter(self.app, ticket, &hello.client),
            (.., Some(token)) => {
                let key = token::hash(token);
                match self.holder(&key)? {
                    Some(Caller::Paired(id, _)) => devices::came(self.app, id),
                    Some(caller) => Ok(Known::new(caller, key)),
                    None => Err(Error::Unauthorized("This token is not one of this core.".into())),
                }
            }
            _ => Err(Error::Invalid("hello takes a token, a grant, a ticket or the signature of a device".into())),
        }
    }

    /// Who is recognised by this [key](Known::key) at the moment.
    fn holder(&self, key: &str) -> Answer<Option<Caller>> {
        if key == token::hash(&self.token) {
            return Ok(Some(Caller::Owner));
        }
        self.app.read(|view| {
            let agent = view.one("SELECT id FROM runs WHERE token = ?1", [key])?;
            Ok(agent.map(Caller::Agent).or(devices::holder(view, key)?))
        })
    }

    fn welcome(&self, caller: Caller) -> Welcome {
        let (principal, thread_id) = match caller {
            Caller::Core | Caller::Owner | Caller::Paired(_, Role::Owner) => (Principal::Owner, None),
            Caller::Paired(_, Role::Device) => (Principal::Session, None),
            Caller::Agent(thread) => (Principal::Agent, Some(thread)),
        };
        let mut core = CoreInfo { now: Time::now(), ..self.info.clone() };
        if let Some(address) = self.app.reach.address() {
            core.endpoint.host = address.to_string();
        }
        Welcome { core, principal, thread_id, session: None, device: None }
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

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}

pub fn whole(content: impl Into<Bytes>) -> Body {
    Full::new(content.into()).map_err(|never| match never {}).boxed_unsync()
}

fn too_many() -> Response<Body> {
    reply(StatusCode::TOO_MANY_REQUESTS, &json!({ "error": "Too many attempts. Try again in a minute." }))
}

fn too_old() -> Response<Body> {
    reply(StatusCode::NOT_FOUND, &json!({ "error": "This link is too old." }))
}

pub fn reply(status: StatusCode, content: &impl Serialize) -> Response<Body> {
    let mut response = Response::new(whole(serde_json::to_vec(content).expect("an answer serialises")));
    *response.status_mut() = status;
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
