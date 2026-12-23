//! What xAI says of the plan of a Grok account, for the login that Grok keeps in its folder.
//!
//! Its access token lives for a few hours and nobody but Grok renews it, so Boite does when it has to, and leaves the new
//! one where Grok looks for it.

use super::window;
use crate::{
    App, accounts, disk,
    error::{Result, refuse},
    mcp::form,
    store::Db,
    web,
};
use api::{
    Time,
    accounts::{Account, Limits},
};
use hyper::{
    Request, StatusCode,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
};
use serde_json::{Map, Value, json};
use std::{fs, path::Path};
use tokio::sync::Mutex;

/// A refresh token goes nowhere else, whatever its file says.
const RENEWAL: &str = "https://auth.x.ai/oauth2/token";
const ISSUER: &str = "https://auth.x.ai";
const BILLING: &str = "https://cli-chat-proxy.grok.com/v1/billing?format=credits";
/// What a renewal changes in a login.
const RENEWED: [&str; 4] = ["key", "refresh_token", "expires_at", "create_time"];

/// A refresh token serves once: two accounts can share a folder, and whoever comes second finds it renewed.
static RENEWING: Mutex<()> = Mutex::const_new(());

struct Token {
    scope: String,
    key: String,
}

pub async fn ask(app: &'static App, account: &Account) -> Result<Limits> {
    let path = accounts::home(app, account)?.join("auth.json");
    let token = token(app, &path, None).await?;
    let said = match read(&token.key).await? {
        Some(said) => said,
        None => match read(&self::token(app, &path, Some(&token)).await?.key).await? {
            Some(said) => said,
            None => refuse!("Grok login expired or has no subscription access. Reconnect in Providers."),
        },
    };
    app.read(|view| Ok(limits(&said, &|text| view.moment(text))))
}

/// `None` for a token that it does not take.
async fn read(token: &str) -> Result<Option<Value>> {
    let request = Request::get(BILLING)
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header("x-xai-token-auth", "xai-grok-cli")
        .header(ACCEPT, "application/json");
    let Ok(answer) = web::send(request.body(vec![])?).await else {
        refuse!("Grok usage request failed. Check the connection and retry.");
    };
    match answer.status() {
        StatusCode::UNAUTHORIZED => return Ok(None),
        StatusCode::FORBIDDEN => {
            refuse!("Grok login expired or has no subscription access. Reconnect in Providers.")
        }
        status if !status.is_success() => {
            refuse!("Grok usage returned HTTP {}. Retry in five minutes.", status.as_u16())
        }
        _ => {}
    }
    let Ok(said) = serde_json::from_slice(answer.body()) else { refuse!("Grok returned an invalid usage response.") };
    Ok(Some(said))
}

fn limits(said: &Value, moment: &dyn Fn(&str) -> Option<Time>) -> Limits {
    let config = &said["config"];
    let end = &config["currentPeriod"]["end"];
    let used = &config["used"];
    let budget = config["monthlyLimit"]["val"].as_f64().filter(|budget| *budget > 0.0);
    let used = used.is_object().then(|| used.get("val").map_or(Some(0.0), Value::as_f64)).flatten();
    let percent = match (&config["creditUsagePercent"], budget.zip(used.filter(|used| *used >= 0.0))) {
        (Value::Null, Some((budget, used))) => Some(used / budget * 100.0),
        // It leaves out what is zero.
        (Value::Null, None) => end.as_str().and_then(moment).map(|_| 0.0),
        (percent, _) => percent.as_f64(),
    };
    let end = if end.is_null() { &config["billingPeriodEnd"] } else { end };
    let resets_at = match (end.as_str(), end.as_i64()) {
        (Some(text), _) => moment(text),
        (None, Some(seconds)) if seconds < 1_000_000_000_000 => Some(Time(seconds * 1000)),
        (None, millis) => millis.map(Time),
    };
    let windows = percent.map(|percent| window("credits", "Credits", percent, resets_at));
    Limits { windows: windows.into_iter().collect(), ..Limits::default() }
}

fn logins(path: &Path) -> Result<Map<String, Value>> {
    let logins = fs::read(path).ok().and_then(|text| serde_json::from_slice(&text).ok());
    let Some(logins) = logins else { refuse!("Grok login could not be read. Connect the account in Providers.") };
    Ok(logins)
}

fn filled<'a>(login: &'a Value, field: &str) -> Option<&'a str> {
    login[field].as_str().filter(|text| !text.trim().is_empty())
}

/// The token of a login, unless its time is over or it was just refused.
fn current<'a>(view: &Db, login: &'a Value, refused: Option<&Token>) -> Option<&'a str> {
    let key = filled(login, "key").filter(|key| refused.is_none_or(|refused| refused.key != *key))?;
    let until = &login["expires_at"];
    let lasts =
        until.is_null() || until.as_str().and_then(|until| view.moment(until)).is_some_and(|at| at > Time::now());
    lasts.then_some(key)
}

fn is_renewable(view: &Db, login: &Value) -> bool {
    let until = &login["expires_at"];
    ["key", "refresh_token", "oidc_client_id"].iter().all(|field| filled(login, field).is_some())
        && login["oidc_issuer"] == ISSUER
        && (until.is_null() || until.as_str().and_then(|until| view.moment(until)).is_some())
}

