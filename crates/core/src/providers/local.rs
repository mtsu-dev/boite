//! The person's own agents: a file each in the `providers` folder, which they write or which Boite writes for a
//! command that speaks ACP.

use super::{file, listing, reload};
use crate::{
    App,
    disk::write_private,
    error::{Error, Result, log, refuse},
    router::Ctx,
    token, turns, words,
};
use api::{
    installs::ProviderParams,
    providers::{Added, Listing, LocalAgent},
};
use host::task::spawn_blocking;
use parking_lot::Mutex;
use serde_json::json;
use std::{
    fs,
    iter::successors,
    path::{MAIN_SEPARATOR, Path, PathBuf},
};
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

/// Where an older Boite put the file of an agent aside while it removed it.
fn aside(file: &Path) -> PathBuf {
    file.with_extension("json.removing")
}

/// Each file there, with its text, by name. One that was left aside, by a removal that did not go through, comes back.
pub fn files(app: &App) -> impl Iterator<Item = (PathBuf, String)> + use<> {
    let is = |path: &Path, ending: &str| path.extension().is_some_and(|found| found == ending);
    let all = fs::read_dir(folder(app)).into_iter().flatten().flatten().map(|file| file.path());
    let mut all: Vec<_> = all
        .map(|path| {
            let file = path.with_extension("");
            let is_left = is(&path, "removing") && is(&file, "json") && !file.exists();
            if is_left && fs::rename(&path, &file).is_ok() { file } else { path }
        })
        .filter(|path| is(path, "json"))
        .collect();
    all.sort();
    all.into_iter().map(|path| {
        // One that cannot be read is refused like one that says nothing.
        let text = fs::read_to_string(&path).unwrap_or_default();
        (path, text)
    })
}

/// Held by whoever adds or removes one: the next finds the files as this one leaves them.
static CHANGING: Mutex<()> = Mutex::new(());

pub async fn add(ctx: Ctx, asked: LocalAgent) -> Result<Added> {
    let agent = checked(asked)?;
    spawn_blocking(move || {
        let _changing = CHANGING.lock();
        let id = id(&agent.name);
        let path = folder(ctx.app).join(format!("{id}.json"));
        if ctx.app.providers.get(&id).is_ok() || path.exists() {
            let data = json!({
                "says": "provider-exists", "id": id,
                "field": "name", "expected": "a name no other provider uses", "providerId": id
            });
            return Err(Error::Wrong(format!("a provider with the id {id} already exists"), data));
        }
        startable(&agent.command)?;
        fs::create_dir_all(folder(ctx.app))?;
        // It holds the values of its variables as they are.
        write_private(&path, describe(&id, &agent).as_bytes())?;
        let took = reload(ctx.app).and_then(|()| {
            let Listing { loaded, rejected } = listing(ctx.app);
            if ctx.app.providers.get(&id).is_ok() {
                return Ok(Added { provider_id: id.clone(), loaded, rejected });
            }
            let file = path.to_string_lossy();
            let why = rejected.into_iter().find(|fault| fault.file == file);
            Err(match why {
                Some(why) => wrong(&why.field, &why.expected, why.message),
                None => wrong("command", "a descriptor that loads", format!("{id} did not load")),
            })
        });
        if took.is_err() {
            // It would stay on the page as an agent that cannot be used.
            fs::remove_file(&path)?;
            reload(ctx.app)?;
        }
        took
    })
    .await?
}

/// The file goes, and its agent with it. Its accounts and its conversations stay, for the day it comes back.
pub async fn remove(ctx: Ctx, asked: ProviderParams) -> Result<Listing> {
    spawn_blocking(move || {
        let _changing = CHANGING.lock();
        let id = asked.provider_id;
        let Ok(provider) = ctx.app.providers.get(&id) else {
            return Err(Error::Gone(format!("unknown provider {id}"), json!({ "providerId": id })));
        };
        let Some(path) = &provider.own else {
            refuse!(
                {
                    "says": "provider-ships", "name": provider.name, "providerId": id, "field": "providerId",
                    "expected": "a provider added on this machine"
                },
                "{} ships with Boite and cannot be removed; turn it off instead",
                provider.name
            );
        };
        let busy = "SELECT 1 FROM turns WHERE (status = 'queued' OR status = 'running')
                    AND provider = ?1 LIMIT 1";
        if ctx.app.read(|view| view.one::<i64>(busy, [&id]))?.is_some() {
            refuse!(
                { "says": "provider-busy", "name": provider.name, "providerId": id },
                "a turn of {} is still running: stop it first",
                provider.name
            );
        }
        let aside = aside(path);
        let path = if path.exists() { path } else { &aside };
        let text = fs::read(path)?;
        fs::remove_file(path)?;
        let read = reload(ctx.app).map(|()| listing(ctx.app));
        if read.is_err() {
            write_private(path, &text)?;
            reload(ctx.app)?;
        }
        // What it left ready for the next prompt will have none.
        ctx.app.write(|tx| turns::let_go(tx, "providerId", &id))?;
        read
    })
    .await?
}

