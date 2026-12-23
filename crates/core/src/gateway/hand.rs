//! Hands the logins of this machine to Douane. Those of Claude, Codex and Grok turn at each use, so one that Douane
//! holds stops working here: this moves them.
//!
//! The core reads each file and gives it to the gateway. A client hears what could move and what happened, never a
//! value, and nothing that the gateway answers can repeat one.

use super::{is_key, local};
use crate::{
    App, accounts,
    error::{Error, Result, log, refuse},
    plugins,
    policy,
    router::Ctx,
    settings::settings,
    store::Db,
    web,
};
use api::{
    accounts::Account,
    gateway::{Handed, Item, ItemKind, MoveParams, Moved, Outcome, Plan, PlanParams, Reason, Source, Whose},
    policy::Rule,
    settings::{ProxyKind, SubscriptionProxy},
};
use hyper::{
    Request, StatusCode,
    header::{ACCEPT, CONTENT_TYPE},
};
use serde_json::{Map, Value, json};
use std::{collections::HashSet, env, fs, path::Path, path::PathBuf, time::Duration};

const TOKEN: &str = "gateway.token";
const COPILOT: &str = "github-copilot";
const GO: &str = "opencode-go";
/// The agents whose own file Douane takes as it is, and what it calls each.
const LOGINS: [(&str, &str); 3] = [("claude", "claude"), ("codex", "codex"), ("grok", "xai")];
/// The packages of OpenCode that speak as OpenAI does.
const CHAT: [&str; 3] = ["@ai-sdk/openai-compatible", "@openrouter/ai-sdk-provider", "@ai-sdk/openai"];
/// What Douane calls its own providers: no other one is reached by such a name.
const TAKEN: [&str; 21] = [
    "codex", "chatgpt", "claude", "anthropic", "gemini", "gemini-cli", "antigravity", "qwen", "kimi", "kimi-ai", "xai",
    "grok", "opencode_go", "opencode-go", "opencode", "copilot", "github-copilot", "github_copilot", "openai",
    "openai_compatible", "openai-compatible",
];
const MOST: usize = 200;
const LIMIT: Duration = Duration::from_secs(15);
const LARGEST: usize = 4 << 20;

/// One that is there, and what Douane receives when it can move.
struct Login {
    item: Item,
    identity: Option<String>,
    content: Option<Value>,
}

/// The Douane that takes them.
struct Douane {
    proxy: SubscriptionProxy,
    /// Its address, as a person reads it.
    origin: String,
    token: Option<String>,
}

/// None for a file that is not there.
fn json_of(file: &Path) -> Option<Result<Map<String, Value>, Reason>> {
    let text = fs::read(file).ok()?;
    Some(serde_json::from_slice(&text).map_err(|_| Reason::Unreadable))
}

/// Where Douane serves the key of a provider of OpenCode, by the name OpenCode has for it.
fn route(provider: &str) -> Option<String> {
    if provider == "opencode" {
        return Some("zen".into());
    }
    let mut route = String::new();
    for letter in provider.to_lowercase().chars() {
        match letter {
            'a'..='z' | '0'..='9' => route.push(letter),
            '_' | '-' if !route.is_empty() => route.push(letter),
            '_' | '-' => {}
            _ if !route.is_empty() && !route.ends_with('-') => route.push('-'),
            _ => {}
        }
    }
    route.truncate(32);
    let route = route.trim_end_matches(['-', '_']);
    match route {
        "" => None,
        name if TAKEN.contains(&name) => Some(format!("{}-api", &name[..name.len().min(28)])),
        name => Some(name.into()),
    }
}

/// All that is there, in the order of the accounts.
fn logins(app: &App, db: &Db) -> Result<Vec<Login>> {
    let mut found = vec![];
    let mut catalog = None;
    for account in db.rows::<Account>("ORDER BY rowid", [])? {
        let provider = &*account.provider_id;
        let is_whole = LOGINS.iter().any(|(id, _)| *id == provider);
        if !is_whole && provider != "opencode" {
            continue;
        }
        let home = accounts::home(app, &account)?;
        if is_whole {
            let file = accounts::session_file(&*app.providers.get(provider)?).map(|file| home.join(file));
            found.push(whole(&account, file.and_then(|file| json_of(&file))));
        } else if let Some(read) = json_of(&home.join("opencode/auth.json")) {
            let catalog = catalog.get_or_insert_with(|| {
                let own = env::var_os("XDG_CACHE_HOME").filter(|own| !own.is_empty()).map(PathBuf::from);
                let cache = own.or_else(|| env::home_dir().map(|home| home.join(".cache"))).unwrap_or_default();
                json_of(&cache.join("opencode/models.json")).and_then(Result::ok).unwrap_or_default()
            });
            match read {
                Ok(all) => found.extend(all.iter().filter(|(_, one)| one.is_object()).map(|(id, one)| {
                    of_opencode(&account, id, one, &catalog.get(id).cloned().unwrap_or_default())
                })),
                Err(why) => found.push(whole(&account, Some(Err(why)))),
            }
        }
    }
    Ok(found)
}

