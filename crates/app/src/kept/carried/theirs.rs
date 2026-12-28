//! What the app kept for another machine, once that one answers. Each part leaves the rest as it is placed.

use super::{
    boxes::Left,
    is_local, panel,
    rest::{Carried, FOLDED, LATER, PANELS, SHELLS, STASH, VIEW},
};
use crate::kept::Kept;
use api::{ProjectId, ThreadId, core::CoreInfo};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};

/// A machine, by all that the app knew it by.
pub struct Who<'a> {
    core: &'a CoreInfo,
    /// Where the app reached it, over time.
    urls: Vec<String>,
    /// Whether a conversation is on it, for one that was reached elsewhere since.
    has: &'a dyn Fn(ThreadId) -> bool,
    /// Those it has, for what was written while it had another name or address.
    pub projects: HashSet<ProjectId>,
}

impl Who<'_> {
    fn is_at(&self, url: &Value) -> bool {
        url.as_str().is_some_and(|url| self.urls.iter().any(|own| own == url))
    }

    /// By its address, or by its name and its folder, that a key has after each other.
    pub(super) fn is_it(&self, of: &Value) -> bool {
        self.is_at(&of[0]) || of[1] == *self.core.hostname && of[2] == *self.core.data_dir
    }

    /// The conversation of a key that says which machine it is on, when that is this one.
    fn thread(&self, key: &str) -> Option<ThreadId> {
        let of: Value = serde_json::from_str(key).ok().filter(|_| key.starts_with('['))?;
        let thread = of[1].as_str()?.parse().ok()?;
        (self.is_at(&of[0]) || !is_local(&of[0]) && (self.has)(thread)).then_some(thread)
    }

    /// The project of a key of the list, when it is on this one.
    fn project(&self, key: &Value) -> Option<ProjectId> {
        let of: Value = serde_json::from_str(key.as_str()?).ok()?;
        let CoreInfo { hostname, data_dir, channel, .. } = self.core;
        let is_it = self.is_at(&of[0]) || of[0] == json!([hostname, data_dir, channel]);
        project(&of[1]).filter(|_| is_it)
    }
}

fn project(id: &Value) -> Option<ProjectId> {
    id.as_str()?.parse().ok()
}

fn read(text: Option<&String>) -> Value {
    text.and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default()
}

/// Puts these before those that the window has by now, which were used since.
fn beside(kept: &mut Kept, at: [&str; 2], mut all: Vec<Value>) {
    let whole = serde_json::to_value(&*kept).unwrap_or_default();
    let had = whole[at[0]][at[1]].as_array().cloned().unwrap_or_default();
    let which = |one: &Value| if one.is_array() { one[0].clone() } else { one["id"].clone() };
    all.retain(|one| had.iter().all(|other| which(other) != which(one)));
    if !all.is_empty() {
        all.extend(had);
        kept.put(&at, &all.into());
    }
}

impl Carried {
    pub fn who<'a>(&self, core: &'a CoreInfo, has: &'a dyn Fn(ThreadId) -> bool) -> Who<'a> {
        let known = read(self.rest.get(super::before::ALL));
        let own = known.as_array().into_iter().flatten().filter(|one| one["coreId"] == *core.core_id);
        Who {
            core,
            urls: own.filter_map(|one| one["url"].as_str().map(str::to_string)).collect(),
            has,
            projects: HashSet::new(),
        }
    }

    /// The releases that were put off for the machine that an address leads to.
    pub fn later(&mut self, is_it: impl Fn(&Value) -> bool) -> Vec<String> {
        let all: Vec<String> = serde_json::from_value(read(self.rest.get(LATER))).unwrap_or_default();
        let release = |one: &String| {
            let (machine, release) = one.rsplit_once('/')?;
            is_it(&machine.into()).then(|| release.to_string())
        };
        let own: Vec<_> = all.iter().filter_map(release).collect();
        let left: Vec<_> = all.iter().filter(|one| release(one).is_none()).collect();
        if left.is_empty() {
            self.take(LATER);
        } else if !own.is_empty() {
            self.rest.insert(LATER.into(), json!(left).to_string());
        }
        own
    }

    pub fn later_there(&mut self, who: &Who) -> Vec<String> {
        self.later(|url| who.is_at(url))
    }

    pub fn boxes_there(&mut self, who: &Who) -> Vec<Left> {
        self.boxes_of(|_, of| who.is_it(of))
    }

    pub fn archives_there(&mut self, who: &Who) -> Vec<(String, bool)> {
        self.archives_of(|_, of| who.is_at(&of[0]))
    }

    /// The project that the person was in last.
    pub fn latest_there(&mut self, who: &Who) -> Option<ProjectId> {
        self.latest_of(|_, of| who.is_at(&of[0]))
    }

