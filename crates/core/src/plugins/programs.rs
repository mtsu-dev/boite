//! What a plugin keeps running: the app it has on the desktop, or a service that nobody sees.
//!
//! Each has a task here, which starts it again after a crash, a little later each time, until it failed too often. The
//! host has the process, so it survives a crash of the core, and the next core starts it again with the token it has
//! by then.

use super::{
    access, brings,
    choices::{self, Choices, Runs},
    disk, gateway, shown,
};
use crate::{
    App,
    error::{Result, log, refuse},
};
use api::{
    Time,
    plugins::{AppKind, AppState, AppStatus, Control, ControlParams, GatewayState, Manifest},
};
use host::{Child, Host, Output, Spec};
use std::{collections::HashMap, env, time::Duration};
use tokio::{sync::watch, time::timeout};

/// How long it waits before it starts something again: agents may work through it, so the first time not at all. After the
/// last one it leaves it.
const AGAIN: [Duration; 3] = [Duration::ZERO, Duration::from_secs(10), Duration::from_secs(30)];
/// Crashes further apart than this are not one trouble.
const WINDOW: Duration = Duration::from_secs(5 * 60);
const GRACE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    App,
    Gateway,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Stopped,
    Starting,
    Running,
    /// Only a gateway: it finishes what it is asked before a newer one takes over.
    Updating,
    Crashed,
}

/// How one is doing.
#[derive(Default)]
pub struct Program {
    pub status: Status,
    pub pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub started_at: Option<Time>,
    pub version: Option<String>,
    /// Set to have its task end. The task has the other end until then.
    stop: Option<watch::Sender<bool>>,
}

pub type Programs = HashMap<(String, Part), Program>;

/// How a run came to its end by itself.
pub struct Ended {
    pub code: Option<i32>,
    /// What went wrong, for a gateway that said so.
    pub why: Option<String>,
}

/// Why this machine cannot show a window.
fn no_screen() -> Option<String> {
    let is_set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
    let has_screen = !cfg!(target_os = "linux") || is_set("DISPLAY") || is_set("WAYLAND_DISPLAY");
    let why = "This core runs without a desktop (neither DISPLAY nor WAYLAND_DISPLAY is set), so it cannot open the \
               app's window.";
    (!has_screen).then(|| why.into())
}

pub fn app_state(app: &'static App, manifest: &Manifest, chosen: &Choices) -> Option<AppState> {
    if !brings::has_app(manifest) {
        return None;
    }
    let is_service = brings::is_service(manifest);
    let Runs { enabled, autostart } = chosen.app;
    let state = app.plugins.lock();
    let of = (manifest.id.clone(), Part::App);
    let (none, screen) = (Program::default(), if is_service { None } else { no_screen() });
    let one = state.programs.get(&of).unwrap_or(&none);
    let status = match one.status {
        _ if screen.is_some() => AppStatus::Unavailable,
        Status::Stopped => AppStatus::Stopped,
        Status::Starting => AppStatus::Starting,
        Status::Running | Status::Updating => AppStatus::Running,
        Status::Crashed => AppStatus::Crashed,
    };
    Some(AppState {
        kind: if is_service { AppKind::Service } else { AppKind::Desktop },
        enabled,
        autostart,
        status,
        pid: one.pid,
        exit_code: one.exit_code,
        error: screen.or_else(|| one.error.clone()),
        started_at: one.started_at,
    })
}

pub fn gateway_state(app: &'static App, manifest: &Manifest, chosen: &Choices) -> Option<GatewayState> {
    let state = app.plugins.lock();
    let none = Program::default();
    let one = state.programs.get(&(manifest.id.clone(), Part::Gateway)).unwrap_or(&none);
    brings::has_gateway(manifest).then(|| gateway::state(app, &manifest.id, one, chosen))
}

/// Starts what starts with the core, or, after an install, what the owner left on.
pub fn resume(app: &'static App, id: &str, at_start: bool) -> Result<()> {
    let (Some(plugin), chosen) = (disk::look(app, id).installed(), choices::of(app, id)?) else { return Ok(()) };
    let wanted = |runs: Runs| !chosen.is_off && if at_start { runs.autostart } else { runs.enabled };
    if brings::has_app(&plugin.manifest) && wanted(chosen.app) {
        start(app, id, Part::App);
    }
    if brings::has_gateway(&plugin.manifest) && wanted(chosen.gateway) {
        start(app, id, Part::Gateway);
    }
    Ok(())
}