fn wrong(field: &str, expected: &str, message: impl Into<String>) -> Error {
    Error::Wrong(message.into(), json!({ "field": field, "expected": expected }))
}

fn checked(asked: LocalAgent) -> Result<LocalAgent> {
    let is_line = |text: &str| !text.is_empty() && !text.contains(['\0', '\r', '\n']);
    let LocalAgent { name, command, args, env } = asked;
    let (name, command) = (name.trim().to_string(), command.trim().to_string());
    if !(1..=60).contains(&name.chars().count()) || name.contains(|letter: char| letter.is_ascii_control()) {
        let message = format!("the name {} cannot name a provider", json!(name));
        return Err(wrong("name", "1 to 60 printable characters", message));
    }
    let place = "a program name on PATH or an absolute path";
    if !is_line(&command) {
        return Err(wrong("command", place, "the command is empty or holds a line break"));
    }
    if command.contains(['/', MAIN_SEPARATOR]) && !Path::new(&command).is_absolute() {
        let why = "is a relative path, which would depend on the folder Boite runs in";
        return Err(wrong("command", place, format!("{command} {why}")));
    }
    if host::is_script(Path::new(&command)) {
        let message = format!("{command} is a launcher script, which Boite cannot start without a shell");
        return Err(wrong("command", "the program itself, not a .cmd, .bat or .ps1 launcher", message));
    }
    if let Some(at) = args.iter().position(|arg| !is_line(arg)) {
        let message = format!("argument {} cannot be passed as one argument", at + 1);
        return Err(wrong(&format!("args[{at}]"), "a non-empty string with no line break", message));
    }
    for (name, value) in &env {
        let field = format!("env.{name}");
        if name.is_empty()
            || !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            || name.starts_with(|first: char| first.is_ascii_digit())
        {
            let message = match &**name {
                "" => "a variable has a value but no name".into(),
                name => format!("{name} is not an environment variable name"),
            };
            return Err(wrong(&field, "a name of letters, digits and _, not starting with a digit", message));
        }
        // What reads such a file in a script loses it.
        if name == "__proto__" {
            return Err(wrong(
                &field,
                "any other variable name",
                format!("{name} cannot be stored in a provider file"),
            ));
        }
        if value.is_empty() || value.contains('\0') {
            return Err(wrong(&field, "a non-empty string", format!("the value of {name} is empty or not text")));
        }
    }
    Ok(LocalAgent { name, command, args, env })
}

/// Whether this machine has the program.
fn startable(command: &str) -> Result<()> {
    let found = match Path::new(command) {
        path if path.is_absolute() => path.is_file().then_some(()).ok_or(None),
        _ => host::locate_program(command).map(drop),
    };
    let why = match found {
        Ok(()) => return Ok(()),
        Err(Some(script)) => {
            format!("{command} on PATH is the launcher script {}: enter the program it starts", script.display())
        }
        Err(None) => format!("Boite cannot find {command} on this machine"),
    };
    Err(wrong("command", "a program this machine can start", why))
}

/// The letters and digits of a name. One in another script has none, and always becomes the same number.
fn id(name: &str) -> String {
    let plain = name.nfkd().flat_map(char::to_lowercase).collect::<String>();
    let words = plain.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let id = words::start(&words.collect::<Vec<_>>().join("-"), 40);
    let id = id.trim_end_matches('-');
    if file::is_slug(id) {
        return id.into();
    }
    let number = name.chars().fold(0x811c_9dc5_u32, |sum, letter| (sum ^ letter as u32).wrapping_mul(0x0100_0193));
    // In the digits and letters that an older Boite wrote it with.
    let digits = successors(Some(number), |number| Some(number / 36).filter(|rest| *rest > 0));
    let digits: Vec<_> = digits.filter_map(|number| char::from_digit(number % 36, 36)).collect();
    format!("local-{}", digits.iter().rev().collect::<String>())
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
            host::OS: {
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

#[cfg(test)]
mod tests {
    use super::id;

    /// A person who adds an agent again finds the conversations they had with it.
    #[test]
    fn a_name_gives_the_id_that_an_older_boite_gave_it() {
        let cases = [
            ("Mon Agent Été", "mon-agent-e-te"),
            ("日本", "local-qmsg4k"),
            ("!!!", "local-ckr8de"),
            (
                "A very long name that goes on and on, more than forty letters",
                "a-very-long-name-that-goes-on-and-on-mor",
            ),
        ];
        for (name, expected) in cases {
            assert_eq!(id(name), expected);
        }
    }
}
