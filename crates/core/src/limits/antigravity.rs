//! What Google says of the plan of an Antigravity account, for the sign-in that its server keeps. Nothing is started:
//! each launch of that server unpacks more than a gigabyte before it answers.

use super::{
    page::{self, window},
    variable,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    token, update,
};
use api::{
    Time,
    accounts::{Account, Limits, Window},
};
use bytes::Bytes;
use futures_util::future::join_all;
use hyper::{
    Request, Response, StatusCode,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{collections::HashMap, env::consts::ARCH, fs, path::Path, time::Duration};

const RENEWS: &str = "https://oauth2.googleapis.com/token";
/// Each knows a part of the groups, so both are asked.
const SERVERS: [&str; 2] = ["https://daily-cloudcode-pa.googleapis.com", "https://cloudcode-pa.googleapis.com"];
const MARGIN: Duration = Duration::from_secs(60);
const EXPIRED: &str = "The Antigravity sign-in expired. Sign in again in Providers.";

/// The keys that Google lent, by the sign-in they are for, and when each ends.
pub type Lent = Mutex<HashMap<String, (String, Time)>>;

struct SignIn {
    client: String,
    secret: String,
    refresh: String,
    project: Option<String>,
    /// Who asks for it.
    agent: String,
}

/// What the servers say for a key.
#[derive(Default)]
struct Said {
    windows: Vec<Window>,
    /// One of them does not take the key.
    refused: bool,
    /// Why one of them said nothing.
    failure: Option<Error>,
}

impl Said {
    fn lacks_gemini(&self) -> bool {
        !self.windows.iter().any(is_gemini)
    }

    /// Gemini is the group that a server leaves out: without it, a failure may be what hides it.
    fn is_whole(&self) -> bool {
        self.failure.is_none() || !self.lacks_gemini()
    }
}

impl SignIn {
    fn read(home: &Path, agent: String) -> Result<Self> {
        let file = fs::read(home.join("antigravity-acp/acp_token.json")).ok();
        let Some(file) = file.and_then(|text| serde_json::from_slice::<Value>(&text).ok()) else {
            refuse!(
                { "says": "limits-signed-out", "name": "Antigravity" },
                "Sign in to Antigravity in Providers to see its limits."
            );
        };
        let [client, secret, refresh, project] =
            ["client_id", "client_secret", "refresh_token", "project_id"].map(|field| text(&file[field]));
        let (Some(client), Some(secret), Some(refresh)) = (client, secret, refresh) else {
            refuse!(
                { "says": "limits-signed-out", "name": "Antigravity" },
                "The Antigravity sign-in file has no refresh token. Sign in again in Providers."
            );
        };
        Ok(Self { client, secret, refresh, project, agent })
    }

    /// Its name among the keys that were lent: another sign-in never has those of this one.
    fn name(&self) -> String {
        token::hash(format!("{}\0{}\0{}", self.client, self.refresh, self.project.as_deref().unwrap_or_default()))
    }

    async fn renew(&self, app: &App) -> Result<String> {
        let fields = [
            ("client_id", &*self.client),
            ("client_secret", &*self.secret),
            ("refresh_token", &*self.refresh),
            ("grant_type", "refresh_token"),
        ];
        let Some(said) = said(page::send(page::form(RENEWS, &fields)?).await)? else {
            refuse!({ "says": "limits-signed-out", "name": "Antigravity" }, "{EXPIRED}")
        };
        let lasts = said["expires_in"].as_f64().filter(|seconds| *seconds > 0.0);
        let (Some(key), Some(lasts)) = (text(&said["access_token"]), lasts) else {
            refuse!(
                { "says": "limits-signed-out", "name": "Antigravity" },
                "Google did not renew the Antigravity sign-in. Sign in again in Providers."
            );
        };
        let ends = Time(Time::now().0 + (lasts * 1000.0) as i64);
        app.limits.lent.lock().insert(self.name(), (key.clone(), ends));
        Ok(key)
    }

    async fn windows(&self, key: &str) -> Result<Said> {
        let mut found = self.ask(key, "retrieveUserQuotaSummary", groups).await?;
        // The models still have the limits that the summary of an account leaves out.
        if found.lacks_gemini() {
            let models = self.ask(key, "fetchAvailableModels", models).await?;
            let has_none = found.windows.is_empty();
            found.windows.extend(models.windows.into_iter().filter(|window| has_none || is_gemini(window)));
            found.refused |= models.refused;
            found.failure = models.failure.or(found.failure);
        }
        Ok(found)
    }

    async fn ask(&self, key: &str, what: &str, read: fn(&Value) -> Vec<Window>) -> Result<Said> {
        let body = self.project.as_ref().map_or_else(|| json!({}), |project| json!({ "project": project }));
        let mut answers = Vec::new();
        for server in SERVERS {
            let request = Request::post(format!("{server}/v1internal:{what}"))
                .header(AUTHORIZATION, format!("Bearer {key}"))
                .header(CONTENT_TYPE, "application/json")
                .header(ACCEPT, "application/json")
                .header(USER_AGENT, &self.agent)
                .body(serde_json::to_vec(&body)?)?;
            answers.push(page::send(request));
        }
        let mut found = Said::default();
        for answer in join_all(answers).await {
            // It does not serve this account or this question, now or later: it hides nothing.
            let is_no = |status| matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND);
            if answer.as_ref().is_some_and(|answer| is_no(answer.status())) {
                continue;
            }
            match said(answer) {
                Ok(Some(said)) => found.windows.extend(read(&said)),
                Ok(None) => found.refused = true,
                Err(error) => found.failure = Some(error),
            }
        }
        found.windows = highest(found.windows);
        Ok(found)
    }
}

