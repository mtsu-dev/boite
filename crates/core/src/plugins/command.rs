//! `boite <name> ...` for a name that a plugin brings: its program runs in the folder of whoever called, with the token
//! of the plugin, and what it said comes back.

use super::{access, adds, brings, choices, disk::Installed, hold, manifest::is_name, shown};
use crate::{
    App, Caller,
    error::{Error, Result, refuse},
    router::Ctx,
};
use api::plugins::{Ran, RunParams};
use host::Captured;
use serde_json::json;
use std::{path::Path, time::Duration};
use tokio::process::Command;

const LIMIT: Duration = Duration::from_secs(10 * 60);
/// Of each of its two outputs.
const MOST: usize = 1 << 20;
const ARGS: usize = 256;
const LONGEST: usize = 32 << 10;
/// What the name of a command must be.
pub const NAMED: &str = "plugin command name must be lowercase words joined by hyphens";
/// What a shell says of a command that ran out of time.
const TOO_LONG: i32 = 124;

pub async fn run(Ctx { app, caller, .. }: Ctx, asked: RunParams) -> Result<Ran> {
    let RunParams { thread_id, name, args, cwd } = asked;
    let thread = if let Caller::Agent(own) = caller { Some(own) } else { thread_id };
    if !is_name(&name) {
        return Err(unknown(NAMED.into(), "a command an installed plugin provides"));
    }
    if args.len() > ARGS || args.iter().any(|arg| arg.len() > LONGEST || arg.contains('\0')) {
        let most = format!("plugin command args must be at most {ARGS} strings of at most 32 KB, no NUL");
        return Err(Error::Wrong(most, json!({ "field": "args" })));
    }
    if !Path::new(&cwd).is_absolute() || !Path::new(&cwd).is_dir() {
        let expected = "plugin command cwd must be an absolute path to an existing directory";
        let data = json!({ "field": "cwd", "expected": "an absolute directory" });
        return Err(Error::Wrong(format!("{expected}, got {}", json!(cwd)), data));
    }
    let id = whose(app, &name)?;
    let plugin = shown::usable(app, &id)?;
    let Some(program) = plugin.program() else { refuse!("{id} provides {name} but ships no executable.") };
    let _held = hold::shared(app, &id)?;
    let env = access::variables(app, &plugin, &choices::of(app, &id)?, thread)?;
    let args = [vec![name.clone()], args].concat();
    let ran = execute(app, &id, &program, args, (env, Path::new(&cwd)), (LIMIT, MOST)).await?;
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    let mut stderr = text(ran.stderr);
    let exit_code = match ran.status {
        Some(status) => status.code().unwrap_or(1),
        None => {
            stderr += &format!("\nboite: {name} was stopped after {} minutes.\n", LIMIT.as_secs() / 60);
            TOO_LONG
        }
    };
    Ok(Ran { exit_code, stdout: text(ran.stdout), stderr, truncated: ran.is_cut })
}

fn whose(app: &'static App, name: &str) -> Result<String> {
    let all: Vec<Installed> = app.read(|view| adds::active(app, view))?;
    let commands = |plugin: &Installed| brings::adds(&plugin.manifest).commands;
    if let Some(plugin) = all.iter().find(|plugin| commands(plugin).iter().any(|own| own == name)) {
        return Ok(plugin.manifest.id.clone());
    }
    let known: Vec<_> = all.iter().flat_map(commands).collect();
    let (known, expected) = match known.join(", ") {
        known if known.is_empty() => ("none".into(), "no installed plugin provides a command".into()),
        known => (known.clone(), format!("one of {known}")),
    };
    let text =
        format!("boite {name} is no boite command and no installed plugin provides it; plugin commands: {known}");
    Err(unknown(text, &expected))
}

/// `boite` then says that the word means nothing.
fn unknown(why: String, expected: &str) -> Error {
    Error::Wrong(why, json!({ "field": "name", "expected": expected }))
}

/// Runs a program of a plugin to its end, unless the plugin is turned off meanwhile.
pub async fn execute(
    app: &'static App,
    id: &str,
    program: &Path,
    args: Vec<String>,
    (env, cwd): (access::Variables, &Path),
    (limit, most): (Duration, usize),
) -> Result<Captured> {
    let off = app.plugins.lock().off.entry(id.into()).or_default().clone();
    let off = off.notified();
    let (program, args) = access::command(app, program, args).await?;
    let mut command = Command::new(program);
    command.args(args).current_dir(cwd);
    for (name, value) in env {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    tokio::select! {
        ran = host::capture(command, &[], limit, most, || {}) => match ran {
            Ok(ran) => Ok(ran),
            Err(error) => refuse!("{id} could not start: {error:#}"),
        },
        () = off => refuse!("{id} was turned off."),
    }
}
