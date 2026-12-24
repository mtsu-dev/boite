//! The gateway that a plugin brings, such as Douane: a server of this machine that answers the agents with the accounts
//! it holds. It keeps its own data beside ours, which no update and no uninstall touches.
//!
//! It is up once it says that it is. Agents go on with it while the core restarts, so the next core takes it back
//! instead of starting another. A newer version lets the one before it finish what it was asked, and has to answer
//! before that one is let go.

use super::{
    access, brings,
    choices::{self, Choices},
    disk::{self, Installed, Swap},
    programs::{self, Ended, Part, Program, Status, follow},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    gateway::local,
    web,
};
use api::plugins::{GatewayState, GatewayStatus, Manifest};
use host::{Child, ChildId, Host, Spec};
use hyper::Request;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    pin::pin,
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{Instant, sleep, timeout},
};

/// The one that serves the agents of this machine, and whose port the settings follow.
pub const DOUANE: &str = "douane";
/// The port of Douane, for the first who asks.
const PORT: u16 = 8787;
/// How long it may take to answer.
const PATIENCE: Duration = Duration::from_secs(30);
const PACE: Duration = Duration::from_millis(100);
/// How long an update waits for the requests under way.
const DRAIN: Duration = Duration::from_secs(5 * 60);
const FIRST: &str = "# Written by Boite for the gateway it runs on this machine. Boite only rewrites `listen`.\n";

/// The process that runs, for the core that comes after this one.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Left {
    child: ChildId,
    version: String,
}

pub fn port(chosen: &Choices) -> u16 {
    chosen.port.unwrap_or(PORT)
}

pub fn folder(app: &'static App, id: &str) -> PathBuf {
    app.dir.join(place(id))
}

/// Where that is in the data folder.
pub fn place(id: &str) -> PathBuf {
    if id == DOUANE { id.into() } else { Path::new("gateways").join(id) }
}

pub fn state(app: &'static App, id: &str, one: &Program, chosen: &Choices) -> GatewayState {
    GatewayState {
        enabled: chosen.gateway.enabled,
        autostart: chosen.gateway.autostart,
        status: match one.status {
            Status::Stopped => GatewayStatus::Stopped,
            Status::Starting => GatewayStatus::Starting,
            Status::Running => GatewayStatus::Running,
            Status::Updating => GatewayStatus::Updating,
            Status::Crashed => GatewayStatus::Crashed,
        },
        port: port(chosen),
        version: one.version.clone(),
        pid: one.pid,
        exit_code: one.exit_code,
        error: one.error.clone(),
        started_at: one.started_at,
        data_dir: folder(app, id).to_string_lossy().into(),
    }
}

/// Whether it answers.
pub fn runs(app: &'static App, id: &str) -> bool {
    is(app, id, Status::Running)
}

fn is(app: &'static App, id: &str, status: Status) -> bool {
    let state = app.plugins.lock();
    state.programs.get(&(id.into(), Part::Gateway)).is_some_and(|one| one.status == status)
}

/// Runs it once.
pub async fn run(app: &'static App, id: &str, stopped: &mut watch::Receiver<bool>) -> Result<Option<Ended>> {
    let Some(plugin) = disk::look(app, id).installed() else { refuse!("it is not installed.") };
    let left = app.plugins.lock().left.remove(id);
    let child = match left {
        Some((child, pid, version)) => {
            programs::change(app, id, Part::Gateway, |one| (one.pid, one.version) = (Some(pid), Some(version)));
            child
        }
        None => start(app, &plugin).await?,
    };
    let port = port(&choices::of(app, id)?);
    let said = Mutex::new(Said::default());
    let (end, mut told) = watch::channel(false);
    let mut following =
        pin!(follow(app, (id, Part::Gateway), child, &mut told, |bytes, _| said.lock().hear(id, bytes)));
    let mut answer = pin!(answers(id, port));
    let (mut is_up, mut is_stopping, mut why) = (false, false, None);
    let code = loop {
        tokio::select! {
            code = &mut following => break code,
            () = programs::told(stopped), if !is_stopping => {
                is_stopping = true;
                let _ = end.send(true);
            }
            up = &mut answer, if !is_up && !is_stopping && why.is_none() => match up {
                Ok(version) => {
                    is_up = true;
                    if id == DOUANE {
                        local::ready(app).await;
                    }
                    log!(Info, "{id} {} listens on 127.0.0.1:{port}", version.as_deref().unwrap_or_default());
                    programs::change(app, id, Part::Gateway, |one| {
                        (one.status, one.error, one.version) = (Status::Running, None, version);
                    });
                }
                Err(error) => {
                    why = Some(error);
                    let _ = end.send(true);
                }
            }
        }
    }?;
    choices::change(app, id, |chosen| {
        chosen.left = None;
        Ok(())
    })?;
    if is_stopping {
        return Ok(None);
    }
    let code = code.flatten();
    // One that ends well meant to, and stays down.
    let why = why.or_else(|| {
        let code = code.map_or_else(|| "none".into(), |code| code.to_string());
        let last = said.lock().error.take().map(|error| format!(" ({error})")).unwrap_or_default();
        (code != "0").then(|| format!("{id} exited with code {code}{last}"))
    });
    Ok(Some(Ended { code, why }))
}

