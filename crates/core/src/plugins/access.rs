//! How the programs of a plugin reach the core: with a token of their own, which opens what the owner granted it. It
//! is made when a program first needs it, lives in memory, and ends with its connections when a grant changes.

use super::{
    choices::{self, Choices},
    disk::{self, Installed},
    runtime,
};
use crate::{
    App, Caller,
    error::{Error, Result, log},
    hub::{Frame, To},
    router::Plugin,
    store::Tx,
    token,
};
use api::{
    Event, ThreadId,
    close::UNAUTHORIZED,
    plugins::Actor,
    plugins::permissions::{Permissions, closed, opening},
};
use serde_json::{Value, json, value::RawValue};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::Path,
};

struct Token {
    secret: String,
    /// What the core knows it by.
    key: String,
    plugin: Plugin,
}

#[derive(Default)]
pub struct Tokens {
    held: HashMap<String, Token>,
    /// The ids there ever were, which a request can then carry by reference.
    names: HashSet<&'static str>,
}

/// What a program of a plugin is started with: variables to set, or to remove with `None`.
pub type Variables = Vec<(String, Option<String>)>;

fn token(app: &'static App, id: &str, granted: Permissions) -> String {
    let tokens = &mut app.plugins.lock().tokens;
    if let Some(held) = tokens.held.get(id).filter(|held| held.plugin.granted == granted) {
        return held.secret.clone();
    }
    let id: &'static str = tokens.names.get(id).copied().unwrap_or_else(|| Box::leak(Box::from(id)));
    tokens.names.insert(id);
    let secret = format!("plg_{}", token::new());
    let held = Token { secret: secret.clone(), key: token::hash(&secret), plugin: Plugin { id, granted } };
    tokens.held.insert(id.into(), held);
    secret
}

pub fn revoke(app: &'static App, id: &str) {
    let held = app.plugins.lock().tokens.held.remove(id);
    if let Some(Token { key, .. }) = held {
        app.hub.lock().dismiss(&key, UNAUTHORIZED, "plugin token revoked");
    }
}

/// Ends its token unless that opens exactly what is granted now.
pub fn regrant(app: &'static App, plugin: Option<&Installed>, id: &str) -> Result<()> {
    let granted = match plugin.filter(|plugin| plugin.manifest.schema != 1) {
        Some(plugin) => Some(choices::of(app, id)?.granted(&plugin.manifest).into_iter().collect()),
        None => None,
    };
    if app.plugins.lock().tokens.held.get(id).is_some_and(|held| Some(held.plugin.granted) != granted) {
        revoke(app, id);
    }
    Ok(())
}

/// The plugin that a [key](token::hash) belongs to.
pub fn holder(app: &'static App, key: &str) -> Option<Caller> {
    let state = app.plugins.lock();
    state.tokens.held.values().find(|held| held.key == key).map(|held| Caller::Plugin(held.plugin))
}

/// Refuses what a plugin was not granted, and says what it would take.
pub fn check(plugin: Plugin, method: &str, params: Option<&RawValue>) -> Result<()> {
    let granted: Vec<_> = plugin.granted.iter().map(|one| one.name()).collect();
    let refused = |why: String| {
        let data = json!({ "method": method, "principal": "plugin", "permissions": granted });
        Err(Error::Because(format!("{method}{why}"), data))
    };
    let opening = opening(method);
    if !opening.is_some_and(|one| plugin.granted.has(one)) {
        let holds = if granted.is_empty() { "none".into() } else { granted.join(", ") };
        return refused(match (closed(method), opening) {
            (Some(why), _) => format!(" is never open to plugins: {why}"),
            (_, None) => {
                format!(" is for the owner only; a plugin reaches the methods of its permissions (granted: {holds})")
            }
            (_, Some(one)) => {
                let one = one.name();
                format!(" needs the plugin permission {one}, which the owner did not grant (granted: {holds})")
            }
        });
    }
    // Of some it gets a part only.
    let asked: Value = params.and_then(|params| serde_json::from_str(params.get()).ok()).unwrap_or_default();
    match method {
        "git.diff" if asked["ref"].as_str().is_some_and(|at| !matches!(at, "" | "HEAD")) => {
            refused(": plugins compare the working tree with HEAD only".into())
        }
        "quotas.list" | "subscriptionProxy.quotas" if asked["refresh"] == true => {
            refused(": plugins read the last reading; refresh must be false or absent".into())
        }
        "threads.archive" if asked["archived"] == false => {
            let why = "a plugin only archives; archived must be true or absent, restoring is for the owner only";
            refused(format!(": {why}"))
        }
        _ => {
            if opening.is_some_and(|one| !one.name().ends_with(".read")) {
                log!(Info, "{method} by the plugin {}", plugin.id);
            }
            Ok(())
        }
    }
}