/// A token that lasts, renewed when it has to be. Never the one that was `refused`.
async fn token(app: &'static App, path: &Path, refused: Option<&Token>) -> Result<Token> {
    let _one = RENEWING.lock().await;
    // More than one account can lead to the same file.
    let Ok(path) = path.canonicalize() else {
        refuse!("Grok login could not be read. Connect the account in Providers.");
    };
    let mut logins: Vec<_> = logins(&path)?
        .into_iter()
        .filter(|(scope, _)| scope.starts_with("https://auth.x.ai::") || scope == "https://accounts.x.ai/sign-in")
        .filter(|(scope, _)| refused.is_none_or(|refused| refused.scope == *scope))
        .collect();
    logins.sort_by_key(|(scope, _)| !scope.starts_with(ISSUER));
    let (fresh, stale) = app.read(|view| {
        let fresh = logins.iter().find_map(|(scope, login)| {
            Some(Token { scope: scope.clone(), key: current(view, login, refused)?.into() })
        });
        Ok((fresh, logins.iter().find(|(_, login)| is_renewable(view, login)).cloned()))
    })?;
    if let Some(fresh) = fresh {
        return Ok(fresh);
    }
    let Some((scope, login)) = stale else {
        refuse!("Grok login is missing or expired. Run grok login --device-auth, then refresh.");
    };
    let renewed = renew(app, &login).await?;
    let key = keep(app, &path, &scope, &login, &renewed)?;
    Ok(Token { scope, key })
}

/// What changes in a login that is renewed.
async fn renew(app: &'static App, login: &Value) -> Result<Value> {
    let of = |field: &str| filled(login, field).unwrap_or_default();
    let mut fields = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", of("refresh_token")),
        ("client_id", of("oidc_client_id")),
    ];
    for field in ["principal_type", "principal_id"] {
        fields.extend(filled(login, field).map(|value| (field, value)));
    }
    let request = Request::post(RENEWAL)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(ACCEPT, "application/json")
        .body(form(&fields).into_bytes())?;
    let Ok(answer) = web::send(request).await else {
        refuse!("Grok login renewal failed. Check the connection and retry.");
    };
    match answer.status().as_u16() {
        200..=299 => {}
        status @ (400 | 401) => {
            refuse!("Grok login renewal returned HTTP {status}. Run grok login --device-auth, then refresh.")
        }
        status => refuse!("Grok login renewal returned HTTP {status}. Retry in five minutes."),
    }
    let told = serde_json::from_slice::<Value>(answer.body()).unwrap_or_default();
    let (rotated, seconds) = (&told["refresh_token"], &told["expires_in"]);
    let lasts = seconds.as_i64().filter(|seconds| (1..=1 << 40).contains(seconds));
    let is_whole =
        (rotated.is_null() || filled(&told, "refresh_token").is_some()) && (seconds.is_null() || lasts.is_some());
    let Some(key) = filled(&told, "access_token").filter(|_| is_whole) else {
        refuse!("Grok login renewal returned an invalid response.");
    };
    let now = Time::now();
    app.read(|view| {
        Ok(json!({
            "key": key,
            "refresh_token": if rotated.is_null() { &login["refresh_token"] } else { rotated },
            "expires_at": lasts.map(|seconds| view.iso(Time(now.0 + seconds * 1000))).transpose()?,
            "create_time": view.iso(now)?,
        }))
    })
}

/// Puts a renewed login where Grok looks for it, and gives its token. Grok may have signed in or renewed it meanwhile.
fn keep(app: &'static App, path: &Path, scope: &str, asked: &Value, renewed: &Value) -> Result<String> {
    let mut logins = logins(path)?;
    let latest = logins.get(scope).cloned().unwrap_or_default();
    if RENEWED.iter().any(|field| latest[field] != asked[field]) {
        return app.read(|view| match current(view, &latest, None) {
            Some(key) => Ok(key.into()),
            None => refuse!("Grok login changed during renewal. Refresh to read the current login."),
        });
    }
    for field in RENEWED {
        logins[scope][field] = renewed[field].clone();
    }
    if disk::write_private(path, &serde_json::to_vec_pretty(&logins)?).is_err() {
        refuse!("Grok login renewal could not save auth.json. Check its permissions and refresh.");
    }
    Ok(renewed["key"].as_str().unwrap_or_default().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_used_is_said_in_one_of_three_ways() {
        let used = |config: Value| {
            let limits = limits(&json!({ "config": config }), &|text| text.parse().ok().map(Time));
            limits.windows.first().map(|window| (window.used_percent, window.resets_at.map(|at| at.0)))
        };
        let period = json!({ "end": "9" });
        assert_eq!(used(json!({ "creditUsagePercent": 25, "currentPeriod": period })), Some((25.0, Some(9))));
        let amounts = json!({ "monthlyLimit": { "val": 200 }, "used": { "val": 50 }, "billingPeriodEnd": "7" });
        assert_eq!(used(amounts), Some((25.0, Some(7))));
        assert_eq!(used(json!({ "monthlyLimit": { "val": 200 }, "used": {} })), Some((0.0, None)));
        assert_eq!(used(json!({ "currentPeriod": period })), Some((0.0, Some(9))));
        assert_eq!(used(json!({ "currentPeriod": { "end": "soon" } })), None);
        assert_eq!(used(json!({ "creditUsagePercent": "much" })), None);
    }
}
