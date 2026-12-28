//! What stood beside and below each conversation.

use super::{Old, thread};
use crate::panel::Surface;
use api::{ThreadId, terminals::TerminalId};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The most shells side by side.
const PANES: usize = 4;

pub(super) fn take(old: &mut Old) {
    tabs(old);
    decks(old);
    for (key, at, least) in [
        ("boite:right-panel-width", ["panel", "wide"], 300.0),
        ("boite:right-panel-width:previous", ["panel", "before"], 300.0),
        ("boite:terminal-height", ["shells", "tall"], 120.0),
    ] {
        let size: Option<f64> = old.text(key).and_then(|size| size.parse().ok());
        if let Some(size) = size.filter(|size| size.is_finite()) {
            old.put(&at, size.max(least));
        }
    }
}

fn tabs(old: &mut Old) {
    let saved = old.json("boite:right-panel:v1");
    if saved["version"] != 1 {
        return;
    }
    let (mut all, mut sites) = (Vec::new(), Vec::new());
    for (key, panel) in saved["threads"].as_object().into_iter().flatten() {
        if let Some((thread, surfaces)) = thread(key).zip(panel["surfaces"].as_array()) {
            all.push(json!([thread, of(panel, surfaces, &mut sites)]));
        }
    }
    old.put(&["panel", "of"], all);
    old.put(&["panel", "sites"], sites);
}

/// The tabs of one conversation, but for those the window has none like.
pub(super) fn of(panel: &Value, surfaces: &[Value], sites: &mut Vec<Value>) -> Value {
    let (mut kept, mut at) = (Vec::new(), None);
    for surface in surfaces {
        let Some(one) = self::surface(surface, sites).filter(|one| Surface::deserialize(one).is_ok()) else {
            continue;
        };
        if surface["id"].is_string() && surface["id"] == panel["activeSurfaceId"] {
            at = Some(kept.len());
        }
        if !kept.contains(&one) {
            kept.push(one);
        }
    }
    let at = at.filter(|at| *at < kept.len()).unwrap_or(kept.len().saturating_sub(1));
    json!({ "open": panel["isOpen"] == true, "surfaces": kept, "at": at })
}

fn surface(surface: &Value, sites: &mut Vec<Value>) -> Option<Value> {
    let name = match surface["kind"].as_str()? {
        "file" => return surface["path"].as_str().map(|path| json!({ "file": path })),
        "browser" => return site(surface, sites),
        "agent-browser" => "browser",
        // Two older names.
        "workflow" => "agents",
        "debate" => "council",
        name => name,
    };
    Some(name.into())
}

/// A page of the browser of the person, whose tab has a name that nothing else has. A private one leaves no trace.
fn site(surface: &Value, sites: &mut Vec<Value>) -> Option<Value> {
    let profile = surface["profile"].as_str().unwrap_or("default");
    let url = surface["url"].as_str().filter(|_| profile != "private")?;
    let id = format!("{profile}/{}", ThreadId::new());
    let title = surface["title"].as_str().unwrap_or_default();
    sites.push(json!({ "id": id, "url": url, "title": title, "zoom": surface["zoom"].as_f64().unwrap_or(1.0) }));
    Some(json!({ "site": id }))
}

fn decks(old: &mut Old) {
    let mut decks = BTreeMap::new();
    for (of, text) in old.family("boite:terminal-layout:") {
        // The folder of a core has a colon in it on Windows, and an id has none.
        let Some((folder, thread)) = of.rsplit_once(':') else { continue };
        let Some(thread) = thread.parse::<ThreadId>().ok().filter(|_| old.is_own(&folder.into())) else { continue };
        let saved: Value = serde_json::from_str(&text).unwrap_or_default();
        if let Some(deck) = deck(thread, &saved) {
            decks.insert(thread, deck);
        }
    }
    old.put(&["shells", "of"], json!(decks.into_iter().collect::<Vec<_>>()));
}

/// All of its tabs, or nothing: a shell that no tab shows would run out of sight.
pub(super) fn deck(thread: ThreadId, saved: &Value) -> Option<Value> {
    let number = |id: &Value| match id.as_str()?.parse().ok()? {
        TerminalId::Beside(of, number) if of == thread => Some(number),
        _ => None,
    };
    let mut tabs = Vec::new();
    for tab in saved["layout"]["tabs"].as_array()? {
        let panes: Vec<_> = tab["panes"].as_array()?.iter().map(number).collect::<Option<_>>()?;
        if panes.is_empty() || panes.len() > PANES {
            return None;
        }
        let share = |at: usize| tab["sizes"][at].as_f64().filter(|size| *size > 0.0 && *size <= 1.0);
        let shares = (0..panes.len()).map(share).collect::<Option<Vec<_>>>().unwrap_or_else(|| vec![1.0; panes.len()]);
        let all: f64 = shares.iter().sum();
        let panes: Vec<_> = panes.into_iter().zip(shares.into_iter().map(|share| share / all)).collect();
        tabs.push(json!({ "panes": panes, "stacked": tab["direction"] == "column" }));
    }
    let at = number(&saved["layout"]["active"])?;
    Some(json!({ "open": saved["open"] == true, "tabs": tabs, "at": at }))
}