/// Starts one, unless it runs, or waits to be started again.
pub fn start(app: &'static App, id: &str, part: Part) {
    let stopped = {
        let programs = &mut app.plugins.lock().programs;
        let one = programs.entry((id.into(), part)).or_default();
        if one.stop.as_ref().is_some_and(|stop| !stop.is_closed()) {
            return;
        }
        let (stop, stopped) = watch::channel(false);
        *one = Program { status: Status::Starting, stop: Some(stop), exit_code: one.exit_code, ..Program::default() };
        stopped
    };
    let id = id.to_string();
    host::task::spawn(async move { keep(app, &id, part, stopped).await });
}

/// Stops one and waits until it is gone. Says whether it ran.
pub async fn stop(app: &'static App, id: &str, part: Part) -> bool {
    let of = (id.into(), part);
    let stop = app.plugins.lock().programs.get_mut(&of).and_then(|one| one.stop.take());
    let running = stop.filter(|stop| !stop.is_closed());
    let ran = running.is_some();
    if let Some(stop) = running {
        let _ = stop.send(true);
        stop.closed().await;
    }
    // One that had given up is down as its owner wants it, and has nothing to tell them any more.
    let has_crashed = app.plugins.lock().programs.get(&of).is_some_and(|one| one.status == Status::Crashed);
    if has_crashed {
        change(app, id, part, gone);
    }
    ran
}

fn gone(one: &mut Program) {
    *one = Program { exit_code: one.exit_code, stop: one.stop.take(), ..Program::default() };
}

/// Stops all of it, before its files go.
pub async fn forget(app: &'static App, id: &str) {
    for part in [Part::App, Part::Gateway] {
        stop(app, id, part).await;
        app.plugins.lock().programs.remove(&(id.into(), part));
    }
}

/// Changes what is shown of one, and tells everybody.
pub fn change(app: &'static App, id: &str, part: Part, change: impl FnOnce(&mut Program)) {
    if let Some(one) = app.plugins.lock().programs.get_mut(&(id.into(), part)) {
        change(one);
    }
    app.plugins.changed.notify_waiters();
    shown::tell(app, id);
}

/// Has one running until it ends well, fails too often or is stopped.
async fn keep(app: &'static App, id: &str, part: Part, mut stopped: watch::Receiver<bool>) {
    let mut crashes: Vec<Time> = vec![];
    loop {
        let ran = match part {
            Part::App => run(app, id, &mut stopped).await,
            Part::Gateway => gateway::run(app, id, &mut stopped).await,
        };
        let ended = match ran {
            // Whoever stopped it says so once it is gone.
            Ok(None) => break,
            Ok(Some(ended)) => ended,
            Err(error) => {
                let error = format!("{id} could not start: {}", error.problem().message);
                log!("{error}");
                change(app, id, part, |one| (one.status, one.error) = (Status::Crashed, Some(error)));
                return;
            }
        };
        let code = ended.code;
        change_quietly(app, id, part, code);
        if code == Some(0) && ended.why.is_none() {
            return change(app, id, part, |one| one.status = Status::Stopped);
        }
        let wait = again(&mut crashes, Time::now());
        let code = code.map_or_else(|| "none".into(), |code| code.to_string());
        let why = ended.why.unwrap_or_else(|| format!("{id} exited with code {code}"));
        let Some(wait) = wait else {
            let (times, minutes) = (crashes.len(), WINDOW.as_secs() / 60);
            let error = match part {
                Part::App => {
                    format!("{why} {times} times in {minutes} minutes; start it again from Settings > Plugins.")
                }
                Part::Gateway => {
                    format!(
                        "{why}; it failed {times} times in {minutes} minutes. Start it again from Settings > Plugins."
                    )
                }
            };
            log!("{error}");
            return change(app, id, part, |one| (one.status, one.error) = (Status::Crashed, Some(error)));
        };
        let later = if wait.is_zero() { String::new() } else { format!(" in {} s", wait.as_secs()) };
        let error = format!("{why}; starting it again{later}.");
        log!(Info, "{error}");
        change(app, id, part, |one| (one.status, one.error) = (Status::Starting, Some(error)));
        if timeout(wait, stopped.wait_for(|stop| *stop)).await.is_ok() {
            break;
        }
    }
    change(app, id, part, gone);
}

/// It failed now: how long to wait before it starts again, or that it has failed too often.
fn again(crashes: &mut Vec<Time>, now: Time) -> Option<Duration> {
    crashes.retain(|at| *at + WINDOW > now);
    crashes.push(now);
    AGAIN.get(crashes.len() - 1).copied()
}

