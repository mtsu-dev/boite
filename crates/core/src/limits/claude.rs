//! What Anthropic says of the plan of a Claude account, for the login that Claude Code keeps in its folder.

use crate::{
    App, accounts,
    error::{Result, refuse},
    web,
};
use api::{
    Time,
    accounts::{Account, CreditKind, Credits, Limits, ResetCredits, Window},
};
use hyper::{
    Request, StatusCode,
    header::{ACCEPT, AUTHORIZATION, USER_AGENT},
    http::request::Builder,
};
use serde_json::Value;
use std::fs;

pub const API: &str = "https://api.anthropic.com/api";
/// The program of resets that a plan can have in reserve.
pub const PROGRAM: &str = "cedar_ember";

/// A request in the name of the account, as Claude Code itself makes it.
pub fn sign(app: &App, account: &Account, request: Builder) -> Result<Builder> {
    let login = fs::read(accounts::home(app, account)?.join(".credentials.json")).unwrap_or_default();
    let login: Value = serde_json::from_slice(&login).unwrap_or_default();
    let Some(token) = login["claudeAiOauth"]["accessToken"].as_str() else {
        refuse!("This Claude account has no subscription login. Connect it in Providers.");
    };
    let request = request
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .header(ACCEPT, "application/json");
    Ok(match version(app, account) {
        Some(version) => request.header(USER_AGENT, format!("claude-cli/{version} (external, cli)")),
        None => request,
    })
}

/// The version of the Claude Code that is here, once it is known. Anthropic tells of resets only to one that names it.
pub fn version(app: &App, account: &Account) -> Option<String> {
    app.providers.get(&account.provider_id).ok()?.version().map(String::from)
}

pub async fn ask(app: &'static App, account: &Account) -> Result<Limits> {
    let said = read(app, account).await?;
    app.read(|view| Ok(limits(&said, &|text| view.moment(text))))
}

pub async fn read(app: &App, account: &Account) -> Result<Value> {
    let request = sign(app, account, Request::get(format!("{API}/oauth/usage?{PROGRAM}=1")))?.body(vec![])?;
    let answer = web::send(request).await?;
    match answer.status() {
        status if status.is_success() => Ok(serde_json::from_slice(answer.body())?),
        StatusCode::TOO_MANY_REQUESTS => refuse!("Claude quota requests are rate limited. Retrying in five minutes."),
        status => refuse!("Claude quota request returned HTTP {}.", status.as_u16()),
    }
}

/// The resets in reserve that can be used now.
pub fn grants(said: &Value) -> impl Iterator<Item = &Value> {
    let program = &said[PROGRAM];
    let grants = program["grants"].as_array().into_iter().flatten().filter(|_| program["eligible"] == true);
    grants.filter(|grant| grant["paused"] != true && grant["resets_left"].as_u64().is_some_and(|left| left > 0))
}

fn limits(said: &Value, moment: &dyn Fn(&str) -> Option<Time>) -> Limits {
    let when = |value: &Value| value.as_str().and_then(moment);
    let window = |id: String, label: String, seen: &Value| {
        let used_percent = seen["utilization"].as_f64()?.clamp(0.0, 100.0);
        Some(Window {
            id,
            label,
            used_percent,
            resets_at: when(&seen["resets_at"]),
            primary: None,
            outside_percent: None,
        })
    };
    let mut windows: Vec<_> = said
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
            window(id.clone(), label, seen)
        })
        .collect();
    let scoped = said["limits"]["model_scoped"].as_array().into_iter().flatten();
    windows.extend(scoped.filter_map(|seen| {
        let name = seen["display_name"].as_str()?;
        window(format!("model:{name}"), format!("Weekly · {name}"), seen)
    }));
    let left = grants(said).filter_map(|grant| grant["resets_left"].as_u64()).sum::<u64>();
    let extra = &said["extra_usage"];
    Limits {
        windows,
        scoped_windows: None,
        reset_credits: (said[PROGRAM]["eligible"] == true).then(|| ResetCredits {
            available_count: left.try_into().unwrap_or(u32::MAX),
            next_expires_at: grants(said).filter_map(|grant| when(&grant["ends_at"])).min(),
        }),
        credits: extra.is_object().then(|| {
            let (limit, used) = (extra["monthly_limit"].as_f64(), extra["used_credits"].as_f64());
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
    use serde_json::json;

    #[test]
    fn a_plan_is_its_windows_its_resets_and_its_credits() {
        let said = json!({
            "five_hour": { "utilization": 12.5, "resets_at": "7" }, "seven_day": { "utilization": 101, "resets_at": null },
            "seven_day_opus": { "utilization": 3, "resets_at": "9" }, "seven_day_cowork": null, "other": { "utilization": 1 },
            "limits": { "model_scoped": [{ "display_name": "Fable", "utilization": 40, "resets_at": "8" }] },
            "extra_usage": { "is_enabled": true, "monthly_limit": 50, "used_credits": 20.5 },
            "cedar_ember": { "eligible": true, "grants": [
                { "id": "a", "paused": false, "resets_left": 2, "ends_at": "20" },
                { "id": "b", "paused": true, "resets_left": 1, "ends_at": "10" },
                { "id": "c", "paused": false, "resets_left": 1, "ends_at": "15" },
            ] },
        });
        let limits = limits(&said, &|text| text.parse().ok().map(Time));
        let shown: Vec<_> =
            limits.windows.iter().map(|w| (&*w.label, w.used_percent, w.resets_at.map(|at| at.0))).collect();
        assert_eq!(
            shown,
            [
                ("5 hours", 12.5, Some(7)),
                ("Weekly", 100.0, None),
                ("seven day opus", 3.0, Some(9)),
                ("Weekly · Fable", 40.0, Some(8)),
            ]
        );
        assert_eq!(limits.reset_credits, Some(ResetCredits { available_count: 3, next_expires_at: Some(Time(15)) }));
        assert_eq!(limits.credits.map(|credits| credits.remaining), Some(Some(29.5)));
    }
}
