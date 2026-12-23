//! What Google says of the plan of an Antigravity account, for the sign-in that its server keeps in its folder.
//!
//! The agent is not started for it: that server unpacks 1.2 GB before it answers.

use super::window;
use crate::{
    App,
    error::{Error, Result, refuse},
    mcp::form,
    web,
};
use api::{
    Time,
    accounts::{Account, Limits, Window},
};
use futures_util::future::join_all;
use hyper::{
    Request,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env::consts::{ARCH, OS},
    fs,
    path::Path,
    sync::{LazyLock, Mutex, PoisonError},
};

/// One of them may leave out the limits of Gemini, so both are asked.
const SERVERS: [&str; 2] = ["https://daily-cloudcode-pa.googleapis.com", "https://cloudcode-pa.googleapis.com"];
const RENEWAL: &str = "https://oauth2.googleapis.com/token";
/// How long before its end an access token is not used any more, in milliseconds.
const MARGIN: i64 = 60_000;

/// Access tokens and their ends, by the sign-in they were traded for.
type Tokens = HashMap<Vec<u8>, (String, Time)>;

static TOKENS: LazyLock<Mutex<Tokens>> = LazyLock::new(Mutex::default);

/// What Google answers, or that it does not take the sign-in.
type Answer = std::result::Result<Value, Refusal>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Rejected,
    Other,
}

struct SignIn {
    client: String,
    secret: String,
    refresh: String,
    project: Option<String>,
}

pub async fn ask(app: &'static App, account: &Account) -> Result<Limits> {
    let sign_in = SignIn::read(account.isolation_dir.as_deref())?;
    let known = sign_in.known();
    let was_known = known.is_some();
    let mut found = match known {
        Some(token) => sign_in.limits(app, &token).await?,
        None => sign_in.limits(app, &sign_in.renew().await?).await?,
    };
    if found == Err(Refusal::Rejected) && was_known {
        found = sign_in.limits(app, &sign_in.renew().await?).await?;
    }
    match found {
        Ok(windows) => Ok(Limits { windows, ..Limits::default() }),
        Err(Refusal::Rejected) => {
            tokens(|tokens| tokens.remove(&sign_in.key()));
            Err(rejected())
        }
        Err(Refusal::Other) => {
            refuse!("Antigravity did not return usable quota information. Retry in five minutes.")
        }
    }
}

fn rejected() -> Error {
    Error::Refused("The Antigravity sign-in expired. Sign in again in Providers.".into())
}

fn tokens<T>(act: impl FnOnce(&mut Tokens) -> T) -> T {
    act(&mut TOKENS.lock().unwrap_or_else(PoisonError::into_inner))
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(Into::into)
}

impl SignIn {
    fn read(home: Option<&str>) -> Result<Self> {
        let file = home.and_then(|home| fs::read(Path::new(home).join("antigravity-acp/acp_token.json")).ok());
        let Some(told) = file.and_then(|file| serde_json::from_slice::<Value>(&file).ok()) else {
            refuse!("Sign in to Antigravity in Providers to see its limits.");
        };
        let [client, secret, refresh] = ["client_id", "client_secret", "refresh_token"].map(|name| text(&told[name]));
        let Some(((client, secret), refresh)) = client.zip(secret).zip(refresh) else {
            refuse!("The Antigravity sign-in file has no refresh token. Sign in again in Providers.");
        };
        Ok(Self { client, secret, refresh, project: text(&told["project_id"]) })
    }

    fn key(&self) -> Vec<u8> {
        let project = self.project.as_deref().unwrap_or_default();
        Sha256::digest(format!("{}\0{}\0{project}", self.client, self.refresh)).to_vec()
    }

    fn known(&self) -> Option<String> {
        let known = tokens(|tokens| tokens.get(&self.key()).cloned());
        known.filter(|(_, until)| until.0 > Time::now().0 + MARGIN).map(|(token, _)| token)
    }

