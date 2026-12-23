//! The person's own agents: a file each in the `providers` folder, which they write or which Boite writes for a
//! command that speaks ACP.

use super::{file, reload};
use crate::{
    App,
    disk::{write_private, write_whole},
    error::{Error, Result, log, refuse},
    router::Ctx,
    token, words,
};
use api::{
    installs::ProviderParams,
    providers::{Added, Listing, LocalAgent},
};
use serde_json::json;
use std::{
    env, fs,
    path::{MAIN_SEPARATOR, Path, PathBuf},
};
use tokio::task::spawn_blocking;

fn folder(app: &App) -> PathBuf {
    app.dir.join("providers")
}

/// What only this installation knows, so that nothing told of a file says what is in it.
pub fn key(app: &App) -> String {
    let path = app.dir.join("descriptor-revision.key");
    let kept = fs::read_to_string(&path).unwrap_or_default();
    if file::is_digest(kept.trim()) {
        return kept.trim().into();
    }
    let key = token::hash(token::new());
    if let Err(error) = write_private(&path, key.as_bytes()) {
        log!("{} cannot be kept, so the clients read the models again after each start: {error}", path.display());
    }
    key
}

/// Each file there, with its text, by name.
pub fn files(app: &App) -> impl Iterator<Item = (PathBuf, String)> + use<> {
    let all = fs::read_dir(folder(app)).into_iter().flatten().flatten().map(|file| file.path());
    let mut all: Vec<_> = all.filter(|path| path.extension().is_some_and(|ending| ending == "json")).collect();
    all.sort();
    all.into_iter().map(|path| {
        // One that cannot be read is refused like one that says nothing.
        let text = fs::read_to_string(&path).unwrap_or_default();
        (path, text)
    })
}

pub async fn add(ctx: Ctx, asked: LocalAgent) -> Result<Added> {
    let agent = checked(asked)?;
    spawn_blocking(move || {
        let id = id(&agent.name);
        let path = folder(ctx.app).join(format!("{id}.json"));
        if ctx.app.providers.get(&id).is_ok() || path.exists() {
            let data = json!({ "field": "name", "providerId": id, "expected": "a name no other agent has" });
            return Err(Error::Wrong(
                format!("There already is an agent with the id {id}: choose another name."),
                data,
            ));
        }
        write_whole(&path, describe(&id, &agent))?;
        let Listing { loaded, rejected } = reload(ctx.app)?;
        Ok(Added { provider_id: id, loaded, rejected })
    })
    .await?
}

/// The file goes, and its agent with it. Its accounts and its conversations stay, for the day it comes back.
pub async fn remove(ctx: Ctx, asked: ProviderParams) -> Result<Listing> {
    spawn_blocking(move || {
        let provider = ctx.app.providers.get(&asked.provider_id)?;
        let Some(path) = &provider.own else {
            refuse!(
                { "field": "providerId", "providerId": provider.id },
                "{} comes with Boite and cannot be removed. Turn it off instead.", provider.name
            );
        };
        let busy = "SELECT 1 FROM turns WHERE (status = 'queued' OR status = 'running')
                    AND provider = ?1 LIMIT 1";
        if ctx.app.read(|view| view.one::<i64>(busy, [&provider.id]))?.is_some() {
            refuse!("{} is still at work. Stop it first.", provider.name);
        }
        fs::remove_file(path)?;
        reload(ctx.app)
    })
    .await?
}

fn checked(asked: LocalAgent) -> Result<LocalAgent> {
    let invalid = |field: &str, expected: &str| Err(Error::Invalid(format!("{field} must be {expected}.")));
    let is_line = |text: &str| !text.is_empty() && !text.contains(['\0', '\r', '\n']);
    let LocalAgent { name, command, args, env } = asked;
    let (name, command) = (name.trim().to_string(), command.trim().to_string());
    if !(1..=60).contains(&name.chars().count()) || name.contains(char::is_control) {
        return invalid("name", "1 to 60 characters that can be read");
    }
    let is_path = command.contains(['/', MAIN_SEPARATOR]);
    if !is_line(&command) || is_path && !Path::new(&command).is_absolute() {
        return invalid("command", "the name of a program in PATH, or an absolute path");
    }
    let found = if is_path {
        Path::new(&command).is_file().then_some(()).ok_or(None)
    } else {
        host::locate_program(&command).map(drop)
    };
    if let Err(script) = found {
        let why = match script {
            Some(script) => {
                let script = script.display();
                format!("{command} on PATH is the launcher script {script}: enter the program it starts.")
            }
            None => format!("Boite cannot find {command} on this machine."),
        };
        return Err(Error::Wrong(why, json!({ "field": "command", "expected": "a program of this machine" })));
    }
    if let Some(at) = args.iter().position(|arg| !is_line(arg)) {
        return invalid(&format!("args[{at}]"), "a text of one line that is not empty");
    }
    let is_name = |name: &str| {
        !name.starts_with(|first: char| first.is_ascii_digit())
            // An object of a script loses it.
            && !["", "__proto__"].contains(&name)
            && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    };
    if let Some(name) = env.keys().find(|name| !is_name(name)) {
        let (field, expected) =
            (format!("env.{name}"), "a name of letters, digits and _, which does not start with a digit");
        return Err(Error::Wrong(
            format!("{field}: expected {expected}"),
            json!({ "field": field, "expected": expected }),
        ));
    }
    if let Some((name, _)) = env.iter().find(|(_, value)| value.is_empty() || value.contains('\0')) {
        return invalid(&format!("env.{name}"), "a text that is not empty");
    }
    Ok(LocalAgent { name, command, args, env })
}

/// The letters and digits of a name, or a random id for a name that has none.
fn id(name: &str) -> String {
    let words = name.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let id = words::start(&words.collect::<Vec<_>>().join("-").to_lowercase(), 40);
    let id = id.trim_end_matches('-');
    if file::is_slug(id) { id.into() } else { token::id::<12>("local-") }
}

fn describe(id: &str, agent: &LocalAgent) -> String {
    let kind = if Path::new(&agent.command).is_absolute() { "file" } else { "path" };
    let file = json!({
        "id": id,
        "schemaVersion": 1,
        "name": agent.name,
        "shortName": agent.name,
        "protocol": "acp",
        "roots": ["{isolationDir}"],
        "profiles": {
            env::consts::OS: {
                "executable": [{ "kind": kind, "value": agent.command }],
                "launch": { "args": agent.args },
                "env": agent.env,
            },
        },
        "auth": { "kind": "none" },
        "models": [{ "id": "default", "name": "Agent default", "default": true }],
        // What the agent says as it starts decides the rest.
        "capabilities": {
            "approvals": true, "hooks": false, "checkpoint": false, "images": true, "planMode": false, "resume": true,
        },
    });
    format!("{file:#}\n")
}