async fn start(app: &'static App, plugin: &Installed) -> Result<Child> {
    let id = &plugin.manifest.id;
    let own = env::var_os("BOITE_DOUANE_BINARY").filter(|file| id == DOUANE && !file.is_empty());
    let Some(program) = own.map(PathBuf::from).or_else(|| plugin.program()) else { refuse!("it has no program.") };
    let (folder, port) = (folder(app, id), choose_port(app, id)?);
    let config = folder.join(config(&plugin.manifest));
    fs::create_dir_all(folder.join("auth"))?;
    configure(&config, port)?;
    let args = vec!["--config".into(), config.to_string_lossy().into_owned()];
    let (program, args) = access::command(app, &program, args).await?;
    let cwd = folder.to_string_lossy().into_owned();
    let child = Host::new_child()?;
    // Before it runs, or a core that fell in between would leave one that nobody knows.
    choices::change(app, id, |chosen| {
        chosen.left = Some(Left { child, version: plugin.manifest.version.clone() });
        Ok(())
    })?;
    Ok(app.host.spawn(child, Spec { program, args, env: access::without_core(), cwd, ..Spec::default() }))
}

fn config(manifest: &Manifest) -> String {
    format!("{}.toml", manifest.executable.as_deref().unwrap_or(&manifest.id))
}

/// The one it had while that is free, for agents and programs of the owner know it.
fn choose_port(app: &'static App, id: &str) -> Result<u16> {
    let is_free = |port: &u16| TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).is_ok();
    let before = port(&choices::of(app, id)?);
    let port = match [before, PORT].into_iter().find(is_free) {
        Some(port) => port,
        None => TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port(),
    };
    if port != before {
        log!(Info, "{id}: port {before} is taken; it listens on {port}");
    }
    choices::change(app, id, |chosen| {
        chosen.port = Some(port);
        Ok(())
    })?;
    if id == DOUANE {
        app.write(|tx| local::follow(tx, port))?;
    }
    Ok(port)
}

/// Says where it listens. The rest of the file is its own, which it writes too.
fn configure(file: &Path, port: u16) -> Result<()> {
    let listen = format!("listen = \"127.0.0.1:{port}\"");
    let Ok(text) = fs::read_to_string(file) else {
        let text = format!("{FIRST}[server]\n{listen}\nauth_dir = \"auth\"\ndatabase = \"douane.sqlite\"\n");
        return Ok(fs::write(file, text)?);
    };
    let is_listen = |line: &str| line.strip_prefix("listen").is_some_and(|rest| rest.trim_start().starts_with('='));
    let mut lines: Vec<_> = text.lines().map(String::from).collect();
    if let Some(line) = lines.iter_mut().find(|line| is_listen(line)) {
        *line = listen;
    } else if let Some(server) = lines.iter().position(|line| line.trim_end() == "[server]") {
        lines.insert(server + 1, listen);
    }
    let next = lines.join("\n") + "\n";
    if next != text {
        fs::write(file, next)?;
    }
    Ok(())
}

/// Asks a page of the gateway of this machine. `None` is an answer that says nothing of use, or none at all.
async fn page(port: u16, page: &str, limit: Duration) -> Option<Value> {
    let request = Request::get(format!("http://127.0.0.1:{port}{page}")).body(vec![]).ok()?;
    let answer = web::member(request, limit, 1 << 20).await.ok()?;
    answer.status().is_success().then(|| serde_json::from_slice(answer.body()).ok()).flatten()
}

/// Waits until it says that it is well, and gives its version if it says one.
async fn answers(id: &str, port: u16) -> Result<Option<String>, String> {
    let up = async {
        loop {
            let said = page(port, "/health", Duration::from_secs(2)).await.unwrap_or_default();
            if said["status"] == "ok" {
                let version = said["version"].as_str().filter(|version| !version.is_empty());
                return version.map(|version| version.chars().take(80).collect());
            }
            sleep(PACE).await;
        }
    };
    timeout(PATIENCE, up).await.map_err(|_| format!("{id} did not answer /health within {} s", PATIENCE.as_secs()))
}

/// What it printed that was not whole yet, and the last line that told of an error.
#[derive(Default)]
struct Said {
    line: Vec<u8>,
    error: Option<String>,
}

impl Said {
    /// Its lines go in our log, for nobody sees it.
    fn hear(&mut self, id: &str, bytes: &[u8]) {
        const LONGEST: usize = 500;
        for byte in bytes {
            if *byte != b'\n' {
                self.line.truncate(8 * LONGEST);
                self.line.push(*byte);
                continue;
            }
            let line = crate::accounts::logins::plain(&String::from_utf8_lossy(&std::mem::take(&mut self.line)));
            let line: String = line.trim().chars().take(LONGEST).collect();
            if line.is_empty() {
                continue;
            }
            if line.contains("ERROR") || line.starts_with("error:") {
                self.error = Some(line.chars().take(300).collect());
            }
            log!(Info, "{id}: {line}");
        }
    }
}