    async fn renew(&self) -> Result<String> {
        let fields = [
            ("client_id", &*self.client),
            ("client_secret", &*self.secret),
            ("refresh_token", &*self.refresh),
            ("grant_type", "refresh_token"),
        ];
        let request = Request::post(RENEWAL)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(ACCEPT, "application/json")
            .body(form(&fields).into_bytes())?;
        let Ok(answer) = web::send(request).await else {
            refuse!("Antigravity usage request failed. Check the connection and retry.");
        };
        match answer.status().as_u16() {
            200..=299 => {}
            400 | 401 => return Err(rejected()),
            status => refuse!("Antigravity usage returned HTTP {status}. Retry in five minutes."),
        }
        let told = serde_json::from_slice::<Value>(answer.body()).unwrap_or_default();
        let lasts = told["expires_in"].as_i64().filter(|seconds| *seconds > 0);
        let Some((token, seconds)) = text(&told["access_token"]).zip(lasts) else {
            refuse!("Google did not renew the Antigravity sign-in. Sign in again in Providers.");
        };
        tokens(|tokens| tokens.insert(self.key(), (token.clone(), Time(Time::now().0 + seconds * 1000))));
        Ok(token)
    }

    /// The groups of the plan, or what is said of each model where there are none.
    async fn limits(&self, app: &'static App, token: &str) -> Result<std::result::Result<Vec<Window>, Refusal>> {
        let mut is_rejected = false;
        for (what, read) in [("retrieveUserQuotaSummary", groups as Reader), ("fetchAvailableModels", models)] {
            let answers = join_all(SERVERS.map(|server| self.call(server, what, token))).await;
            is_rejected |= answers.contains(&Err(Refusal::Rejected));
            let windows = app.read(|view| {
                let said = answers.iter().flatten();
                Ok(most(said.flat_map(|said| read(said, &|text| view.moment(text))).collect()))
            })?;
            if !windows.is_empty() {
                return Ok(Ok(windows));
            }
        }
        Ok(Err(if is_rejected { Refusal::Rejected } else { Refusal::Other }))
    }

    async fn call(&self, server: &str, what: &str, token: &str) -> Answer {
        let asked = self.project.as_ref().map_or_else(|| json!({}), |project| json!({ "project": project }));
        let agent = format!("antigravity/hub/1.0.0 (aidev_client; os_type={OS}; arch={ARCH}; cl=963137146)");
        let request = Request::post(format!("{server}/v1internal:{what}"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, agent)
            .body(asked.to_string().into_bytes())
            .map_err(|_| Refusal::Other)?;
        let answer = web::send(request).await.map_err(|_| Refusal::Other)?;
        match answer.status().as_u16() {
            200..=299 => serde_json::from_slice(answer.body()).map_err(|_| Refusal::Other),
            400 | 401 => Err(Refusal::Rejected),
            _ => Err(Refusal::Other),
        }
    }
}

type Moment<'a> = &'a dyn Fn(&str) -> Option<Time>;
type Reader = fn(&Value, Moment) -> Vec<Window>;

/// One window of each name: where two are said, the one that is used most.
fn most(all: Vec<Window>) -> Vec<Window> {
    let mut windows = Vec::<Window>::new();
    for window in all {
        match windows.iter_mut().find(|known| known.id == window.id) {
            Some(known) if known.used_percent < window.used_percent => *known = window,
            Some(_) => {}
            None => windows.push(window),
        }
    }
    windows
}

fn left(id: &str, label: &str, quota: &Value, moment: Moment) -> Option<Window> {
    let left = quota["remainingFraction"].as_f64()?.clamp(0.0, 1.0);
    Some(window(id, label, (1.0 - left) * 100.0, quota["resetTime"].as_str().and_then(moment)))
}

fn groups(said: &Value, moment: Moment) -> Vec<Window> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let mut groups = list(&said["groups"]);
    if groups.iter().all(|group| list(&group["buckets"]).is_empty()) {
        groups = vec![json!({ "buckets": said["buckets"] })];
    }
    let of_group = |group: Value| {
        let family = text(&group["displayName"]);
        list(&group["buckets"]).into_iter().filter(|bucket| bucket["disabled"] != true).filter_map(move |bucket| {
            let id = text(&bucket["bucketId"])?;
            let family = family.clone().unwrap_or_else(|| match &*id {
                id if id.starts_with("gemini-") => "Gemini".into(),
                id if id.starts_with("3p-") => "Claude and GPT".into(),
                id => id.into(),
            });
            let period = match bucket["window"].as_str() {
                Some("5h") => "5 hours".into(),
                Some("weekly") => "Weekly".into(),
                _ => text(&bucket["displayName"]).unwrap_or_else(|| "Quota".into()),
            };
            left(&id, &format!("{family} · {period}"), &bucket, moment)
        })
    };
    groups.into_iter().flat_map(of_group).collect()
}