fn item(account: &Account, name: &str, kind: ItemKind, reason: Option<Reason>) -> Item {
    Item {
        id: format!("{}:{name}", account.id),
        account_id: account.id,
        provider_id: account.provider_id.clone(),
        kind,
        source: None,
        route: None,
        base_url: None,
        movable: reason.is_none(),
        reason,
    }
}

fn whole(account: &Account, read: Option<Result<Map<String, Value>, Reason>>) -> Login {
    let (content, reason) = match read {
        Some(Ok(content)) => (Some(Value::Object(content)), None),
        Some(Err(why)) => (None, Some(why)),
        None => (None, Some(Reason::SignedOut)),
    };
    Login { item: item(account, "login", ItemKind::Login, reason), identity: account.identity.clone(), content }
}

/// A sign-in or a key that OpenCode has, with what its list of providers says of it.
fn of_opencode(account: &Account, id: &str, one: &Value, listed: &Value) -> Login {
    let name = listed["name"].as_str().filter(|name| !name.is_empty()).unwrap_or(id).chars().take(120).collect();
    let source = Some(Source { id: id.into(), name });
    let make = |name: &str, kind, reason, content| {
        let item = Item { source: source.clone(), ..item(account, name, kind, reason) };
        Login { item, identity: None, content }
    };
    if id == COPILOT && one["type"] == "oauth" {
        return make("copilot", ItemKind::Copilot, None, Some(json!({ COPILOT: one })));
    }
    let name = format!("key:{id}");
    let Some(key) = one["key"].as_str().filter(|key| one["type"] == "api" && !key.is_empty()) else {
        return make(&name, ItemKind::Endpoint, Some(Reason::OtherSignIn), None);
    };
    if id == GO {
        return make(&name, ItemKind::OpencodeGo, None, Some(json!({ "type": "opencode_go", "api_key": key })));
    }
    let is_address = |api: &&str| {
        let start = api.to_ascii_lowercase();
        (start.starts_with("https://") || start.starts_with("http://")) && !api.contains([' ', '?', '#', '\n', '\t'])
    };
    let api = listed["api"].as_str().filter(is_address).map(|api| api.trim_end_matches('/').to_string());
    let route = route(id);
    let reason = match &listed["npm"] {
        _ if api.is_none() || route.is_none() => Some(Reason::NoAddress),
        Value::String(package) if !CHAT.contains(&&**package) => Some(Reason::OtherApi),
        _ => None,
    };
    let content = json!({
        "type": "openai_compatible", "name": source.as_ref().map(|source| &source.name), "route": route,
        "base_url": api, "api_key": key, "dialect": "chat",
    });
    let mut login = make(&name, ItemKind::Endpoint, reason, reason.is_none().then_some(content));
    (login.item.route, login.item.base_url) = (route, api);
    login
}

fn token(db: &Db) -> Result<Option<String>> {
    db.document(TOKEN)
}

/// The one of the settings, or with `Plugin` the one that runs here, even when no agent goes through it.
fn douane(app: &'static App, db: &Db, whose: Whose) -> Result<Option<Douane>> {
    let proxy = match whose {
        Whose::Plugin if !plugins::has_douane(app) => None,
        Whose::Plugin => Some(local::here(false, plugins::douane_port(db)?)?),
        Whose::Proxy => settings(db)?.subscription_proxy.filter(|proxy| proxy.kind == ProxyKind::Douane),
    };
    let Some(proxy) = proxy else {
        policy::check(Rule::Gateway)?;
        return Ok(None);
    };
    policy::check_gateway(&proxy.base_url.0)?;
    let origin = proxy.base_url.0.split('/').take(3).collect::<Vec<_>>().join("/");
    Ok(Some(Douane { proxy, origin, token: token(db)? }))
}

