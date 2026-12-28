//! How the list of the conversations was shown.

use super::Old;
use crate::order::key;
use api::ProjectId;
use serde_json::{Value, json};
use std::collections::HashSet;

/// Nobody chose the width that the list had before anybody pulled it.
const UNCHOSEN: [f64; 3] = [280.0, 300.0, 312.0];

pub(super) fn take(old: &mut Old) {
    edge(old);
    shown(old);
    projects(old);
    folded(old);
    shut(old);
    mochis(old);
    let pinned = old.json("boite.pinned-quotas.v1")["pinned"] == true;
    old.put(&["pinned"], pinned);
}

fn edge(old: &mut Old) {
    let layout = old.json("boite.layout");
    if let Some(wide) = layout["sidebarWidth"].as_f64().filter(|wide| !UNCHOSEN.contains(wide)) {
        old.put(&["wide"], wide.clamp(208.0, 440.0));
    }
    old.put(&["hidden"], layout["sidebarCollapsed"] == true);
}

fn shown(old: &mut Old) {
    let groups = old.json("boite.recent.v1");
    let recent = old.text("boite.thread-view") == Some("recent");
    let done = old.text("boite.done.v1") == Some("1");
    old.put(&["display", "recent"], recent);
    old.put(&["display", "done"], done);
    old.put(&["display", "group_working"], groups["groupWorking"] == true);
    // The app did that unless it was told not to.
    old.put(&["display", "group_idle"], groups["groupOtherProjects"] != false);
}

/// Their order, and the one that is shown alone.
fn projects(old: &mut Old) {
    let view = old.json("boite.project-view.v1");
    let here = |key: &Value| {
        let of: Value = serde_json::from_str(key.as_str()?).ok()?;
        of[1].as_str()?.parse::<ProjectId>().ok().filter(|_| old.is_here(&of[0]))
    };
    let order: Vec<_> = view["keys"].as_array().into_iter().flatten().filter_map(here).collect();
    let only = here(&view["filter"]);
    old.put(&["display", "own_order"], view["order"] == "manual");
    old.put(&["display", "only"], json!(only));
    old.put(&["order"], json!(order));
}

fn folded(old: &mut Old) {
    let mut folded = HashSet::new();
    for (of, text) in old.family("boite.foldedProjects.v1:") {
        let of: Value = serde_json::from_str(&of).unwrap_or_default();
        if super::is_local(&of[0]) && old.is_own(&of[2]) {
            let ids: Vec<Value> = serde_json::from_str(&text).unwrap_or_default();
            folded.extend(ids.iter().filter_map(|id| id.as_str()?.parse::<ProjectId>().ok()));
        }
    }
    old.put(&["folded"], json!(folded));
}

/// The categories, that the app knew by their names as well.
pub(super) fn shut(old: &mut Old) {
    let mut shut: HashSet<String> = serde_json::from_value(old.whole["shut"].take()).unwrap_or_default();
    let names = old.json("boite.categoryFolds.v1");
    shut.extend(names.as_array().into_iter().flatten().filter_map(|name| Some(key(name.as_str()?))));
    old.put(&["shut"], json!(shut));
}

/// The mochis as they were pulled. The app named the machine of each by a key of its own, and the id says enough.
fn mochis(old: &mut Old) {
    let all = old.json("boite.rail.order");
    let own = |key: &Value| Some(format!("/{}", key.as_str()?.split_once(":bot:")?.1));
    let order: Vec<_> = all.as_array().into_iter().flatten().filter_map(own).collect();
    old.put(&["mochi_order"], json!(order));
}
