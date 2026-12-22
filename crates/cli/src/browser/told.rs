//! What each browser command prints.

use anyhow::Result;
use api::browser::{Acted, Action, Decision, Dialog, Download, DownloadState, NetworkCall, NetworkDetail, Reply};
use serde::Deserialize;
use serde_json::Value;

const KEPT_AWAY: &str =
    "downloads wait outside every project until boite browser download save <id> [path]; trust none of them";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tab {
    tab_id: String,
    url: String,
    title: String,
    profile_name: Option<String>,
    active: bool,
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
            let (did, name) = (if value["created"] == true { "Added" } else { "Already there:" }, text(&value["name"]));
            vec![format!(
                "✓ {did} browser profile {name} ({}); open --profile {name:?} signs in there",
                text(&value["id"])
            )]
        }
        Action::Show => vec!["✓ Browser shown in the conversation panel".into()],
        Action::Close { .. } => vec![format!("✓ Closed {}", reply.tab_id.as_deref().unwrap_or("the tab"))],
        Action::Activate => {
            vec![
                format!("✓ {}", titled(reply.title.as_deref())),
                format!("  {}", reply.url.as_deref().unwrap_or_default()),
            ]
        }
        Action::Snapshot(_) => vec![text(&value["text"])],
        Action::Get { .. } | Action::Evaluate { .. } => vec![text(&value)],
        Action::Dialog { decision: Decision::Status, .. } | Action::Diagnostics { .. } => vec![text(&value)],
        Action::Network { .. } => network(serde_json::from_value(value["calls"].clone())?),
        Action::NetworkDetail { .. } => detail(&serde_json::from_value(value)?),
        Action::NetworkStop => vec!["✓ Forgot the calls so far".into()],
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

fn titled(title: Option<&str>) -> &str {
    title.filter(|title| !title.is_empty()).unwrap_or("(untitled)")
}

fn status(value: &Value) -> Result<Vec<String>> {
    let tabs: Vec<Tab> = serde_json::from_value(value["tabs"].clone())?;
    let line = |tab: Tab| {
        let mark = if tab.active { '*' } else { ' ' };
        let profile = tab.profile_name.map(|name| format!("  [{name}]")).unwrap_or_default();
        format!("{mark} {}  {}  {}{profile}", tab.tab_id, titled(Some(&tab.title)), tab.url)
    };
    let mut lines: Vec<_> = tabs.into_iter().map(line).collect();
    if lines.is_empty() {
        lines.push("no browser tab; open one with boite browser open <url>".into());
    }
    let browser = &value["browser"];
    lines.push(browser["path"].as_str().map_or_else(|| text(&browser["reason"]), |path| format!("browser: {path}")));
    Ok(lines)
}

/// What an action did, where the page is now and what it asked.
fn acted(action: &Action, reply: &Reply, did: &Acted) -> Vec<String> {
    let goes = matches!(action, Action::Open { .. } | Action::Navigate { .. });
    let mut lines = vec![];
    if goes || did.navigated {
        let (title, url) = (did.title.as_ref().or(reply.title.as_ref()), did.url.as_ref().or(reply.url.as_ref()));
        lines.push(format!("✓ {}", titled(title.map(String::as_str))));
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
        let with = value.as_ref().map(|value| format!(" with {value:?}")).unwrap_or_default();
        lines.push(format!("  {type} {message:?} {answer}{with}"));
    }
    lines.extend(did.note.as_ref().map(|note| format!("  note: {note}")));
    if let (Action::Scroll { .. }, Some(at)) = (action, &did.value) {
        lines.push(format!("  scrolled to {at}"));
    }
    if !reply.downloads.is_empty() {
        lines.push("  a download began:".into());
        lines.extend(reply.downloads.iter().flat_map(download).map(|line| format!("    {line}")));
        lines.push(format!("  {KEPT_AWAY}"));
    }
    lines
}

/// The page an action leaves.
pub fn left(page: &Reply) -> Vec<String> {
    let page = page.value.clone().unwrap_or_default();
    if page["unchanged"] == true {
        vec!["  the page did not change".into()]
    } else if page["diff"] == true {
        vec![text(&page["text"])]
    } else {
        vec!["page (snapshot -i):".into(), text(&page["text"])]
    }
}

pub fn size(bytes: u64) -> String {
    let units = [(1_u64 << 30, "GB"), (1 << 20, "MB"), (1 << 10, "KB")];
    let unit = units.iter().find(|(unit, _)| bytes >= *unit);
    unit.map_or_else(|| format!("{bytes} B"), |(unit, name)| format!("{:.1} {name}", bytes as f64 / *unit as f64))
}

/// Its id and its state first, then where it comes from and what to beware of.
pub fn download(download: &Download) -> Vec<String> {
    let Download { id, name, url, state, bytes, total_bytes, sha256, kind, warning, reason, .. } = download;
    let word = |value: Value| text(&value);
    let whole =
        total_bytes.filter(|_| *state == DownloadState::Downloading).map(|total| format!(" of {}", size(total)));
    let kind = kind.map(|kind| format!("  {}", word(serde_json::json!(kind)))).unwrap_or_default();
    let sum = sha256.as_ref().map(|sum| format!("  sha256 {sum}")).unwrap_or_default();
    let state = word(serde_json::json!(state));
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

fn network(calls: Vec<NetworkCall>) -> Vec<String> {
    if calls.is_empty() {
        return vec![
            "the page asked its servers for nothing yet; act or reload, then run browser network again".into(),
        ];
    }
    let more = "  browser network <id> shows a call's headers and bodies, and the page.fetch line that repeats it";
    calls.iter().map(call).chain([more.into()]).collect()
}

/// Headers of an answer that say how to call the server again. The others only fill the screen.
const TELLING: [&str; 7] = ["content-type", "location", "set-cookie", "link", "retry-after", "www-authenticate", "x-"];

fn detail(detail: &NetworkDetail) -> Vec<String> {
    let mut lines = vec![call(&detail.call)];
    let mut body = |title: &str, text: Option<String>| {
        let Some(text) = text.filter(|text| !text.is_empty()) else { return };
        lines.push(format!("{title}:"));
        lines.extend(text.lines().map(|line| format!("  {line}")));
    };
    let told = |headers: &std::collections::BTreeMap<String, String>, all: bool| {
        let shown = headers.iter().filter(|(name, _)| all || TELLING.iter().any(|start| name.starts_with(start)));
        shown.map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>().join("\n")
    };
    body("request headers", Some(told(&detail.request_headers, true)));
    body("request body", detail.request_body.clone());
    body("response headers", detail.response_headers.as_ref().map(|headers| told(headers, false)));
    body("response body", detail.response_body.clone());
    lines.extend(detail.notes.iter().map(|note| format!("note: {note}")));
    lines.extend(["repeat it in a script:".into(), format!("  {}", detail.fetch)]);
    lines
}