pub fn plan(Ctx { app, .. }: Ctx, PlanParams { target }: PlanParams) -> Result<Plan> {
    let db = app.store.reader()?;
    let to = douane(app, &db, target)?;
    let items = logins(app, &db)?.into_iter().map(|login| login.item).collect();
    Ok(Plan { origin: to.map(|to| to.origin), management_token: token(&db)?.is_some(), items })
}

impl Douane {
    /// Asks its management. What a person can do about a refusal is in the error.
    async fn ask(&self, page: &str, content: Option<&Value>) -> Result<(StatusCode, Value)> {
        policy::check_gateway(&self.proxy.base_url.0)?;
        let (Self { origin, .. }, root) = (self, self.proxy.base_url.0.trim_end_matches('/').trim_end_matches("/v1"));
        let mut request = match content {
            Some(_) => Request::post(format!("{root}/admin/api{page}")).header(CONTENT_TYPE, "application/json"),
            None => Request::get(format!("{root}/admin/api{page}")),
        }
        .header(ACCEPT, "application/json");
        if let Some(token) = &self.token {
            request = request.header("x-management-key", token);
        }
        let request = request.body(content.map(|content| content.to_string().into_bytes()).unwrap_or_default())?;
        let answer = match local::is_here(&self.proxy) {
            true => web::member(request, LIMIT, LARGEST).await,
            false => web::whole(web::open(request), LIMIT, LARGEST).await,
        };
        let Ok(answer) = answer else {
            return Err(Error::Unavailable(format!("Douane at {origin} could not be reached")));
        };
        policy::check_gateway(&self.proxy.base_url.0)?;
        let status = answer.status();
        let kind = answer.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();
        if status.is_redirection() || kind.to_ascii_lowercase().contains("text/html") {
            refuse!(
                "Douane at {origin} answered with a sign-in page: its management API is behind a login. Enter its \
                 management token, or reach it at an address without that login"
            );
        }
        match status.as_u16() {
            code @ (401 | 403) => {
                let what = match self.token {
                    Some(_) => "the management token is not the one it expects",
                    None => "enter its management token",
                };
                refuse!("Douane at {origin} refused the management request (HTTP {code}): {what}")
            }
            404 | 405 => {
                refuse!("{origin} has no Douane account import at /admin/api: check the API URL, or update Douane")
            }
            code => match serde_json::from_slice::<Value>(answer.body()) {
                Ok(said) if said.is_object() => Ok((status, said)),
                _ => Err(Error::Unavailable(format!("Douane at {origin} answered HTTP {code} without JSON"))),
            },
        }
    }

    /// Gives it one, unless it says that it has it already.
    async fn take(&self, login: &Login, there: &mut Vec<Value>) -> Outcome {
        let Login { item, content: Some(content), .. } = login else {
            return Outcome { reason: login.item.reason, ..Outcome::of(&login.item.id, Handed::Refused) };
        };
        if let Some((outcome, reason)) = is_there(login, there) {
            return Outcome { reason, ..Outcome::of(&item.id, outcome) };
        }
        let refused = |why: &str| {
            let message = Some(without(content, why));
            Outcome { message, ..Outcome::of(&item.id, Handed::Refused) }
        };
        match self.ask("/accounts/import", Some(&json!({ "files": [{ "content": content }] }))).await {
            Ok((status, said)) => match said["accounts"][0]["id"].as_str().filter(|_| status.is_success()) {
                Some(id) => {
                    let is_new = !there.iter().any(|one| one["id"] == id);
                    there.push(said["accounts"][0].clone());
                    Outcome::of(&item.id, if is_new { Handed::Moved } else { Handed::Present })
                }
                None => {
                    let why = said["errors"][0]["error"].as_str().or_else(|| said["error"].as_str());
                    refused(why.filter(|why| !why.is_empty()).unwrap_or(&format!("HTTP {}", status.as_u16())))
                }
            },
            Err(error) => refused(&error.problem().message),
        }
    }
}

