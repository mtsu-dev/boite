//! What Anthropic says of the plan of a Claude account, for the login that Claude Code keeps in its folder. Where there
//! is no such file, or its token is over, Claude Code itself says it: only that program can read the keychain of a Mac
//! and renew its own login.

use super::{
    is_something,
    page::{self, window},
};
use crate::{
    App, accounts, ask,
    errand::Said,
    error::{Result, refuse},
};
use agents::{Out, Session};
use api::{
    Time,
    accounts::{Account, CreditKind, Credits, Limits, ResetCredits, Window},
};
use hyper::{
    Request, StatusCode,
    header::{ACCEPT, AUTHORIZATION, USER_AGENT},
    http::request::Builder,
};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::{fs, mem::take, time::Duration};
use tokio::time::timeout;

pub const API: &str = "https://api.anthropic.com/api";
/// The program of resets that a plan can have in reserve.
pub const PROGRAM: &str = "cedar_ember";
/// How long Claude Code may take to say it. Nothing else it does in there has a use.
const PATIENCE: Duration = Duration::from_secs(20);
const NO_LOGIN: &str = "This Claude account has no subscription login. Connect it in Providers.";

/// A request in the name of the account, as Claude Code itself makes it.
pub fn sign(app: &App, account: &Account, token: &str, request: Builder) -> Builder {
    let request = request
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .header(ACCEPT, "application/json");
    match version(app, account) {
        Some(version) => request.header(USER_AGENT, format!("claude-cli/{version} (external, cli)")),
        None => request,
    }
}

/// The version of the Claude Code that is here, once it is known. Anthropic tells of resets only to one that names it.
pub fn version(app: &App, account: &Account) -> Option<String> {
    app.providers.get(&account.provider_id).ok()?.version().map(String::from)
}

/// What the file of its login says, if it has one.
pub fn login(app: &App, account: &Account) -> Result<Option<Value>> {
    let file = fs::read(accounts::home(app, account)?.join(".credentials.json"));
    Ok(file.ok().and_then(|text| serde_json::from_slice(&text).ok()))
}

pub async fn ask(app: &'static App, account: &Account) -> Result<Limits> {
    let said = match login(app, account)? {
        Some(login) => match login["claudeAiOauth"]["accessToken"].as_str().filter(|token| !token.is_empty()) {
            Some(token) => read(app, account, token).await?.map(|said| limits(&said)),
            None => refuse!({ "says": "limits-signed-out", "name": "Claude" }, "{NO_LOGIN}"),
        },
        None => None,
    };
    match said.filter(is_something) {
        Some(limits) => Ok(limits),
        None => Ok(limits(&from_program(app, account).await?)),
    }
}

async fn read(app: &App, account: &Account, token: &str) -> Result<Option<Value>> {
    let request = sign(app, account, token, Request::get(format!("{API}/oauth/usage?{PROGRAM}=1")));
    let Some(answer) = page::send(request.body(vec![])?).await else {
        refuse!(
            { "says": "limits-offline", "name": "Claude" },
            "Claude quota request failed. Check the connection and retry."
        );
    };
    match answer.status() {
        StatusCode::UNAUTHORIZED => Ok(None),
        StatusCode::TOO_MANY_REQUESTS => refuse!(
            { "says": "limits-busy", "name": "Claude" },
            "Claude quota requests are rate limited. Retrying in five minutes."
        ),
        status if !status.is_success() => refuse!(
            { "says": "limits-http", "name": "Claude", "status": status.as_u16() },
            "Claude quota request returned HTTP {}.",
            status.as_u16()
        ),
        _ => match serde_json::from_slice(answer.body()) {
            Ok(said) => Ok(Some(said)),
            Err(_) => {
                refuse!({ "says": "limits-unreadable", "name": "Claude" }, "Claude returned an invalid quota response.")
            }
        },
    }
}

/// The same from Claude Code, which starts no turn for it.
async fn from_program(app: &'static App, account: &Account) -> Result<Value> {
    let (protocol, session, mut errand) = ask::start(app, account, Session { bare: true, ..Session::default() })?;
    let mut out = Out::default();
    let _codec = protocol.open(&session, &mut out);
    let request = json!({ "subtype": "get_usage", "skip_behaviors": true });
    out.send(&json!({ "type": "control_request", "request_id": PROGRAM, "request": request }));
    errand.write(take(&mut out.stdin));
    let answer = async {
        let mut complaint = String::new();
        loop {
            match errand.next().await {
                Said::Line(line) => {
                    let line: Value = serde_json::from_str(&line).unwrap_or_default();
                    let answer = &line["response"];
                    if line["type"] == "control_response" && answer["request_id"] == PROGRAM {
                        return Ok(answer["response"].clone());
                    }
                }
                Said::Complaint(line) => complaint = line,
                Said::Ended { .. } => refuse!(
                    { "says": "limits-ended", "name": "Claude", "why": complaint },
                    "Claude ended before it said its limits. {complaint}"
                ),
            }
        }
    };
    let said = match timeout(PATIENCE, answer).await {
        Ok(said) => said?,
        Err(_) => refuse!(
            { "says": "limits-late", "name": "Claude", "seconds": PATIENCE.as_secs() },
            "Claude quota timed out after {} seconds",
            PATIENCE.as_secs()
        ),
    };
    if said["rate_limits_available"] != true {
        refuse!({ "says": "limits-signed-out", "name": "Claude" }, "{NO_LOGIN}");
    }
    Ok(said)
}