/// The limits, and the failure that may hide others.
pub async fn ask(app: &'static App, account: &Account) -> Result<(Limits, Option<Error>)> {
    let home = variable(app, account, "GEMINI_HOME")?.or_else(|| account.isolation_dir.clone()).unwrap_or_default();
    let provider = app.providers.get(&account.provider_id)?;
    let release = provider.profile.install.as_ref().map(|install| &*install.version).or_else(|| provider.version());
    let agent = client(host::OS, ARCH, release.unwrap_or_default());
    let sign_in = SignIn::read(Path::new(&home), agent)?;
    let lent = app.limits.lent.lock().get(&sign_in.name()).cloned();
    let lent = lent.filter(|(_, ends)| *ends - Time::now() > MARGIN).map(|(key, _)| key);
    let is_old = lent.is_some();
    let key = match lent {
        Some(key) => key,
        None => sign_in.renew(app).await?,
    };
    let mut found = sign_in.windows(&key).await?;
    // Google can take a key back before its time. A new one that it refuses as well says that the sign-in is over.
    if found.windows.is_empty() && found.refused && is_old {
        found = sign_in.windows(&sign_in.renew(app).await?).await?;
    }
    if found.windows.is_empty() && found.refused {
        app.limits.lent.lock().remove(&sign_in.name());
        refuse!({ "says": "limits-signed-out", "name": "Antigravity" }, "{EXPIRED}");
    }
    let is_whole = found.is_whole();
    let Said { windows, failure, .. } = found;
    match failure.filter(|_| !is_whole) {
        Some(failure) if windows.is_empty() => Err(failure),
        None if windows.is_empty() => {
            refuse!(
                { "says": "limits-none", "name": "Antigravity" },
                "Antigravity did not return usable quota information. Retry in five minutes."
            )
        }
        failure => Ok((Limits { windows, ..Limits::default() }, failure)),
    }
}