/// Whether Douane has one. What it holds is fresher than what is here, whose key may have turned already.
fn is_there(login: &Login, there: &[Value]) -> Option<(Handed, Option<Reason>)> {
    let item = &login.item;
    let has = |provider: &'static str| there.iter().filter(move |one| one["provider"] == provider);
    match item.kind {
        ItemKind::Endpoint => {
            let same = has("openai_compatible").find(|one| one["route"].as_str() == item.route.as_deref())?;
            let address = same["base_url"].as_str().map(|address| address.trim_end_matches('/'));
            Some(match address == item.base_url.as_deref() {
                true => (Handed::Present, None),
                false => (Handed::Refused, Some(Reason::RouteTaken)),
            })
        }
        ItemKind::Copilot => has("copilot").next().map(|_| (Handed::Present, None)),
        ItemKind::OpencodeGo => has("opencode_go").next().map(|_| (Handed::Present, None)),
        ItemKind::Login => {
            let (_, provider) = LOGINS.iter().find(|(id, _)| *id == &*item.provider_id)?;
            let own = login.identity.as_ref()?.to_lowercase();
            let is_same = |one: &Value| one["email"].as_str().is_some_and(|email| email.to_lowercase() == own);
            has(provider).any(is_same).then_some((Handed::Present, None))
        }
    }
}

/// What a gateway says, without anything of what it was given.
fn without(given: &Value, said: &str) -> String {
    fn hide(value: &Value, said: &mut String) {
        match value {
            Value::String(secret) if secret.len() >= 8 => *said = said.replace(&**secret, "[hidden]"),
            Value::Array(items) => items.iter().for_each(|item| hide(item, said)),
            Value::Object(fields) => fields.values().for_each(|value| hide(value, said)),
            _ => {}
        }
    }
    let mut said = said.to_string();
    hide(given, &mut said);
    said.chars().take(300).collect()
}

pub async fn hand(Ctx { app, .. }: Ctx, asked: MoveParams) -> Result<Moved> {
    if !(1..=MOST).contains(&asked.ids.len()) {
        return Err(Error::Invalid("ids must be 1 to 200 item ids from subscriptionProxy.movePlan".into()));
    }
    if asked.management_token.as_ref().is_some_and(|token| token.as_ref().is_some_and(|token| !is_key(token))) {
        let why = "managementToken must be null or a non-empty token without whitespace";
        return Err(Error::Invalid(why.into()));
    }
    let Some(_alone) = app.handing.try_lock().ok() else { refuse!("a move to Douane is already running") };
    let known = {
        let db = app.store.reader()?;
        if douane(app, &db, asked.target)?.is_none() {
            match asked.target {
                Whose::Plugin => refuse!("start the Douane plugin first: moving logins needs it running"),
                Whose::Proxy => refuse!("configure a Douane gateway first: moving logins needs Douane"),
            }
        }
        logins(app, &db)?
    };
    if let Some(token) = &asked.management_token {
        app.write(|tx| tx.put_document(TOKEN, token))?;
    }
    let Some(to) = douane(app, &app.store.reader()?, asked.target)? else { refuse!("Douane is gone") };
    let (_, said) = to.ask("/accounts", None).await?;
    let mut there = said["accounts"].as_array().cloned().unwrap_or_default();
    let (mut outcomes, mut seen) = (vec![], HashSet::new());
    for id in asked.ids.iter().filter(|id| seen.insert(*id)) {
        outcomes.push(match known.iter().find(|login| login.item.id == *id) {
            Some(login) => to.take(login, &mut there).await,
            None => Outcome::of(id, Handed::Missing),
        });
        policy::check_gateway(&to.proxy.base_url.0)?;
    }
    let moved = outcomes.iter().filter(|one| one.outcome == Handed::Moved).count();
    log!(Info, "moved {moved} of {} logins to Douane at {}", outcomes.len(), to.origin);
    Ok(Moved { outcomes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_is_the_name_of_the_provider_unless_douane_has_it() {
        let cases = [
            ("opencode", Some("zen")), ("DeepSeek", Some("deepseek")), ("anthropic", Some("anthropic-api")),
            ("302 ai!", Some("302-ai")), ("--", None), ("_x", Some("x")),
        ];
        for (name, expected) in cases {
            assert_eq!(route(name).as_deref(), expected, "{name}");
        }
    }

    #[test]
    fn nothing_that_was_given_is_said_again() {
        let given = json!({ "a": ["secret-value"], "b": { "c": "short" } });
        assert_eq!(without(&given, "no secret-value of short"), "no [hidden] of short");
    }
}