/// It is gone, and what comes of that is told in a moment.
fn change_quietly(app: &'static App, id: &str, part: Part, code: Option<i32>) {
    if let Some(one) = app.plugins.lock().programs.get_mut(&(id.into(), part)) {
        *one = Program { exit_code: code, stop: one.stop.take(), ..Program::default() };
    }
}

/// Runs the app or the service once.
async fn run(app: &'static App, id: &str, stopped: &mut watch::Receiver<bool>) -> Result<Option<Ended>> {
    let Some(plugin) = disk::look(app, id).installed() else { refuse!("it is not installed.") };
    if let Some(why) = no_screen().filter(|_| !brings::is_service(&plugin.manifest)) {
        refuse!("{why}");
    }
    let Some(program) = plugin.program() else { refuse!("it has no program.") };
    let chosen = choices::of(app, id)?;
    let env = access::variables(app, &plugin, &chosen, None)?;
    let (program, args) = access::command(app, &program, vec![]).await?;
    let spec = Spec { program, args, env, cwd: plugin.folder.to_string_lossy().into(), ..Spec::default() };
    let child = app.host.spawn(Host::new_child()?, spec);
    // What it prints may hold a secret: nobody reads it.
    let ended = follow(app, (id, Part::App), child, stopped, |_, _| {}).await?;
    Ok(ended.map(|code| Ended { code, why: None }))
}

/// Waits until it is told to stop.
pub async fn told(stopped: &mut watch::Receiver<bool>) {
    let _ = stopped.wait_for(|stop| *stop).await;
}

/// Follows a process until it ends or is told to. The code it ended with is none after a signal, and all is none when it
/// was stopped here.
pub async fn follow(
    app: &'static App,
    (id, part): (&str, Part),
    mut child: Child,
    stopped: &mut watch::Receiver<bool>,
    mut heard: impl FnMut(&[u8], bool),
) -> Result<Option<Option<i32>>> {
    let mut is_stopping = false;
    loop {
        let output = tokio::select! {
            output = child.next() => output,
            () = told(stopped), if !is_stopping => {
                is_stopping = true;
                child.kill(GRACE);
                continue;
            }
        };
        match output {
            Output::Started { pid } => change(app, id, part, |one| {
                (one.pid, one.started_at, one.error) = (Some(pid), Some(Time::now()), None);
                if part == Part::App {
                    one.status = Status::Running;
                }
            }),
            Output::Wrote { at, bytes, .. } => {
                child.ack(at + bytes.len() as u64);
                heard(&bytes, false);
            }
            Output::Errors(bytes) => heard(&bytes, true),
            Output::Exited(exit) => {
                child.forget();
                return Ok((!is_stopping).then_some(exit.code));
            }
            Output::Lost(why) => refuse!("{why}"),
        }
    }
}

/// Starts or stops one for its owner, who then has it on or off.
pub async fn control(app: &'static App, part: Part, asked: ControlParams) -> Result<api::plugins::Plugin> {
    let ControlParams { id, action } = asked;
    shown::known(app, &id)?;
    let plugin = shown::usable(app, &id)?;
    let (is_there, what) = match part {
        Part::App => (brings::has_app(&plugin.manifest), "desktop app or service"),
        Part::Gateway => (brings::has_gateway(&plugin.manifest), "gateway"),
    };
    if !is_there {
        refuse!("{id} provides no {what}.");
    }
    let _held = super::hold::shared(app, &id)?;
    act(app, &id, part, action).await?;
    shown::state(app, &id)
}

/// One at a time for each program: two quick clicks cannot leave the choice of one and the process of the other.
pub async fn act(app: &'static App, id: &str, part: Part, action: Control) -> Result<()> {
    let _turn = app.repositories.lock(disk::folder(app, &format!("{id}.{part:?}"))).await;
    choices::change(app, id, |chosen| {
        let runs = if part == Part::App { &mut chosen.app } else { &mut chosen.gateway };
        runs.enabled = action != Control::Stop;
        Ok(())
    })?;
    if action != Control::Start {
        stop(app, id, part).await;
    }
    if action != Control::Stop {
        start(app, id, part);
        if part == Part::Gateway {
            gateway::settled(app, id).await;
        }
    }
    shown::tell(app, id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_fails_too_often_stays_down() {
        let (start, mut crashes) = (Time::now(), vec![]);
        let mut fails =
            |minutes: u64| again(&mut crashes, start + Duration::from_secs(60 * minutes)).map(|wait| wait.as_secs());
        assert_eq!([0, 1, 2].map(&mut fails), [Some(0), Some(10), Some(30)]);
        // The first one is forgotten after five minutes.
        assert_eq!([5, 6, 6].map(&mut fails), [Some(30), Some(30), None]);
    }
}
