//! One resolution of the core: adopt the one `core.json` names, stop one an
//! older install left running, or start this shell's own and wait for it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::health::{endpoint_of, health, probe, read_core_file, same_core, CoreFile, CoreStart, Probe};
use super::spawn::spawn_core;
use super::starting::{read_starting, STARTING_CAP};
use super::{CoreState, Resolved, HELD, POLL_INTERVAL};
use crate::shell_log::{self, Level};
use serde_json::json;
use crate::platform::{self, job};
use crate::resident;

/// The ready flag of a core this shell started earlier and that is still
/// running, so a new resolution waits on it rather than starting a second
/// core the data directory's lock would refuse. A core that has exited is
/// dropped here, after its exit status and last lines are logged.
fn running_child(state: &CoreState) -> Option<(u32, Arc<AtomicBool>)> {
    let mut guard = state.child.lock().ok()?;
    let polled = guard.as_mut()?.child.try_wait();
    let status = match polled {
        Ok(None) => return guard.as_ref().map(|spawned| (spawned.child.id(), spawned.ready.clone())),
        Ok(Some(status)) => Some(status),
        Err(error) => {
            // As before this log existed, the child counts as gone; the record says why.
            let pid = guard.as_ref().map(|spawned| spawned.child.id());
            shell_log::warn("core", "shell.core.wait-failed", format!("could not check whether the core is still running ({error}); starting another"), json!({ "pid": pid }));
            None
        }
    };
    let spawned = guard.take()?;
    drop(guard);
    if let Some(status) = status { log_exit(&spawned, status, "after it started serving"); }
    None
}

/// The `shell.core.exited` record: exit status, and the core's last lines
/// under `stderrTail`, which stays on this machine and is withheld from every
/// anonymized view. A clean exit (an update, "Stop this core") is lifecycle,
/// not a problem.
fn log_exit(spawned: &super::spawn::Spawned, status: std::process::ExitStatus, when: &str) {
    spawned.settle();
    let level = if status.success() { Level::Info } else { Level::Error };
    shell_log::log(level, "core", "shell.core.exited", format!("the core pid {} exited ({status}) {when}", spawned.child.id()), None,
        json!({ "pid": spawned.child.id(), "exitCode": status.code(), "stderrTail": stderr_tail(spawned) }));
}

/// The last 300 characters the core printed, for `data.stderrTail`; None when it printed nothing.
fn stderr_tail(spawned: &super::spawn::Spawned) -> Option<String> {
    let tail = spawned.output.tail().join(" | ");
    let cut = tail.char_indices().rev().nth(299).map_or(tail.as_str(), |(index, _)| &tail[index..]);
    if cut.is_empty() { None } else { Some(cut.to_string()) }
}

/// Why the core this shell started is gone, if it exited: its own reason, one
/// sentence the page shows as it is, else its exit status and the last lines
/// it printed. The log keeps both.
fn exited_early(state: &CoreState) -> Option<String> {
    let spawned = {
        let mut guard = state.child.lock().ok()?;
        let status = guard.as_mut()?.child.try_wait().ok()??;
        let spawned = guard.take()?;
        (spawned, status)
    };
    if let Ok(mut job) = state.job.lock() { job.take(); }
    let (spawned, status) = spawned;
    log_exit(&spawned, status, "before it was ready");
    let reason = spawned.output.tail().iter().rev().find_map(|line| line.strip_prefix("boite-core: ").map(str::to_owned));
    Some(reason.unwrap_or_else(|| format!("the core exited ({status}) before it was ready{}", spawned.output.quoted())))
}

fn adopt(state: &CoreState, core: &CoreFile) -> Resolved {
    let watched = core.pid.and_then(platform::process::Watched::open);
    if let Ok(mut adopted) = state.adopted.lock() { *adopted = watched; }
    shell_log::info("core", "shell.core.attached", format!("attached to the running core pid {} on port {}",
        core.pid.map(|pid| pid.to_string()).unwrap_or_else(|| "unknown".into()), core.port),
        json!({ "pid": core.pid, "port": core.port }));
    (endpoint_of(core), core.pid, core.start())
}

