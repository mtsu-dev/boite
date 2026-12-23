//! The person's own agents: a file each in the `providers` folder, which they write or which Boite writes for a
//! command that speaks ACP.

use super::{file, listing, reload};
use crate::{
    App,
    disk::write_private,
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
use unicode_normalization::UnicodeNormalization;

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
            let data = json!({ "field": "name", "expected": "a name no other provider uses", "providerId": id });
            return Err(Error::Wrong(format!("a provider with the id {id} already exists"), data));
        }
        fs::create_dir_all(folder(ctx.app))?;
        // Its variables may be keys.
        write_private(&path, describe(&id, &agent).as_bytes())?;
        let read = reload(ctx.app).map(|()| listing(ctx.app));
        if let Ok(Listing { loaded, rejected }) = &read
            && ctx.app.providers.get(&id).is_ok()
        {
            return Ok(Added { provider_id: id, loaded: loaded.clone(), rejected: rejected.clone() });
        }
        // One that does not load would stay on the page as a file that is refused.
        fs::remove_file(&path)?;
        reload(ctx.app)?;
        let named = path.to_string_lossy();
        match read?.rejected.into_iter().find(|file| file.file == *named) {
            Some(why) => Err(Error::Wrong(why.message, json!({ "field": why.field, "expected": why.expected }))),
            None => wrong("command", "a descriptor that loads", format!("{id} did not load")),
        }
    })
    .await?
}

/// The file goes, and its agent with it. Its accounts and its conversations stay, for the day it comes back.
pub async fn remove(ctx: Ctx, asked: ProviderParams) -> Result<Listing> {
    spawn_blocking(move || {
        let provider = ctx.app.providers.get(&asked.provider_id)?;
        let Some(path) = &provider.own else {
            let expected = "a provider added on this machine";
            refuse!(
                { "providerId": provider.id, "field": "providerId", "expected": expected },
                "{} ships with Boite and cannot be removed; turn it off instead", provider.name
            );
        };
        let busy = "SELECT 1 FROM turns WHERE (status = 'queued' OR status = 'running')
                    AND provider = ?1 LIMIT 1";
        if ctx.app.read(|view| view.one::<i64>(busy, [&provider.id]))?.is_some() {
            refuse!({ "providerId": provider.id }, "a turn of {} is still running: stop it first", provider.name);
        }
        fs::remove_file(path)?;
        reload(ctx.app)?;
        Ok(listing(ctx.app))
    })
    .await?
}

/// What is wrong with one field of a command.
fn wrong<T>(field: &str, expected: &str, message: String) -> Result<T> {
    Err(Error::Wrong(message, json!({ "field": field, "expected": expected })))
}

fn checked(asked: LocalAgent) -> Result<LocalAgent> {
    const PROGRAM: &str = "a program name on PATH or an absolute path";
    let is_broken = |text: &str| text.contains(['\0', '\r', '\n']);
    let LocalAgent { name, command, args, env } = asked;
    let (name, command) = (name.trim().to_string(), command.trim().to_string());
    if !(1..=60).contains(&name.chars().count()) || name.contains(|letter: char| letter.is_ascii_control()) {
        return wrong(
            "name",
            "1 to 60 printable characters",
            format!("the name {} cannot name a provider", json!(name)),
        );
    }
    if command.is_empty() || is_broken(&command) {
        return wrong("command", PROGRAM, "the command is empty or holds a line break".into());
    }
    if is_path(&command) && !Path::new(&command).is_absolute() {
        let why = "is a relative path, which would depend on the folder Boite runs in";
        return wrong("command", PROGRAM, format!("{command} {why}"));
    }
    if let Some(at) = args.iter().position(|arg| arg.is_empty() || is_broken(arg)) {
        let message = format!("argument {} cannot be passed as one argument", at + 1);
        return wrong(&format!("args[{at}]"), "a non-empty string with no line break", message);
    }
    for (name, value) in &env {
        let field = format!("env.{name}");
        let is_name = !name.is_empty()
            && !name.starts_with(|first: char| first.is_ascii_digit())
            && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
        if !is_name {
            let message = match &**name {
                "" => "a variable has a value but no name".into(),
                name => format!("{name} is not an environment variable name"),
            };
            return wrong(&field, "a name of letters, digits and _, not starting with a digit", message);
        }
        // What reads such a file in a script loses it.
        if name == "__proto__" {
            return wrong(&field, "any other variable name", format!("{name} cannot be stored in a provider file"));
        }
        if value.is_empty() || value.contains('\0') {
            return wrong(&field, "a non-empty string", format!("the value of {name} is empty or not text"));
        }
    }
    let found = match is_path(&command) {
        true => Path::new(&command).is_file().then_some(()).ok_or(None),
        false => host::locate_program(&command).map(drop),
    };
    if let Err(script) = found {
        let message = match script {
            Some(script) => {
                let script = script.display();
                format!("{command} on PATH is the launcher script {script}: enter the program it starts")
            }
            None => format!("Boite cannot find {command} on this machine"),
        };
        return wrong("command", "a program this machine can start", message);
    }
    Ok(LocalAgent { name, command, args, env })
}

fn is_path(command: &str) -> bool {
    command.contains(['/', MAIN_SEPARATOR])
}

/// The letters and digits of a name. One that has none, in another script, has an id that is always the same.
fn id(name: &str) -> String {
    let plain = name.nfkd().flat_map(char::to_lowercase).collect::<String>();
    let words = plain.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let id = words::start(&words.collect::<Vec<_>>().join("-"), 40);
    let id = id.trim_end_matches('-');
    if file::is_slug(id) {
        return id.into();
    }
    format!("local-{}", &token::hash(name)[..8])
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