/// The resets in reserve that can be used now, with the moment each is lost.
pub fn grants(said: &Value) -> Vec<(&Value, Option<Timestamp>)> {
    let program = &said[PROGRAM];
    let all = program["grants"].as_array().into_iter().flatten().filter(|_| program["eligible"] == true);
    let ready = all.filter(|grant| {
        matches!(&grant["paused"], Value::Null | Value::Bool(false))
            && grant["usable_now"] == true
            && grant["resets_left"].as_u64().is_some_and(|left| left > 0)
            && grant["id"].as_str().is_some_and(is_grant)
    });
    let live = ready.filter_map(|grant| match &grant["ends_at"] {
        Value::Null => Some((grant, None)),
        // One whose end cannot be read may be over.
        ends => Some((grant, Some(ends.as_str()?.parse::<Timestamp>().ok().filter(|ends| *ends > Timestamp::now())?))),
    });
    live.collect()
}

pub fn is_grant(id: &str) -> bool {
    (1..=40).contains(&id.len())
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
}

/// The first to be lost. One that never ends can wait.
pub fn next_grant(said: &Value) -> Option<&Value> {
    let grants = grants(said).into_iter();
    grants.min_by_key(|(_, ends)| ends.unwrap_or(Timestamp::MAX)).map(|(grant, _)| grant)
}

fn limits(said: &Value) -> Limits {
    let plan = if said["rate_limits"].is_null() { said } else { &said["rate_limits"] };
    let of = |id: String, label: String, seen: &Value| {
        Some(window(&id, &label, seen["utilization"].as_f64()?, &seen["resets_at"]))
    };
    let mut windows: Vec<Window> = plan
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(id, _)| id.starts_with("five_hour") || id.starts_with("seven_day"))
        .filter_map(|(id, seen)| {
            let label = match &**id {
                "five_hour" => "5 hours".into(),
                "seven_day" => "Weekly".into(),
                other => other.replace('_', " "),
            };
            of(id.clone(), label, seen)
        })
        .collect();
    let scoped = [&plan["model_scoped"], &plan["limits"]["model_scoped"]].into_iter().filter_map(Value::as_array);
    windows.extend(scoped.flatten().filter_map(|seen| {
        let name = seen["display_name"].as_str()?;
        of(format!("model:{name}"), format!("Weekly · {name}"), seen)
    }));
    let grants = grants(said);
    let left = grants.iter().filter_map(|(grant, _)| grant["resets_left"].as_u64()).sum::<u64>();
    let program = &said[PROGRAM];
    let extra = &said["extra_usage"];
    Limits {
        windows,
        scoped_windows: None,
        reset_credits: (program["eligible"].is_boolean() && program["grants"].is_array()).then(|| ResetCredits {
            available_count: left.try_into().unwrap_or(u32::MAX),
            next_expires_at: grants.iter().filter_map(|(_, ends)| *ends).min().map(|at| Time(at.as_millisecond())),
        }),
        credits: extra["is_enabled"].is_boolean().then(|| {
            let amount = |field: &str| extra[field].as_f64().filter(|amount| *amount >= 0.0);
            let (limit, used) = (amount("monthly_limit"), amount("used_credits"));
            Credits {
                kind: CreditKind::Budget,
                enabled: extra["is_enabled"].as_bool(),
                remaining: limit.zip(used).map(|(limit, used)| (limit - used).max(0.0)),
                limit,
                unlimited: false,
            }
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_its_windows_its_resets_and_its_credits() {
        let grant = |id: &str, left: u32, ends: &str| json!({ "id": id, "paused": false, "usable_now": true, "resets_left": left, "ends_at": ends });
        let mut paused = grant("b", 1, "2098-01-01T00:00:00Z");
        paused["paused"] = json!(true);
        let mut later = grant("later", 1, "2098-01-01T00:00:00Z");
        later["usable_now"] = json!(false);
        let said = json!({
            "five_hour": { "utilization": 12.5, "resets_at": "1970-01-01T00:00:07Z" },
            "seven_day": { "utilization": 101, "resets_at": null },
            "seven_day_opus": { "utilization": 3, "resets_at": 9 }, "seven_day_cowork": null, "other": { "utilization": 1 },
            "model_scoped": [{ "display_name": "Fable", "utilization": 40, "resets_at": "1970-01-01T00:00:08Z" }],
            "extra_usage": { "is_enabled": true, "monthly_limit": 50, "used_credits": 20.5 },
            "cedar_ember": { "eligible": true, "grants": [
                grant("a", 2, "2099-01-01T00:00:00Z"), paused, later, grant("c", 1, "2098-06-01T00:00:00Z"),
                grant("gone", 4, "2020-01-01T00:00:00Z"), grant("Not one", 4, "2099-01-01T00:00:00Z"),
            ] },
        });
        let found = limits(&said);
        let shown: Vec<_> =
            found.windows.iter().map(|w| (&*w.label, w.used_percent, w.resets_at.map(|at| at.0))).collect();
        let expected = [
            ("5 hours", 12.5, Some(7000)),
            ("Weekly", 100.0, None),
            ("seven day opus", 3.0, Some(9000)),
            ("Weekly · Fable", 40.0, Some(8000)),
        ];
        assert_eq!(shown, expected);
        assert_eq!(limits(&json!({ "rate_limits": said })).windows, found.windows, "as Claude Code wraps it");
        assert_eq!(found.reset_credits.map(|resets| resets.available_count), Some(3));
        assert_eq!(next_grant(&said).map(|grant| grant["id"].clone()), Some(json!("c")));
        assert_eq!(found.credits.map(|credits| credits.remaining), Some(Some(29.5)));
    }
}