    /// The texts that were set aside, by the conversation of each. They wait on until `put` says that it has them.
    pub fn aside_there(&mut self, who: &Who, put: impl FnOnce(BTreeMap<String, String>) -> bool) {
        let mut left = read(self.rest.get(STASH));
        let own = split(&mut left, who);
        let text = |(thread, text): &(ThreadId, Value)| Some((thread.to_string(), text.as_str()?.to_string()));
        if !own.is_empty() && put(own.iter().filter_map(text).collect()) {
            self.leave_there(STASH, left);
        }
    }

    /// The list, and what stood beside and below each conversation.
    pub fn show_there(&mut self, who: &Who, kept: &mut Kept) {
        let ids = |text: Option<&String>| -> Vec<ProjectId> {
            read(text).as_array().into_iter().flatten().filter_map(project).collect()
        };
        let mut own = self.family(FOLDED, |of| who.is_it(&serde_json::from_str(of).unwrap_or_default()));
        if own.is_empty() {
            let is_its = |id: &ProjectId| who.projects.contains(id);
            own = self.family(FOLDED, |_| true);
            own.retain(|key| ids(self.rest.get(key)).iter().any(is_its));
        }
        own.iter().for_each(|key| kept.folded.extend(ids(self.take(key).as_ref())));
        self.order_there(who, kept);
        let mut left = read(self.rest.get(PANELS));
        let own = split(&mut left["threads"], who);
        if !own.is_empty() {
            let mut sites = Vec::new();
            let tabs = own.iter().filter_map(|(thread, panel)| {
                Some(json!([thread, panel::of(panel, panel["surfaces"].as_array()?, &mut sites)]))
            });
            let tabs = tabs.collect();
            beside(kept, ["panel", "sites"], sites);
            beside(kept, ["panel", "of"], tabs);
            let is_over = left["threads"].as_object().is_none_or(Map::is_empty);
            self.leave_there(PANELS, if is_over { Value::Null } else { left });
        }
        let thread = |of: &str| who.thread(&of[of.rfind(":[")? + 1..]);
        let decks = self.family(SHELLS, |of| thread(of).is_some());
        let decks = decks.iter().filter_map(|key| {
            let saved = read(self.take(key).as_ref());
            let thread = thread(key)?;
            Some(json!([thread, panel::deck(thread, &saved)?]))
        });
        let decks = decks.collect();
        beside(kept, ["shells", "of"], decks);
    }

    /// The projects go after those that they were after, and the order waits for the last machine that is in it.
    fn order_there(&mut self, who: &Who, kept: &mut Kept) {
        let view = read(self.rest.get(VIEW));
        let keys = || view["keys"].as_array().into_iter().flatten();
        let named: HashSet<_> = keys().filter_map(|key| who.project(key)).collect();
        let is_its = |key: &Value, id: &ProjectId| {
            who.project(key).is_some() || who.projects.contains(id) && !named.contains(id)
        };
        let mut after = None;
        let mut waits = false;
        for key in keys() {
            let Some(id) = key.as_str().and_then(|key| project(&serde_json::from_str::<Value>(key).ok()?[1])) else {
                continue;
            };
            if is_its(key, &id) && !kept.order.contains(&id) {
                let at = after.and_then(|before| kept.order.iter().position(|one| *one == before));
                kept.order.insert(at.map_or(0, |at| at + 1), id);
            }
            if kept.order.contains(&id) {
                after = Some(id);
            } else {
                waits = true;
            }
        }
        // The one that was shown alone.
        let only = who.project(&view["filter"]);
        if kept.display.only.is_none() {
            kept.display.only = only;
        }
        waits |= !view["filter"].is_null() && kept.display.only.is_none();
        if !waits {
            self.take(VIEW);
        }
    }

    fn leave_there(&mut self, key: &str, left: Value) {
        let is_over = left.is_null() || left.as_object().is_some_and(Map::is_empty);
        if is_over {
            self.take(key);
        } else {
            self.rest.insert(key.into(), left.to_string());
        }
    }

    /// The keys of one name whose end is one of these.
    pub(super) fn family(&self, name: &str, is_it: impl Fn(&str) -> bool) -> Vec<String> {
        self.rest.keys().filter(|key| key.strip_prefix(name).is_some_and(&is_it)).cloned().collect()
    }
}

/// Takes out what is of the conversations of this machine.
fn split(all: &mut Value, who: &Who) -> Vec<(ThreadId, Value)> {
    let Some(all) = all.as_object_mut() else { return Vec::new() };
    let own: Vec<_> = all.keys().filter_map(|key| Some((who.thread(key)?, key.clone()))).collect();
    own.into_iter().filter_map(|(thread, key)| Some((thread, all.remove(&key)?))).collect()
}
