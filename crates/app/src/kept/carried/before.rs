//! The machines that the app knew, and the one it showed last.

use super::{Old, is_local, rest::Carried};
use crate::{
    kept::{Known, Past},
    tabs::OWN,
};
use api::ThreadId;
use serde_json::{Value, json};

const LAST: &str = "boite.core";
/// The one that a person said it opens on.
const MAIN: &str = "boite.main";
pub(super) const ALL: &str = "boite.envs";

/// Its page of the machines names those that the group does not have.
pub(super) fn take(old: &mut Old) {
    let all = machines(old);
    order(old);
    tabs(old, &all);
    old.put(&["unlisted"], json!(all));
}

fn machines(old: &Old) -> Vec<Past> {
    let all = old.json(ALL);
    let all = all.as_array().into_iter().flatten().filter(|one| !is_local(&one["url"]) && one["url"].is_string());
    all.map(past).collect()
}

fn past(one: &Value) -> Past {
    let text = |name: &str| one[name].as_str().unwrap_or_default().trim().to_string();
    Past { core: text("coreId"), name: text("label"), address: text("url") }
}

/// The app began with the machine it opened on, then had this computer, then the others as it came to know them. The
/// categories and what is listed by machine went by that.
pub(super) fn order(old: &mut Old) {
    let others = machines(old);
    let (main, last) = (old.json(MAIN), old.json(LAST));
    let first = if main.is_object() { main } else { last };
    let mut all = Vec::new();
    if first["url"].is_string() && !is_local(&first["url"]) {
        let first = past(&first);
        let known = others.iter().find(|one| one.is(&first.core) || one.address == first.address);
        all.push(known.cloned().unwrap_or(first));
    }
    all.push(Past::default());
    let more: Vec<_> = others.into_iter().filter(|one| !all.contains(one)).collect();
    all.extend(more);
    old.put(&["machine_order"], json!(all));
}

/// The conversations that were open side by side. The app named the machine of each by its address.
fn tabs(old: &mut Old, machines: &[Past]) {
    let tab = |tab: &Value| {
        let at = |one: &&Past| tab["machine"] == one.address && !one.core.is_empty();
        let own = is_local(&tab["machine"]).then_some(OWN);
        let core = own.or_else(|| Some(&*machines.iter().find(at)?.core))?;
        Some(json!({ "core": core, "thread": tab["thread"].as_str()?.parse::<ThreadId>().ok()? }))
    };
    let kept = old.json("boite:thread-tabs:v1");
    let all: Vec<_> = kept["tabs"].as_array().into_iter().flatten().filter_map(tab).collect();
    if all.len() > 1 {
        old.put(&["tabs"], json!({ "all": all, "last": tab(&kept["last"]) }));
    }
}

impl Carried {
    /// The one that was in front, when it was not this computer. It does not wait any longer.
    pub fn last(&mut self) -> Option<Known> {
        let last: Value = serde_json::from_str(self.rest.get(LAST)?).unwrap_or_default();
        if is_local(&last["url"]) {
            self.take(LAST);
            return None;
        }
        let all: Value = self.rest.get(ALL).and_then(|all| serde_json::from_str(all).ok()).unwrap_or_default();
        let known = all.as_array().into_iter().flatten().find(|one| one["url"] == last["url"]);
        // One that was reached by its address alone is not reached from here, and stays among those that wait.
        let core = last["coreId"].as_str().or_else(|| known?["coreId"].as_str())?.to_string();
        let name = known.and_then(|known| known["label"].as_str()).unwrap_or_default().to_string();
        self.take(LAST);
        Some(Known { core, name, os: String::new() })
    }
}
