//! What Google says of the plan of an Antigravity account, for the sign-in that its server keeps. Nothing is started:
//! each launch of that server unpacks more than a gigabyte before it answers.

use super::{
    page::{self, window},
    variable,
};
use crate::{
    App,
    error::{Result, refuse},
    token,
};
use api::{
    Time,
    accounts::{Account, Limits, Window},
};
use futures_util::future::join_all;
use hyper::{
    Request, StatusCode,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, USER_AGENT},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{collections::HashMap, env::consts, fs, path::Path, time::Duration};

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
}

impl SignIn {
    fn read(home: &Path) -> Result<Self> {
        let file = fs::read(home.join("antigravity-acp/acp_token.json")).ok();
        let Some(file) = file.and_then(|text| serde_json::from_slice::<Value>(&text).ok()) else {
            refuse!("Sign in to Antigravity in Providers to see its limits.");
        };
        let [client, secret, refresh, project] =
            ["client_id", "client_secret", "refresh_token", "project_id"].map(|field| text(&file[field]));
        let (Some(client), Some(secret), Some(refresh)) = (client, secret, refresh) else {
            refuse!("The Antigravity sign-in file has no refresh token. Sign in again in Providers.");
        };
        Ok(Self { client, secret, refresh, project })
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
        let Some(answer) = page::send(page::form(RENEWS, &fields)?).await else {
            refuse!("Antigravity usage request failed. Check the connection and retry.");
        };
        match answer.status() {
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => refuse!("{EXPIRED}"),
            status if !status.is_success() => {
                refuse!("Antigravity usage returned HTTP {}. Retry in five minutes.", status.as_u16())
            }
            _ => {}
        }
        let Ok(said) = serde_json::from_slice::<Value>(answer.body()) else {
            refuse!("Antigravity returned an invalid usage response.");
        };
        let lasts = said["expires_in"].as_f64().filter(|seconds| *seconds > 0.0);
        let (Some(key), Some(lasts)) = (text(&said["access_token"]), lasts) else {
            refuse!("Google did not renew the Antigravity sign-in. Sign in again in Providers.");
        };
        let ends = Time(Time::now().0 + (lasts * 1000.0) as i64);
        app.limits.lent.lock().insert(self.name(), (key.clone(), ends));
        Ok(key)
    }

    /// The windows for a key, and whether a server refused it.
    async fn windows(&self, key: &str) -> Result<(Vec<Window>, bool)> {
        let (found, refused) = self.ask(key, "retrieveUserQuotaSummary", groups).await?;
        if !found.is_empty() {
            return Ok((found, refused));
        }
        // An account that has no summary still has the limits of its models.
        let (found, also) = self.ask(key, "fetchAvailableModels", models).await?;
        Ok((found, refused || also))
    }

    async fn ask(&self, key: &str, what: &str, read: fn(&Value) -> Vec<Window>) -> Result<(Vec<Window>, bool)> {
        let body = self.project.as_ref().map_or_else(|| json!({}), |project| json!({ "project": project }));
        let agent = client(consts::OS, consts::ARCH);
        let mut answers = Vec::new();
        for server in SERVERS {
            let request = Request::post(format!("{server}/v1internal:{what}"))
                .header(AUTHORIZATION, format!("Bearer {key}"))
                .header(CONTENT_TYPE, "application/json")
                .header(ACCEPT, "application/json")
                .header(USER_AGENT, &agent)
                .body(serde_json::to_vec(&body)?)?;
            answers.push(page::send(request));
        }
        let (mut found, mut refused) = (Vec::new(), false);
        // One that fails says nothing: the other may answer.
        for answer in join_all(answers).await.into_iter().flatten() {
            refused |= matches!(answer.status(), StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED);
            if answer.status().is_success() {
                found.extend(read(&serde_json::from_slice(answer.body()).unwrap_or_default()));
            }
        }
        Ok((highest(found), refused))
    }
}

/// Who asks, in the words of Node for a system and a processor: Google has known no other from here.
fn client(system: &str, processor: &str) -> String {
    let system = match system {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };
    let processor = match processor {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("antigravity/hub/1.0.0 (aidev_client; os_type={system}; arch={processor}; cl=963137146)")
}

pub async fn ask(app: &'static App, account: &Account) -> Result<Limits> {
    let home = variable(app, account, "GEMINI_HOME")?.or_else(|| account.isolation_dir.clone()).unwrap_or_default();
    let sign_in = SignIn::read(Path::new(&home))?;
    let lent = app.limits.lent.lock().get(&sign_in.name()).cloned();
    let lent = lent.filter(|(_, ends)| *ends - Time::now() > MARGIN).map(|(key, _)| key);
    let is_old = lent.is_some();
    let key = match lent {
        Some(key) => key,
        None => sign_in.renew(app).await?,
    };
    let (mut windows, mut refused) = sign_in.windows(&key).await?;
    // Google can take a key back before its time. A new one that it refuses as well says that the sign-in is over.
    if windows.is_empty() && refused && is_old {
        (windows, refused) = sign_in.windows(&sign_in.renew(app).await?).await?;
    }
    if windows.is_empty() && refused {
        app.limits.lent.lock().remove(&sign_in.name());
        refuse!("{EXPIRED}");
    }
    if windows.is_empty() {
        refuse!("Antigravity did not return usable quota information. Retry in five minutes.");
    }
    Ok(Limits { windows, ..Limits::default() })
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(String::from)
}

fn seen(id: String, label: String, quota: &Value) -> Option<Window> {
    let left = quota["remainingFraction"].as_f64()?.clamp(0.0, 1.0);
    Some(window(&id, &label, (1.0 - left) * 100.0, &quota["resetTime"]))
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
        seen(id, format!("{family} · {period}"), bucket)
    });
    windows.collect()
}

fn models(said: &Value) -> Vec<Window> {
    let family = |id: &str, model: &Value| match model["modelProvider"].as_str() {
        Some("MODEL_PROVIDER_GOOGLE") => Some("Gemini"),
        _ if id.starts_with("gemini-") => Some("Gemini"),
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
            seen(format!("{}-{id}", family.to_lowercase()), format!("{family} · {label}"), &model[field])
        })
    });
    windows.flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_hears_the_words_of_node() {
        let said = |system: &str, processor: &str| {
            format!("antigravity/hub/1.0.0 (aidev_client; os_type={system}; arch={processor}; cl=963137146)")
        };
        assert_eq!(client("macos", "aarch64"), said("darwin", "arm64"));
        assert_eq!(client("windows", "x86_64"), said("win32", "x64"));
        assert_eq!(client("linux", "x86_64"), said("linux", "x64"));
    }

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
        } }));
        let expected = [row("claude-quota", "Claude · Quota", 60.0), row("claude-weekly", "Claude · Weekly", 80.0)];
        assert_eq!(shown(models), expected);
    }
}
