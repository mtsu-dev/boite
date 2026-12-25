//! The fleet of this machine: the socket where it takes what other machines bring, and its program.

use super::wire::{Fault, NO_FLEET};
use crate::App;
use host::{Host, Output, Spec, Stream};
use std::{env, path::PathBuf, time::Duration};
use tokio::time::timeout;

/// Where it listens as a service of the system.
const OF_SYSTEM: &str = "/run/fleet/link.sock";
/// The socket to use and nothing else, for a fleet elsewhere and for tests. Empty, this machine has none.
const NAMED: &str = "BOITE_FLEET_LINK";
/// How long it has to start.
const STARTS: Duration = Duration::from_secs(20);

fn named() -> Option<PathBuf> {
    env::var_os(NAMED).map(PathBuf::from)
}

/// Those that may be there, the one of the system first.
fn sockets() -> Vec<PathBuf> {
    if let Some(named) = named() {
        return vec![named];
    }
    // The fleet adds its own name to both, so without the first it is `~/.cache/fleet/fleet`.
    let own = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let own = own.or_else(|| Some(env::home_dir()?.join(".cache/fleet")));
    [Some(OF_SYSTEM.into()), own.map(|own| own.join("fleet/link.sock"))].into_iter().flatten().collect()
}

fn program() -> Option<PathBuf> {
    if named().is_some() { None } else { host::locate("fleet") }
}

/// Whether this machine has one. Only Linux does.
pub fn is_here() -> bool {
    cfg!(target_os = "linux") && (sockets().iter().any(|socket| socket.exists()) || program().is_some())
}

/// The program that says what the fleet does, for whoever looks.
pub fn eyes() -> Option<PathBuf> {
    let is_none = !cfg!(target_os = "linux") || named().is_some_and(|named| named.as_os_str().is_empty());
    if is_none { None } else { host::locate("fleet") }
}

/// A connection to it, which is started when only its program is there.
pub async fn join(app: &'static App) -> Result<Stream, Fault> {
    let mut why = None;
    for socket in sockets() {
        match host::dial(&socket).await {
            Ok(stream) => return Ok(stream),
            Err(error) if socket.exists() => why = Some(format!("{}: {error}", socket.display())),
            Err(_) => {}
        }
    }
    let Some(program) = program() else {
        return Err(why.map_or_else(|| Fault::new(NO_FLEET, "This machine has no fleet."), Fault::away));
    };
    timeout(STARTS, start(app, program))
        .await
        .map_err(|_| Fault::away("The fleet of that machine did not start in time."))??;
    let mut last = why;
    for socket in sockets() {
        match host::dial(&socket).await {
            Ok(stream) => return Ok(stream),
            Err(error) => last = Some(format!("{}: {error}", socket.display())),
        }
    }
    Err(Fault::away(format!("The fleet of that machine does not answer: {}", last.unwrap_or_default())))
}

/// `fleet link` starts the fleet, and ends at once for want of anything to say to it.
async fn start(app: &App, program: PathBuf) -> Result<(), Fault> {
    let failed = |why: String| Fault::away(format!("The fleet of that machine did not start: {why}"));
    let cwd = env::home_dir().unwrap_or_else(|| "/".into()).to_string_lossy().into_owned();
    let program = program.to_string_lossy().into_owned();
    let child = Host::new_child().map_err(|error| failed(error.to_string()))?;
    let mut child = app.host.spawn(child, Spec { program, args: vec!["link".into()], cwd, ..Spec::default() });
    child.close_input();
    let mut errors = Vec::new();
    loop {
        match child.next().await {
            Output::Errors(bytes) => errors.extend_from_slice(&bytes[..bytes.len().min(4096)]),
            Output::Exited(exit) => {
                child.forget();
                let said = String::from_utf8_lossy(&errors);
                let last = said.lines().rfind(|line| !line.trim().is_empty()).unwrap_or("it said nothing");
                return if exit.code == Some(0) { Ok(()) } else { Err(failed(last.trim().into())) };
            }
            Output::Lost(why) => {
                child.forget();
                return Err(failed(why));
            }
            Output::Started { .. } | Output::Wrote { .. } => {}
        }
    }
}