/// The plugin that asks for the change being made.
pub fn actor(tx: &Tx) -> Option<Actor> {
    let Caller::Plugin(plugin) = tx.caller else { return None };
    let named = disk::look(tx.app, plugin.id).installed().map(|plugin| plugin.manifest.name);
    Some(Actor { plugin_id: plugin.id.into(), plugin_name: named.unwrap_or_else(|| plugin.id.into()) })
}

/// Tells the programs of a plugin what is for them alone.
pub fn tell<E: Event>(app: &'static App, id: &str, event: &E) {
    let name = app.plugins.lock().tokens.names.get(id).copied();
    if let Some(name) = name {
        app.hub.lock().send(To::Plugin(name), Frame::event(event));
    }
}

/// Without what an agent is given to speak for its conversation.
fn cleared() -> impl Iterator<Item = (String, Option<String>)> {
    let names = env::vars_os().filter_map(|(name, _)| name.into_string().ok());
    names.filter(|name| is_of_agents(&name.to_uppercase())).map(|name| (name, None))
}

fn is_of_agents(name: &str) -> bool {
    ["BOITE_THREAD_ID", "BOITE_CORE_URL"].contains(&name) || name.starts_with("BOITE_AGENT_")
}

pub fn is_off(id: &str) -> Error {
    let text = format!("{id} is turned off. Turn it on in Settings > Plugins first.");
    Error::Because(text, json!({ "id": id, "enabled": false }))
}

/// How its programs find the core and what they are. One of the first schema was written for the token of the owner.
pub fn variables(
    app: &'static App,
    plugin: &Installed,
    chosen: &Choices,
    asked_by: Option<ThreadId>,
) -> Result<Variables> {
    let (id, manifest) = (&plugin.manifest.id, &plugin.manifest);
    if chosen.is_off {
        return Err(is_off(id));
    }
    let mut given = vec![("BOITE_CORE_URL", app.url.clone()), ("BOITE_PLUGIN_ID", id.clone())];
    if manifest.schema == 1 {
        given.push(("BOITE_TOKEN", app.token.clone()));
    } else {
        let data = app.dir.join("plugin-data").join(id);
        fs::create_dir_all(&data)?;
        given.push(("BOITE_TOKEN", token(app, id, chosen.granted(manifest).into_iter().collect())));
        given.push(("BOITE_PLUGIN_DATA", data.to_string_lossy().into()));
    }
    given.extend(asked_by.map(|thread| ("BOITE_CALLER_THREAD_ID", thread.to_string())));
    Ok(cleared().chain(given.into_iter().map(|(name, value)| (name.into(), Some(value)))).collect())
}

/// What the program of a pool of logins starts with. One of the first schema never had the token of the owner for it.
pub fn of_pool(app: &'static App, plugin: &Installed, chosen: &Choices) -> Result<Variables> {
    let given = variables(app, plugin, chosen, None)?;
    Ok(if plugin.manifest.schema == 1 { without_core() } else { given })
}

/// What a gateway starts with: it answers agents and never talks to the core.
pub fn without_core() -> Variables {
    let quiet = [("NO_COLOR", "1"), ("RUST_LOG_STYLE", "never")];
    let quiet = quiet.map(|(name, value)| (name.into(), Some(value.into())));
    cleared().chain([("BOITE_TOKEN".into(), None)]).chain(quiet).collect()
}

/// The command that runs a program of a plugin: itself, or Bun with the script.
pub async fn command(app: &'static App, program: &Path, args: Vec<String>) -> Result<(String, Vec<String>)> {
    let program = program.to_string_lossy().into_owned();
    if !program.ends_with(".js") {
        return Ok((program, args));
    }
    let bun = runtime::bun(app, |_| {}).await?;
    let args = runtime::flags(app)?.into_iter().chain([program]).chain(args).collect();
    Ok((bun.to_string_lossy().into(), args))
}