/// The agent that a sign-in belongs to, in its own words. Google picks the groups it answers with by this name:
/// `antigravity/hub/1.0.0` gets none of Gemini.
fn client(system: &str, processor: &str, release: &str) -> String {
    let system = if system == "macos" { "darwin" } else { system };
    let processor = match processor {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    let release = release.trim_start_matches(|letter: char| !letter.is_ascii_digit());
    let who = format!("aidev_client; os_type={system}; arch={processor}; host_path=boite/{}", *update::VERSION);
    format!("antigravity/acp/{release} ({who}; proxy_client=antigravity/sdk)")
}

/// What a page says. Nothing when it does not take the sign-in, or the key.
fn said(answer: Option<Response<Bytes>>) -> Result<Option<Value>> {
    let Some(answer) = answer else {
        refuse!(
            { "says": "limits-offline", "name": "Antigravity" },
            "Antigravity usage request failed. Check the connection and retry."
        );
    };
    match answer.status() {
        StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => Ok(None),
        status if !status.is_success() => refuse!(
            { "says": "limits-http", "name": "Antigravity", "status": status.as_u16() },
            "Antigravity usage returned HTTP {}. Retry in five minutes.",
            status.as_u16()
        ),
        _ => match serde_json::from_slice(answer.body()) {
            Ok(said) => Ok(Some(said)),
            Err(_) => refuse!(
                { "says": "limits-unreadable", "name": "Antigravity" },
                "Antigravity returned an invalid usage response."
            ),
        },
    }
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(String::from)
}

/// `omitted` is what a quota with a reset and no fraction has left. Without it, nobody knows, and it is left out.
fn seen(id: &str, label: &str, quota: &Value, omitted: Option<f64>) -> Option<Window> {
    let left = match &quota["remainingFraction"] {
        Value::Null => omitted.filter(|_| window(id, label, 0.0, &quota["resetTime"]).resets_at.is_some()),
        left => left.as_f64(),
    };
    Some(window(id, label, (1.0 - left?.clamp(0.0, 1.0)) * 100.0, &quota["resetTime"]))
}

fn is_gemini(window: &Window) -> bool {
    window.id.starts_with("gemini-")
}

/// Of the windows that go by one name, the one that is used the most.
fn highest(all: Vec<Window>) -> Vec<Window> {
    let mut found: Vec<Window> = Vec::new();
    for window in all {
        match found.iter_mut().find(|other| other.id == window.id) {
            Some(other) if other.used_percent < window.used_percent => *other = window,
            Some(_) => {}
            None => found.push(window),
        }
    }
    found
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn groups(said: &Value) -> Vec<Window> {
    let grouped = list(&said["groups"]).any(|group| list(&group["buckets"]).next().is_some());
    let groups: Vec<_> = if grouped { list(&said["groups"]).collect() } else { vec![said] };
    let buckets = groups.into_iter().flat_map(|group| list(&group["buckets"]).map(move |bucket| (group, bucket)));
    let windows = buckets.filter(|(_, bucket)| bucket["disabled"] != true).filter_map(|(group, bucket)| {
        let id = text(&bucket["bucketId"])?;
        let family = text(&group["displayName"]).filter(|_| grouped).unwrap_or_else(|| match &*id {
            id if id.starts_with("gemini-") => "Gemini".into(),
            id if id.starts_with("3p-") => "Claude and GPT".into(),
            id => id.into(),
        });
        let period = match bucket["window"].as_str() {
            Some("5h") => "5 hours".into(),
            Some("weekly") => "Weekly".into(),
            _ => text(&bucket["displayName"]).unwrap_or_else(|| "Quota".into()),
        };
        seen(&id, &format!("{family} · {period}"), bucket, None)
    });
    windows.collect()
}

/// The fraction of a model is a plain number of proto3, which its JSON leaves out at zero. That of a bucket is optional,
/// and written at zero.
fn models(said: &Value) -> Vec<Window> {
    let family = |id: &str, model: &Value| match model["modelProvider"].as_str() {
        provider if provider == Some("MODEL_PROVIDER_GOOGLE") || id.starts_with("gemini-") => {
            Some(if id.contains("argon") { "Gemini Argon" } else { "Gemini" })
        }
        Some("MODEL_PROVIDER_ANTHROPIC") => Some("Claude"),
        _ if id.starts_with("claude-") => Some("Claude"),
        Some("MODEL_PROVIDER_OPENAI") => Some("GPT"),
        _ if id.starts_with("gpt-") => Some("GPT"),
        _ => None,
    };
    let models = said["models"].as_object().into_iter().flatten();
    let named = models.filter_map(|(id, model)| Some((family(id, model)?, model)));
    let windows = named.flat_map(|(family, model)| {
        [("quota", "Quota", "quotaInfo"), ("weekly", "Weekly", "weeklyQuotaInfo")].map(|(id, label, field)| {
            let id = format!("{}-{id}", family.to_lowercase().replace(' ', "-"));
            seen(&id, &format!("{family} · {label}"), &model[field], Some(0.0))
        })
    });
    windows.flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_its_groups_or_else_its_models() {
        let shown = |windows: Vec<Window>| {
            let windows = highest(windows).into_iter();
            windows.map(|window| (window.id, window.label, window.used_percent.round())).collect::<Vec<_>>()
        };
        let row = |id: &str, label: &str, used: f64| (id.to_string(), label.to_string(), used);
        let bucket =
            |id: &str, window: &str, left: f64| json!({ "bucketId": id, "window": window, "remainingFraction": left });
        let grouped = json!({ "groups": [
            { "displayName": "Gemini 3", "buckets": [bucket("a", "5h", 0.75), bucket("a", "5h", 0.5)] },
            { "buckets": [bucket("3p-x", "weekly", 1.0), { "bucketId": "off", "disabled": true, "remainingFraction": 1 }] },
        ] });
        let expected = [row("a", "Gemini 3 · 5 hours", 50.0), row("3p-x", "Claude and GPT · Weekly", 0.0)];
        assert_eq!(shown(groups(&grouped)), expected);
        let bare = json!({ "buckets": [bucket("gemini-x", "", 0.25)] });
        assert_eq!(shown(groups(&bare)), [row("gemini-x", "Gemini · Quota", 75.0)]);
        let models = models(&json!({ "models": {
            "claude-x": { "quotaInfo": { "remainingFraction": 0.9 }, "weeklyQuotaInfo": { "remainingFraction": 0.2 } },
            "claude-y": { "quotaInfo": { "remainingFraction": 0.4 } },
            "other": { "quotaInfo": { "remainingFraction": 0.1 } },
            "gemini-4-argon": { "quotaInfo": { "remainingFraction": 0.4 } },
            "gemini-4-neon": { "quotaInfo": { "resetTime": "2030-01-01T05:00:00Z" } },
            "gemini-unread": { "weeklyQuotaInfo": {} },
        } }));
        let expected = [
            row("claude-quota", "Claude · Quota", 60.0),
            row("claude-weekly", "Claude · Weekly", 80.0),
            row("gemini-argon-quota", "Gemini Argon · Quota", 60.0),
            row("gemini-quota", "Gemini · Quota", 100.0),
        ];
        assert_eq!(shown(models), expected);
        let unknown = json!({ "buckets": [{ "bucketId": "gemini-5h", "resetTime": "2030-01-01T05:00:00Z" }] });
        assert_eq!(shown(groups(&unknown)), [], "a bucket says it when nothing is left");
    }

    #[test]
    fn a_failure_hides_nothing_beside_gemini() {
        let said = |id: &str| Said {
            windows: vec![window(id, id, 0.0, &Value::Null)],
            failure: Some(Error::Refused("busy".into())),
            ..Said::default()
        };
        assert!(said("gemini-5h").is_whole(), "an account may have no other group");
        assert!(!said("3p-5h").is_whole());
    }

    #[test]
    fn google_hears_the_agent_of_the_sign_in() {
        let said = |system: &str, processor: &str| {
            let who = format!("aidev_client; os_type={system}; arch={processor}; host_path=boite/{}", *update::VERSION);
            format!("antigravity/acp/1.5.2 ({who}; proxy_client=antigravity/sdk)")
        };
        let client = |system: &str, processor: &str| client(system, processor, "agy_acp_server_1.5.2");
        assert_eq!(client("macos", "aarch64"), said("darwin", "arm64"));
        assert_eq!(client("windows", "x86_64"), said("windows", "amd64"));
        assert_eq!(client("linux", "x86_64"), said("linux", "amd64"));
    }
}