/// Waits until it is up, or has failed.
pub async fn settled(app: &'static App, id: &str) {
    let settled = async {
        loop {
            // Before looking, so that a change right after is heard.
            let mut changed = pin!(app.plugins.changed.notified());
            changed.as_mut().enable();
            let is_coming = {
                let state = app.plugins.lock();
                let one = state.programs.get(&(id.into(), Part::Gateway));
                one.is_some_and(|one| one.status == Status::Starting && one.error.is_none())
            };
            if !is_coming {
                return;
            }
            changed.await;
        }
    };
    let _ = timeout(PATIENCE + Duration::from_secs(20), settled).await;
}

/// Stops it once it finished what it was asked. Says whether it ran.
pub async fn drain(app: &'static App, id: &str, next: &str) -> bool {
    if runs(app, id) {
        programs::change(app, id, Part::Gateway, |one| {
            one.status = Status::Updating;
            one.error = Some(format!("{id} {next} starts once the requests in flight end"));
        });
        let Ok(chosen) = choices::of(app, id) else { return programs::stop(app, id, Part::Gateway).await };
        let since = Instant::now();
        while since.elapsed() < DRAIN && is(app, id, Status::Updating) {
            let said = page(port(&chosen), "/admin/api/summary", Duration::from_secs(5)).await;
            // One that does not say it may be busy: so is one that wants a token for its management.
            if said.is_some_and(|said| said["in_flight"] == 0) {
                break;
            }
            sleep(Duration::from_secs(1)).await;
        }
    }
    programs::stop(app, id, Part::Gateway).await
}

/// Starts the version that just came. It takes the place of the one before it only if it answers.
pub async fn replace(app: &'static App, manifest: &Manifest, last: Option<&Installed>, swap: Swap) -> Result<()> {
    let id = &manifest.id;
    if let Some(last) = last.filter(|last| config(&last.manifest) != config(manifest)) {
        let folder = folder(app, id);
        let _ = fs::copy(folder.join(config(&last.manifest)), folder.join(config(manifest)));
    }
    let failed = async || {
        programs::start(app, id, Part::Gateway);
        settled(app, id).await;
        let state = app.plugins.lock();
        let one = state.programs.get(&(id.clone(), Part::Gateway));
        let is_up = one.is_some_and(|one| one.status == Status::Running);
        (!is_up).then(|| one.and_then(|one| one.error.clone()).unwrap_or_else(|| format!("{id} did not start")))
    };
    let Some(why) = failed().await else {
        swap.settle();
        return Ok(());
    };
    programs::stop(app, id, Part::Gateway).await;
    drop(swap);
    // It said that it would be started again, which it will not.
    let why = why.split("; starting it again").next().unwrap_or(&why).trim_end_matches('.');
    let Some(last) = last.filter(|last| brings::has_gateway(&last.manifest)) else {
        return Err(Error::Refused(format!("{why}.")));
    };
    let version = &last.manifest.version;
    Err(Error::Refused(match failed().await {
        None => format!("{why}. {id} {version} runs again."),
        Some(error) => format!("{why}. {id} {version} did not start again: {error}"),
    }))
}

/// Takes back those that the last core left. Gives the children that are none.
pub fn recover(app: &'static App, survivors: Vec<host::Status>) -> Result<Vec<host::Status>> {
    let mut rest = vec![];
    let mut all: Vec<_> = disk::ids(app).into_iter().collect();
    all.retain(|id| choices::of(app, id).is_ok_and(|chosen| chosen.left.is_some()));
    for status in survivors {
        let of = |id: &&String| {
            choices::of(app, id).ok().and_then(|chosen| chosen.left).filter(|left| left.child == status.child)
        };
        match all.iter().find_map(|id| Some((id, of(&id)?))).filter(|_| status.exit.is_none()) {
            Some((id, left)) => {
                let child = app.host.adopt(left.child, 0, status.received);
                app.plugins.lock().left.insert(id.clone(), (child, status.pid, left.version));
            }
            None => rest.push(status),
        }
    }
    Ok(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_where_it_listens_is_ours_to_write() {
        let file = env::temp_dir().join(format!("boite-gateway-{}.toml", std::process::id()));
        configure(&file, 8787).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(text.lines().nth(2), Some("listen = \"127.0.0.1:8787\""), "{text}");
        fs::write(&file, "[other]\nlistener = 1\n[server]\nlisten=\"x\"\n# mine\n").unwrap();
        configure(&file, 9).unwrap();
        let own = "[other]\nlistener = 1\n[server]\nlisten = \"127.0.0.1:9\"\n# mine\n";
        assert_eq!(fs::read_to_string(&file).unwrap(), own);
        fs::write(&file, "[server]\nauth_dir = \"a\"\n").unwrap();
        configure(&file, 9).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "[server]\nlisten = \"127.0.0.1:9\"\nauth_dir = \"a\"\n");
        fs::remove_file(file).unwrap();
    }
}
