//! What xAI says of the credits of a Grok account, for the login that Grok keeps in its folder. That login lives a few
//! hours, and is renewed here as Grok itself renews it.

use super::{
    page::{self, window},
    variable,
};
use crate::{
    App,
    disk::write_private,
    error::{Result, refuse},
    order,
};
use api::accounts::{Account, Limits, Window};
use jiff::Timestamp;
use serde_json::{Map, Value, json};
use std::{env, fs, path::Path};

/// A refresh token goes nowhere else, whatever the file of the login says.
const ISSUER: &str = "https://auth.x.ai";
const RENEWS: &str = "https://auth.x.ai/oauth2/token";
const OLD_SCOPE: &str = "https://accounts.x.ai/sign-in";
const PAGE: &str = "https://cli-chat-proxy.grok.com/v1/billing?format=credits";
/// What a person runs for a new one.
const LOGIN: &str = "grok login --device-auth";
/// What tells whether a login is still the one that was read.
const MARKS: [&str; 4] = ["key", "refresh_token", "expires_at", "create_time"];

type Login = Map<String, Value>;

struct Token {
    scope: String,
    key: String,
}

pub async fn ask(app: &'static App, account: &Account) -> Result<Limits> {
    let root = match variable(app, account, "GROK_HOME")? {
        Some(root) => root.into(),
        None => env::home_dir().unwrap_or_default().join(".grok"),
    };
    // Two accounts can be links to one folder, and a login that is renewed twice at once is lost.
    let Ok(file) = host::real(root.join("auth.json")) else { return unread() };
    let read = |token: Token| async move {
        page::read("Grok", PAGE, &token.key, Some(("x-xai-token-auth", "xai-grok-cli"))).await.map(|said| (token, said))
    };
    let said = match read(token(app, &file, None).await?).await? {
        (_, Some(said)) => said,
        (refused, None) => match read(token(app, &file, Some(&refused)).await?).await?.1 {
            Some(said) => said,
            None => return page::expired("Grok"),
        },
    };
    Ok(Limits { windows: credits(&said).into_iter().collect(), ..Limits::default() })
}

fn credits(said: &Value) -> Option<Window> {
    let config = &said["config"];
    let end = &config["currentPeriod"]["end"];
    let amount = |value: &Value| if value.is_object() { value["val"].as_f64().or(Some(0.0)) } else { None };
    let budget = config["monthlyLimit"]["val"].as_f64().filter(|budget| *budget > 0.0);
    let spent = || Some(amount(&config["used"]).filter(|used| *used >= 0.0)? / budget? * 100.0);
    // A zero is left out of the answer, so a period alone says that nothing was used.
    let nothing = || end.as_str()?.parse::<Timestamp>().ok().map(|_| 0.0);
    let used = match &config["creditUsagePercent"] {
        Value::Null => spent().or_else(nothing)?,
        used => used.as_f64()?,
    };
    let end = if end.is_null() { &config["billingPeriodEnd"] } else { end };
    Some(window("credits", "Credits", used, end))
}

fn unread<T>() -> Result<T> {
    refuse!(
        { "says": "limits-signed-out", "name": "Grok" },
        "Grok login could not be read. Connect the account in Providers."
    )
}

fn logins(file: &Path) -> Result<Login> {
    match fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()) {
        Some(Value::Object(logins)) => Ok(logins),
        Some(_) => Ok(Login::new()),
        None => unread(),
    }
}

fn text<'a>(login: &'a Value, field: &str) -> Option<&'a str> {
    login[field].as_str().filter(|text| !text.trim().is_empty())
}

fn is_current(login: &Value, refused: Option<&str>) -> bool {
    let lasts = match &login["expires_at"] {
        Value::Null => true,
        at => at.as_str().and_then(|at| at.parse::<Timestamp>().ok()).is_some_and(|at| at > Timestamp::now()),
    };
    lasts && text(login, "key").is_some_and(|key| Some(key) != refused)
}

fn is_renewable(login: &Value) -> bool {
    ["key", "refresh_token", "oidc_client_id"].iter().all(|field| text(login, field).is_some())
        && login["oidc_issuer"] == ISSUER
}