fn replace_stale(state: &CoreState, core: &CoreFile, version: &str) -> Result<(), String> {
    let launch = &state.launch;
    #[cfg(target_os = "linux")]
    let deployment = core.pid.and_then(|pid| super::appimage::running_deployment(&launch.directory, pid));
    shell_log::info("core", "shell.core.stale", format!("the running core is version {version} and this shell {}: stopping it", launch.version),
        json!({ "pid": core.pid, "coreVersion": version, "shellVersion": launch.version }));
    let _stopped = resident::stop_identified_core(core, &launch.directory.join("core.json"), resident::GRACE).map_err(|error| {
        format!("the core of version {version} an earlier install left running could not be stopped: {error}")
    })?;
    #[cfg(target_os = "linux")]
    if let (Some(_), Some(deployment)) = (_stopped, deployment) { let _ = std::fs::remove_dir_all(deployment); }
    Ok(())
}

/// Finds the core this shell talks to: the one `core.json` names when it runs
/// this shell's version, else one this shell starts. A core of another version
/// is the one an update or a reinstall left running: it is stopped first,
/// since it holds the data directory's lock and speaks an older protocol.
pub(super) fn resolve_core(state: &CoreState) -> Result<Resolved, String> {
    // A core adopted earlier is the one this resolution replaces: its handle
    // only kept its exited pid from being reused until now.
    if let Ok(mut adopted) = state.adopted.lock() { adopted.take(); }
    if state.held.load(Ordering::SeqCst) {
        return Err(HELD.to_string());
    }
    let launch = &state.launch;
    let binary = launch.binary();
    let file = launch.directory.join("core.json");

    // The run `core.json` described before this start: the wait below must
    // not take it for the core it is waiting on.
    let mut before = None;
    match read_core_file(&file) {
        Ok(Some(existing)) => {
            match probe(&existing, &launch.version, || binary.bundle_hash()) {
                Probe::Current => return Ok(adopt(state, &existing)),
                Probe::Stale(version) => replace_stale(state, &existing, &version)?,
                Probe::Absent => {}
            }
            before = Some(existing.identity());
        }
        Ok(None) => {}
        Err(error) => {
            eprintln!("[shell] {error}");
            shell_log::warn("core", "shell.core.file-unreadable", format!("core.json could not be read, so a core is started: {error}"), json!({}));
        }
    }

    // A core an earlier shell started, compacting its journal: it holds the
    // data directory's lock, so a second one would only fail. This resolution
    // waits on that run rather than on a child of its own. The handle opened
    // here is checked against the run `read_starting` named, since its pid
    // may have changed hands in between; on Windows it then keeps that pid
    // from naming another process, and elsewhere the start is checked again.
    let child = running_child(state);
    let foreign = match child {
        Some(_) => None,
        None => read_starting(&launch.directory).and_then(|starting| {
            let start = CoreStart { at: Some(starting.started_at), key: starting.start_key };
            let watched = platform::process::Watched::open(starting.pid)?;
            same_core(starting.pid, &start).then_some((starting.pid, start, watched))
        }),
    };
    if foreign.is_some() {
        if let Ok(mut slot) = state.slot.0.lock() {
            slot.announced = Some(Instant::now());
        }
    }
    let (expected_pid, ready) = match (child, &foreign) {
        (Some(child), _) => child,
        (None, Some((pid, _, _))) => (*pid, Arc::new(AtomicBool::new(false))),
        (None, None) => {
            // Asked again here: stopping an older core above takes seconds.
            if state.held.load(Ordering::SeqCst) {
                return Err(HELD.to_string());
            }
            let (spawned, job) = spawn_core(launch).inspect_err(|error| {
                shell_log::error("core", "shell.core.spawn-failed", format!("the core could not be started: {error}"), json!({}));
            })?;
            shell_log::info("core", "shell.core.spawned", format!("started the core as pid {} ({})", spawned.child.id(),
                if launch.resident { "resident, it outlives this window" } else { "owned, it stops with this window" }),
                json!({ "pid": spawned.child.id(), "resident": launch.resident }));
            let child = (spawned.child.id(), spawned.ready.clone());
            if let Ok(mut guard) = state.child.lock() { *guard = Some(spawned); }
            if let Ok(mut guard) = state.job.lock() { *guard = job; }
            child
        }
    };

    let started = Instant::now();
    let mut announced = started;
    loop {
        if let Some(reason) = exited_early(state) {
            return Err(reason);
        }
        if launch.resident || ready.load(Ordering::Acquire) || started.elapsed() > Duration::from_secs(1) {
            if let Ok(Some(found)) = read_core_file(&file) {
                let fresh = before != Some(found.identity());
                let matches_expected = |pid: &u32| fresh && *pid == expected_pid
                    && same_core(*pid, &found.start())
                    && foreign.as_ref().is_none_or(|(_, start, _)| same_core(*pid, start));
                if let Some(pid) = found.pid.filter(matches_expected) {
                    if foreign.is_some() {
                        match probe(&found, &launch.version, || binary.bundle_hash()) {
                            Probe::Current => return Ok(adopt(state, &found)),
                            Probe::Stale(version) => {
                                replace_stale(state, &found, &version)?;
                                return resolve_core(state);
                            }
                            Probe::Absent => {}
                        }
                    // Our own command may be a fixture or a developer override.
                    } else if health(found.port, pid).is_some() {
                        let took = started.elapsed();
                        shell_log::timed(Level::Info, "core", "shell.core.ready",
                            format!("the core pid {pid} answered on port {} after {} ms", found.port, took.as_millis()),
                            took, json!({ "pid": pid, "port": found.port }));
                        return Ok((endpoint_of(&found), Some(pid), found.start()));
                    }
                }
            }
        }
        // That earlier shell's core exited without serving, its pid gone or
        // now another process's: nothing holds the lock, so this resolution
        // starts its own rather than wait out the timeout, and callers wait a
        // whole patience for it from here.
        if let Some((pid, start, watched)) = &foreign {
            if watched.exited_within(Duration::ZERO) || (cfg!(not(windows)) && !same_core(*pid, start)) {
                shell_log::warn("core", "shell.core.compactor-exited", format!("the core pid {pid} exited while it compacted the journal; starting another"), json!({ "pid": pid }));
                if let Ok(mut slot) = state.slot.0.lock() {
                    slot.announced = Some(Instant::now());
                }
                return resolve_core(state);
            }
        }
        // Past the timeout while the core says it is still at work before
        // serving, and for a whole timeout after it last said so: once that
        // work ends it still opens its journal before it writes `core.json`.
        if started.elapsed() >= launch.timeout {
            if started.elapsed() < STARTING_CAP && read_starting(&launch.directory).is_some() {
                announced = Instant::now();
                if let Ok(mut slot) = state.slot.0.lock() {
                    slot.announced = Some(announced);
                }
            }
            if announced.elapsed() >= launch.timeout {
                break;
            }
        }
        std::thread::sleep(POLL_INTERVAL);
    }

    // A slow resident core is left to finish: killing it would only make the
    // next try start from nothing again. That next try adopts it.
    if launch.resident && running_child(state).is_some() {
        shell_log::error("core", "shell.core.timeout", format!("the resident core has not answered within {} s and is left starting", launch.timeout.as_secs()),
            json!({ "timeoutMs": launch.timeout.as_millis() as u64, "resident": true }));
        return Err(format!(
            "the core has not answered within {} s; it is still starting, and trying again picks it up",
            launch.timeout.as_secs()
        ));
    }
    // What the stopped core printed goes in the record too: the error string is all the user sees.
    // A core already gone (its exit is logged where it was found) had nothing left to stop.
    let (output, tail, stopped) = match state.child.lock().ok().and_then(|mut guard| guard.take()) {
        Some(mut spawned) => {
            job::stop_core(&mut spawned.child);
            spawned.settle();
            (spawned.output.quoted(), stderr_tail(&spawned), true)
        }
        None => (String::new(), None, false),
    };
    if let Ok(mut guard) = state.job.lock() { drop(guard.take()); }
    shell_log::error("core", "shell.core.timeout",
        format!("the core did not answer /health within {} s{}", launch.timeout.as_secs(), if stopped { " and was stopped" } else { "; it had already exited" }),
        json!({ "timeoutMs": launch.timeout.as_millis() as u64, "resident": launch.resident, "stopped": stopped, "stderrTail": tail }));
    Err(format!(
        "the core did not write {} and answer /health within {} s{output}",
        file.display(),
        launch.timeout.as_secs()
    ))
}