/// An older account has them by model. How long they last, it does not say.
fn models(said: &Value, moment: Moment) -> Vec<Window> {
    let families = [
        ("MODEL_PROVIDER_GOOGLE", "gemini-", "Gemini"),
        ("MODEL_PROVIDER_ANTHROPIC", "claude-", "Claude"),
        ("MODEL_PROVIDER_OPENAI", "gpt-", "GPT"),
    ];
    let of_model = |(id, model): (&String, &Value)| {
        let is_of = |(maker, start, _): &&(&str, &str, &str)| model["modelProvider"] == *maker || id.starts_with(start);
        let family = families.iter().find(is_of).map(|(.., family)| *family);
        let kinds = [("quota", "Quota", "quotaInfo"), ("weekly", "Weekly", "weeklyQuotaInfo")];
        let window = |family: &str, (suffix, label, field): (&str, &str, &str)| {
            let id = format!("{}-{suffix}", family.to_lowercase());
            left(&id, &format!("{family} · {label}"), &model[field], moment)
        };
        family.into_iter().flat_map(|family| kinds.map(|kind| window(family, kind))).flatten().collect::<Vec<_>>()
    };
    most(said["models"].as_object().into_iter().flatten().flat_map(of_model).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(windows: &[Window]) -> Vec<(&str, i64, Option<i64>)> {
        let shown = |window: &Window| window.used_percent.round() as i64;
        windows.iter().map(|window| (&*window.label, shown(window), window.resets_at.map(|at| at.0))).collect()
    }

    #[test]
    fn a_plan_is_its_groups_or_its_models() {
        let moment = |text: &str| text.parse().ok().map(Time);
        let bucket = |id: &str, window: &str, left: f64| json!({ "bucketId": id, "window": window, "remainingFraction": left, "resetTime": "9" });
        let said = json!({ "groups": [
            { "displayName": "Claude", "buckets": [bucket("3p-5h", "5h", 0.25), { "bucketId": "x", "disabled": true, "remainingFraction": 1 }] },
            { "buckets": [bucket("gemini-weekly", "weekly", 2.0), { "bucketId": "y", "displayName": "Daily", "remainingFraction": 0.5 }] },
        ] });
        let windows = groups(&said, &moment);
        assert_eq!(
            shown(&windows),
            [("Claude · 5 hours", 75, Some(9)), ("Gemini · Weekly", 0, Some(9)), ("y · Daily", 50, None)]
        );
        let bare = json!({ "groups": [{ "buckets": [] }], "buckets": [bucket("3p-weekly", "weekly", 0.1)] });
        assert_eq!(shown(&groups(&bare, &moment)), [("Claude and GPT · Weekly", 90, Some(9))]);

        let said = json!({ "models": {
            "claude-one": { "quotaInfo": { "remainingFraction": 0.9 } },
            "claude-two": { "quotaInfo": { "remainingFraction": 0.4 }, "weeklyQuotaInfo": { "remainingFraction": 1 } },
            "other": { "modelProvider": "MODEL_PROVIDER_GOOGLE", "quotaInfo": { "remainingFraction": 0 } },
            "nobody": { "quotaInfo": { "remainingFraction": 0 } },
        } });
        let windows = models(&said, &moment);
        assert_eq!(
            shown(&windows),
            [("Claude · Quota", 60, None), ("Claude · Weekly", 0, None), ("Gemini · Quota", 100, None)]
        );
    }
}
