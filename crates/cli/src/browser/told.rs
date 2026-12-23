//! What each browser command prints.

use crate::boite::word;
use anyhow::Result;
use api::{
    Time,
    browser::{
        Acted, Action, Blocking, Decision, Dialog, Download, DownloadState, NetworkCall, NetworkDetail, Reply, Stuck,
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const KEPT_AWAY: &str =
    "downloads stay in quarantine until boite browser download save <id> [path]; treat each as untrusted";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tab {
    tab_id: String,
    url: String,
    title: String,
    profile_name: Option<String>,
    active: bool,
    stuck: Option<Stuck>,
    #[serde(default)]
    passkey: Value,
}

/// As a page writes a time.
pub fn iso(at: Time) -> String {
    at.precise().replace(' ', "T")
}

pub fn lines(action: &Action, reply: &Reply) -> Result<Vec<String>> {
    let value = reply.value.clone().unwrap_or_default();
    Ok(match action {
        Action::Status => status(&value)?,
        Action::Profiles => {
            let line = |profile: &Value| {
                let [mark, away] =
                    [("*", " ", profile["id"] == value["default"]), ("", "  (kept nowhere)", profile["kept"] == true)]
                        .map(|(yes, no, is)| if is { yes } else { no });
                format!("{mark} {}  {}{away}", text(&profile["id"]), text(&profile["name"]))
            };
            value["profiles"].as_array().into_iter().flatten().map(line).collect()
        }
        Action::ProfileAdd { .. } => {
            let (did, name) =
                (if value["created"] == true { "Added" } else { "Already listed:" }, text(&value["name"]));
            vec![format!(
                "✓ {did} browser profile {name} ({}); open --profile {name:?} signs in there",
                text(&value["id"])
            )]
        }
        Action::Show => vec!["✓ Browser shown in the conversation panel".into()],
        Action::Close { .. } => vec![format!("✓ Closed {}", reply.tab_id.as_deref().unwrap_or("the tab"))],
        Action::Activate => {
            vec![
                format!("✓ {}", reply.title.as_deref().filter(|title| !title.is_empty()).unwrap_or("Tab")),
                format!("  {}", reply.url.as_deref().unwrap_or_default()),
            ]
        }
        Action::Snapshot(_) => vec![text(&value["text"])],
        Action::Get { .. } | Action::Evaluate { .. } => vec![text(&value)],
        Action::Dialog { decision: Decision::Status, .. } => vec![text(&value)],
        Action::Diagnostics { .. } | Action::RecordingStart { .. } | Action::RecordingStop => vec![text(&json!(reply))],
        Action::Network { .. } => {
            network(value["started"] == true, &serde_json::from_value::<Vec<_>>(value["calls"].clone())?)
        }
        Action::NetworkDetail { .. } => detail(&serde_json::from_value(value)?),
        Action::NetworkStop => vec!["✓ Stopped capturing; the calls are forgotten".into()],
        Action::Downloads => {
            let all: Vec<Download> = serde_json::from_value(value["downloads"].clone())?;
            match all.is_empty() {
                true => vec!["no download in this conversation".into()],
                false => all.iter().flat_map(download).chain([format!("  {KEPT_AWAY}")]).collect(),
            }
        }
        Action::DownloadWait { .. } => download(&serde_json::from_value(value)?),
        Action::DownloadDiscard { download_id } => vec![format!("✓ Discarded {download_id}")],
        action => acted(action, reply, &serde_json::from_value(value).unwrap_or_default()),
    })
}

/// A text as it is, anything else as JSON.
pub fn text(value: &Value) -> String {
    value.as_str().map_or_else(|| serde_json::to_string_pretty(value).unwrap_or_default(), Into::into)
}

pub fn titled(title: Option<&str>) -> &str {
    title.filter(|title| !title.is_empty()).unwrap_or("(untitled)")
}

fn status(value: &Value) -> Result<Vec<String>> {
    let tabs: Vec<Tab> = serde_json::from_value(value["tabs"].clone())?;
    let line = |tab: Tab| {
        let mark = if tab.active { '*' } else { ' ' };
        let profile = tab.profile_name.map(|name| format!("  [{name}]")).unwrap_or_default();
        let stuck = tab.stuck.map(|Stuck { action, since }| {
            format!(
                "  still running the {action} given up at {}; only close works on this tab until it ends",
                iso(Time(since))
            )
        });
        let passkey = tab.passkey["id"].as_str().map(|id| {
            format!("  its page waits for an answer to passkey request {id}; boite browser passkey status shows it")
        });
        let first = format!("{mark} {}  {}  {}{profile}", tab.tab_id, titled(Some(&tab.title)), tab.url);
        [Some(first), stuck, passkey].into_iter().flatten()
    };
    let mut lines: Vec<_> = tabs.into_iter().flat_map(line).collect();
    if lines.is_empty() {
        lines.push("no browser tab; open one with boite browser open <url>".into());
    }
    if let Some(Blocking { action, tab_id, step, started_at, step_started_at }) =
        serde_json::from_value(value["blocking"].clone())?
    {
        let tab = tab_id.map(|tab| format!(" on {tab}")).unwrap_or_default();
        lines.push(format!(
            "running: {action}{tab} since {}, at its {} step since {}; later commands except reads wait for it",
            iso(Time(started_at)),
            word(&step),
            iso(Time(step_started_at))
        ));
    }
    let browser = &value["browser"];
    let [path, name, version] = ["path", "name", "version"].map(|field| browser[field].as_str());
    match (path, name.zip(version)) {
        (Some(path), Some((name, version))) => lines.push(format!("browser: {name} {version}, {path}")),
        (Some(path), None) => lines.push(format!("browser: {path}")),
        (None, _) => lines.extend(value["reason"].as_str().map(Into::into)),
    }
    if browser["vendor"] == false {
        let (name, version) = (name.unwrap_or_default(), version.unwrap_or_default());
        lines.push(format!("  this machine's browser is {name} {version}, which names no vendor, as Chrome for Testing does, and some sites refuse it: once Google Chrome stable is installed there, Boite uses it unless BOITE_BROWSER names another"));
    }
    Ok(lines)
}

/// What an action did, where the page is now and what it asked.
fn acted(action: &Action, reply: &Reply, did: &Acted) -> Vec<String> {
    let goes = matches!(action, Action::Open { .. } | Action::Navigate { .. });
    let mut lines = vec![];
    if goes || did.navigated {
        let (title, url) = (did.title.as_ref().or(reply.title.as_ref()), did.url.as_ref().or(reply.url.as_ref()));
        let title = title.filter(|title| !title.is_empty()).map_or("Done", String::as_str);
        lines.push(format!("✓ {title}"));
        lines.push(format!("  {}", url.map(String::as_str).unwrap_or_default()));
    } else {
        lines.push(match (action, &did.value) {
            (Action::Select { .. }, Some(chosen)) => {
                let chosen: Vec<_> = chosen.as_array().into_iter().flatten().map(text).collect();
                format!("✓ Selected {}", chosen.join(", "))
            }
            _ => "✓ Done".into(),
        });
        lines.extend(did.url.as_ref().map(|url| format!("  now at {url}")));
    }
    if did.loading {
        lines.push("  the page is still loading; wait --load load or wait for an element if you need more".into());
    }
    for Dialog { r#type, message, accepted, value } in &did.dialogs {
        let answer = if *accepted { "accepted" } else { "dismissed" };
        let with = value.iter().flatten().next().map(|value| format!(" with {value:?}")).unwrap_or_default();
        lines.push(format!("  {type} {message:?} {answer}{with}"));
    }
    lines.extend(did.note.as_ref().map(|note| format!("  note: {note}")));
    if let (Action::Scroll { .. }, Some(at)) = (action, &did.value) {
        lines.push(format!("  scrolled to {at}"));
    }
    if !reply.downloads.is_empty() {
        let count = reply.downloads.len();
        lines.push(if count == 1 { "  a download began:".into() } else { format!("  {count} downloads began:") });
        lines.extend(reply.downloads.iter().flat_map(download).map(|line| format!("    {line}")));
        lines.push(format!("  {KEPT_AWAY}"));
    }
    lines
}

pub fn size(bytes: u64) -> String {
    let units = [(1_u64 << 30, "GB"), (1 << 20, "MB"), (1 << 10, "KB")];
    let unit = units.iter().find(|(unit, _)| bytes >= *unit);
    unit.map_or_else(
        || format!("{bytes} B"),
        |(unit, name)| {
            let digits = if *name == "GB" { 2 } else { 1 };
            format!("{:.digits$} {name}", bytes as f64 / *unit as f64)
        },
    )
}

/// Its id and its state first, then where it comes from and what to beware of.
pub fn download(download: &Download) -> Vec<String> {
    let Download { id, name, url, state, bytes, total_bytes, sha256, kind, warning, reason, .. } = download;
    let whole =
        total_bytes.filter(|_| *state == DownloadState::Downloading).map(|total| format!(" of {}", size(total)));
    let kind = kind.map(|kind| format!("  {}", word(&kind))).unwrap_or_default();
    let sum = sha256.as_ref().map(|sum| format!("  sha256 {sum}")).unwrap_or_default();
    let state = word(state);
    let mut lines = vec![
        format!("{id}  {state}  {}{}  {name}{kind}", size(*bytes), whole.unwrap_or_default()),
        format!("  from {url}{sum}"),
    ];
    lines.extend(reason.as_ref().map(|reason| format!("  {reason}")));
    lines.extend(warning.as_ref().map(|warning| format!("  warning: {warning}")));
    lines
}

fn call(call: &NetworkCall) -> String {
    let status = match (&call.failed, call.status) {
        (Some(why), _) => format!("failed ({why})"),
        (None, Some(status)) => status.to_string(),
        (None, None) => "pending".into(),
    };
    let parts = [
        call.id.clone(),
        call.method.clone(),
        status,
        call.r#type.to_lowercase(),
        call.bytes.map(size).unwrap_or_default(),
        call.duration_ms.map(|time| format!("{time} ms")).unwrap_or_default(),
        call.url.clone(),
    ];
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  ")
}

fn network(has_started: bool, calls: &[NetworkCall]) -> Vec<String> {
    if has_started || calls.is_empty() {
        let first = if has_started { "capturing this tab's calls from now on:" } else { "no call captured yet;" };
        return vec![format!("{first} reload or act on the page, then run browser network again")];
    }
    let more = "  browser network <id> shows a call's headers and bodies, and the page.fetch line that repeats it";
    calls.iter().map(call).chain([more.into()]).collect()
}

/// Headers that a browser writes by itself, and those of an answer that say nothing of how to call its server again.
const WRITTEN: [&str; 14] = [
    "cookie",
    "host",
    "origin",
    "referer",
    "user-agent",
    "content-length",
    "connection",
    "accept-encoding",
    "accept-language",
    "sec-*",
    "priority",
    "upgrade-insecure-requests",
    "cache-control",
    "pragma",
];
const NOISE: [&str; 31] = [
    "date",
    "server",
    "vary",
    "etag",
    "age",
    "expires",
    "last-modified",
    "accept-ranges",
    "alt-svc",
    "via",
    "nel",
    "report-to",
    "reporting-endpoints",
    "strict-transport-security",
    "content-security-policy*",
    "permissions-policy",
    "cross-origin-*",
    "x-content-type-options",
    "x-frame-options",
    "x-xss-protection",
    "referrer-policy",
    "cf-*",
    "server-timing",
    "timing-allow-origin",
    "content-encoding",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "access-control-*",
    "cache-control",
    "pragma",
];

fn detail(detail: &NetworkDetail) -> Vec<String> {
    let mut lines = vec![call(&detail.call)];
    let mut body = |title: &str, text: Option<String>| {
        let Some(text) = text.filter(|text| !text.is_empty()) else { return };
        lines.push(format!("{title}:"));
        lines.extend(text.lines().map(|line| format!("  {line}")));
    };
    let told = |headers: &BTreeMap<String, String>, hidden: &[&str]| {
        let is_hidden = |name: &str| {
            let name = name.to_lowercase();
            hidden.iter().any(|one| one.strip_suffix('*').map_or(name == *one, |start| name.starts_with(start)))
        };
        let shown = headers.iter().filter(|(name, _)| !is_hidden(name));
        shown.map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>().join("\n")
    };
    body("request headers", Some(told(&detail.request_headers, &WRITTEN)));
    body("request body", detail.request_body.clone());
    body("response headers", detail.response_headers.as_ref().map(|headers| told(headers, &NOISE)));
    body("response body", detail.response_body.clone());
    lines.extend(detail.notes.iter().map(|note| format!("note: {note}")));
    lines.extend(["repeat it in a script:".into(), format!("  {}", detail.fetch)]);
    lines
}