/// A key that works, renewed if it has to be: one at a time for a file, so that the next finds what the first got.
/// `refused` is one that xAI did not take, whatever its date says.
async fn token(app: &App, file: &Path, refused: Option<&Token>) -> Result<Token> {
    let _alone = app.repositories.lock(file.to_path_buf()).await;
    let is_new = |scope: &str| scope.starts_with(&format!("{ISSUER}::"));
    let logins = logins(file)?;
    let mut mine: Vec<_> = logins.iter().filter(|(scope, _)| is_new(scope) || *scope == OLD_SCOPE).collect();
    mine.retain(|(scope, _)| refused.is_none_or(|token| token.scope == **scope));
    order::by_key(&mut mine, |(scope, _)| !is_new(scope));
    let key = refused.map(|token| &*token.key);
    if let Some((scope, login)) = mine.iter().find(|(_, login)| is_current(login, key)) {
        return Ok(Token { scope: scope.to_string(), key: text(login, "key").unwrap_or_default().into() });
    }
    let Some((scope, login)) = mine.into_iter().find(|(_, login)| is_renewable(login)) else {
        refuse!(
            { "says": "limits-command", "name": "Grok", "command": LOGIN },
            "Grok login is missing or expired. Run {LOGIN}, then refresh."
        );
    };
    let renewed = renew(login).await?;
    Ok(Token { scope: scope.clone(), key: keep(file, scope, login, renewed)? })
}

/// The fields of a login that are new.
async fn renew(login: &Value) -> Result<Login> {
    let of = |field| text(login, field).unwrap_or_default();
    let mut fields = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", of("refresh_token")),
        ("client_id", of("oidc_client_id")),
    ];
    fields.extend(["principal_type", "principal_id"].iter().filter_map(|field| Some((*field, text(login, field)?))));
    let Some(answer) = page::send(page::form(RENEWS, &fields)?).await else {
        refuse!(
            { "says": "limits-offline", "name": "Grok" },
            "Grok login renewal failed. Check the connection and retry."
        );
    };
    let status = answer.status().as_u16();
    if !answer.status().is_success() {
        if matches!(status, 400 | 401) {
            refuse!(
                { "says": "limits-command", "name": "Grok", "command": LOGIN },
                "Grok login renewal returned HTTP {status}. Run {LOGIN}, then refresh."
            );
        }
        refuse!(
            { "says": "limits-http", "name": "Grok", "status": status },
            "Grok login renewal returned HTTP {status}. Retry in five minutes."
        );
    }
    let said: Value = serde_json::from_slice(answer.body()).unwrap_or_default();
    let now = Timestamp::now();
    let expires = match &said["expires_in"] {
        Value::Null => Some(Value::Null),
        seconds => seconds.as_i64().filter(|seconds| *seconds > 0).and_then(|seconds| {
            Some(json!(Timestamp::from_second(now.as_second().checked_add(seconds)?).ok()?.to_string()))
        }),
    };
    let refresh = match &said["refresh_token"] {
        Value::Null => Some(&login["refresh_token"]),
        token => text(&said, "refresh_token").map(|_| token),
    };
    let (Some(key), Some(expires), Some(refresh)) = (text(&said, "access_token"), expires, refresh) else {
        refuse!({ "says": "limits-unreadable", "name": "Grok" }, "Grok login renewal returned an invalid response.");
    };
    let renewed = [json!(key), refresh.clone(), expires, json!(now.to_string())];
    Ok(MARKS.map(String::from).into_iter().zip(renewed).collect())
}

/// Writes what is new of a login, and gives its key.
fn keep(file: &Path, scope: &str, before: &Value, renewed: Login) -> Result<String> {
    let mut logins = logins(file)?;
    let login = &logins[scope];
    // Grok may have signed in or renewed it meanwhile.
    if MARKS.iter().any(|field| login[field] != before[field]) {
        if is_current(login, None) {
            return Ok(text(login, "key").unwrap_or_default().into());
        }
        refuse!(
            { "says": "limits-changed", "name": "Grok" },
            "Grok login changed during renewal. Refresh to read the current login."
        );
    }
    let key = renewed["key"].as_str().unwrap_or_default().to_string();
    if let Some(Value::Object(login)) = logins.get_mut(scope) {
        login.extend(renewed);
    }
    if write_private(file, &serde_json::to_vec_pretty(&logins)?).is_err() {
        refuse!(
            { "says": "limits-unsaved", "name": "Grok" },
            "Grok login renewal could not save auth.json. Check its permissions and refresh."
        );
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_credits_are_a_share_of_a_budget_or_nothing_yet() {
        let used = |config: Value| credits(&json!({ "config": config })).map(|window| window.used_percent);
        assert_eq!(used(json!({ "creditUsagePercent": 130 })), Some(100.0));
        assert_eq!(used(json!({ "monthlyLimit": { "val": 200 }, "used": { "val": 50 } })), Some(25.0));
        assert_eq!(used(json!({ "monthlyLimit": { "val": 200 }, "used": {} })), Some(0.0));
        assert_eq!(used(json!({ "currentPeriod": { "end": "2026-10-04T12:00:00Z" } })), Some(0.0));
        assert_eq!(used(json!({ "monthlyLimit": { "val": 200 } })), None);
        assert_eq!(
            used(json!({ "creditUsagePercent": "3", "currentPeriod": { "end": "2026-10-04T12:00:00Z" } })),
            None
        );
    }
}
