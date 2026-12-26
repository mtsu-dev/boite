//! Hands the logins of this machine to Douane. Those of Claude, Codex and Grok turn at each use, so one that Douane
//! holds stops working here: this moves them.
//!
//! The core reads each file and gives it to the gateway. A client hears what could move and what happened, never a
//! value, and nothing that the gateway answers can repeat one.

mod logins;

use super::{is_key, local};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    plugins, policy,
    router::Ctx,
    settings::settings,
    store::Db,
    web,
};
use api::{
    gateway::{Handed, ItemKind, MoveParams, Moved, Outcome, Plan, PlanParams, Reason, Whose},
    policy::Rule,
    settings::{ProxyKind, SubscriptionProxy},
};
use hyper::{
    Request, StatusCode,
    header::{ACCEPT, CONTENT_TYPE},
};
use logins::{LOGINS, Login, logins};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

pub const TOKEN: &str = "gateway.token";
const MOST: usize = 200;
const LIMIT: Duration = Duration::from_secs(15);
const LARGEST: usize = 4 << 20;

/// The Douane that takes them.
struct Douane {
    proxy: SubscriptionProxy,
    /// Its address, as a person reads it.
    origin: String,
    token: Option<String>,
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
            return Err(Error::Away(
                format!("Douane at {origin} could not be reached"),
                json!({ "says": "douane-away", "origin": origin }),
            ));
        };
        policy::check_gateway(&self.proxy.base_url.0)?;
        let status = answer.status();
        let kind = answer.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();
        if status.is_redirection() || kind.to_ascii_lowercase().contains("text/html") {
            refuse!(
                { "says": "douane-login", "origin": origin, "field": "managementToken" },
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
                refuse!(
                    { "says": "douane-refused", "origin": origin, "code": code, "field": "managementToken" },
                    "Douane at {origin} refused the management request (HTTP {code}): {what}"
                )
            }
            404 | 405 => {
                refuse!(
                    { "says": "douane-old", "origin": origin, "field": "subscriptionProxy.baseUrl" },
                    "{origin} has no Douane account import at /admin/api: check the API URL, or update Douane"
                )
            }
            code => match serde_json::from_slice::<Value>(answer.body()) {
                Ok(said) if said.is_object() => Ok((status, said)),
                _ => Err(Error::Away(
                    format!("Douane at {origin} answered HTTP {code} without JSON"),
                    json!({ "says": "douane-odd", "origin": origin, "code": code }),
                )),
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
    let Some(_alone) = app.handing.try_lock().ok() else {
        refuse!({ "says": "douane-moving" }, "a move to Douane is already running")
    };
    let known = {
        let db = app.store.reader()?;
        if douane(app, &db, asked.target)?.is_none() {
            match asked.target {
                Whose::Plugin => {
                    refuse!(
                        { "says": "douane-stopped", "field": "target", "expected": "a running Douane plugin" },
                        "start the Douane plugin first: moving logins needs it running"
                    )
                }
                Whose::Proxy => {
                    refuse!(
                        { "says": "douane-none", "field": "subscriptionProxy.kind", "expected": "douane" },
                        "configure a Douane gateway first: moving logins needs Douane"
                    )
                }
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
    fn nothing_that_was_given_is_said_again() {
        let given = json!({ "a": ["secret-value"], "b": { "c": "short" } });
        assert_eq!(without(&given, "no secret-value of short"), "no [hidden] of short");
    }
}
