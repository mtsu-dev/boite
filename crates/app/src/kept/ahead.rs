//! The conversations that somebody spoke in last, kept before a person opens them: a phone that has no network any more
//! can read them. One is asked for at a time, seldom, and only when something changed there.

use super::talks;
use crate::{
    link::Link,
    store::{Change, News, Store},
    vault,
};
use api::{
    Json, ThreadId,
    threads::{Get, GetParams, Snapshot, Thread, ThreadStatus},
};
use egui::Context;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// What each of them was like when it was kept, by when it last changed.
type Index = BTreeMap<ThreadId, i64>;

/// Beside the conversations.
const FILE: &str = "ahead.json";
/// How many are kept so, and how much of each: its last messages.
const MOST: usize = 30;
const MESSAGES: usize = 40;
const BYTES: usize = 64 << 10;
/// How many stay in all, with those that a person opened.
const STAY: usize = 100;
/// How long after the machine said what it has they are looked at, and how long until the next time, in seconds.
const SOON: f64 = 3.0;
const EVERY: f64 = 300.0;

/// Where that stands for one machine.
#[derive(Default)]
pub struct Ahead {
    /// Nothing until it was read.
    index: Option<Index>,
    reads: bool,
    due: Option<f64>,
    step: Step,
    /// Those that did not come as they are now.
    failed: BTreeSet<(ThreadId, i64)>,
    /// Something came since the index was written down.
    has_new: bool,
}

/// What becomes of the one whose turn it is.
#[derive(Default)]
enum Step {
    #[default]
    None,
    Waits,
    /// It came, and is to be written down.
    Came(ThreadId, i64, Box<Json<Snapshot>>),
}

/// What the machine or the disk says of them.
pub enum Came {
    Index(BTreeMap<ThreadId, i64>),
    /// One as it was then, unless it did not come.
    One(ThreadId, i64, Option<Box<Json<Snapshot>>>),
    /// Whether it was kept.
    Kept(ThreadId, i64, bool),
}

/// Those that may be kept, the last ones first.
fn last(store: &Store) -> Vec<&Thread> {
    let may = |thread: &&Thread| !thread.incognito && !thread.incognito_parent && !thread.archived;
    let mut all: Vec<_> = store.threads.iter().filter(may).collect();
    all.sort_by_key(|thread| std::cmp::Reverse((thread.updated_at, thread.id)));
    all
}

impl Ahead {
    /// This one is kept as it was then.
    pub fn has(&mut self, thread: ThreadId, at: i64) {
        // Another machine has another index.
        if let Some(index) = &mut self.index {
            self.has_new |= index.insert(thread, at) != Some(at);
        }
    }

    /// The next one to ask for. One where an agent is at work changes all the time: it waits for its end.
    fn next(&self, store: &Store) -> Option<(ThreadId, i64)> {
        let index = self.index.as_ref()?;
        let open = store.open.as_ref().map(|open| open.thread);
        let is_new = |thread: &&Thread| {
            let is_kept = index.get(&thread.id) == Some(&thread.updated_at.0);
            let rests = !matches!(thread.status, ThreadStatus::Queued | ThreadStatus::Running);
            !is_kept && rests && open != Some(thread.id) && !self.failed.contains(&(thread.id, thread.updated_at.0))
        };
        let thread = last(store).into_iter().take(MOST).find(is_new)?;
        Some((thread.id, thread.updated_at.0))
    }
}

async fn read(folder: &Path) -> Index {
    let read = vault::read(&folder.join(talks::FOLDER).join(FILE)).await.ok().flatten();
    read.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// Lets go of the conversations that are no more to be there, and writes down what the others are.
async fn settle(folder: PathBuf, stays: BTreeSet<ThreadId>, index: Index) {
    let folder = folder.join(talks::FOLDER);
    for name in vault::names(&folder).await {
        let thread = name.split('.').next().and_then(|name| name.parse::<ThreadId>().ok());
        if thread.is_some_and(|thread| !stays.contains(&thread)) {
            vault::forget(&folder.join(name));
        }
    }
    if let Ok(text) = serde_json::to_vec(&index) {
        // Without it all of them are asked for again, and nothing else.
        let _ = vault::write(&folder.join(FILE), text).await;
    }
}

impl Store {
    /// Keeps the next one of them, when it is time.
    pub fn ahead(&mut self, ctx: &Context, link: &Link, folder: &Path) {
        if !vault::AHEAD || !self.is_heard() {
            // It is looked at once the machine is there again.
            self.ahead.due = None;
            return;
        }
        if self.ahead.index.is_none() {
            if !std::mem::replace(&mut self.ahead.reads, true) {
                let folder = folder.to_owned();
                link.later(move || async move { Change::Ahead(Came::Index(read(&folder).await)).into() });
            }
            return;
        }
        let now = ctx.input(|input| input.time);
        let due = *self.ahead.due.get_or_insert(now + SOON);
        if now < due {
            return ctx.request_repaint_after_secs((due - now) as f32);
        }
        match std::mem::replace(&mut self.ahead.step, Step::Waits) {
            Step::None => {}
            Step::Waits => return,
            // The phone may have gone to another machine meanwhile.
            Step::Came(thread, ..) if self.thread(thread).is_none() => {}
            Step::Came(thread, at, snapshot) => {
                let folder = folder.to_owned();
                return link.later(move || async move {
                    let is_kept = match snapshot.read().as_ref().map(talks::may_stay) {
                        Ok(true) => talks::write(&folder, thread, snapshot.text().into()).await.is_ok(),
                        // What was kept before a secret was asked for goes too.
                        Ok(false) => {
                            talks::forget(&folder, thread);
                            true
                        }
                        Err(_) => false,
                    };
                    Change::Ahead(Came::Kept(thread, at, is_kept)).into()
                });
            }
        }
        let Some((thread, at)) = self.ahead.next(self) else {
            self.ahead.step = Step::None;
            self.ahead.due = Some(now + EVERY);
            let stays: BTreeSet<_> = last(self).into_iter().take(STAY).map(|thread| thread.id).collect();
            if let Some(index) = self.ahead.index.as_mut().filter(|_| std::mem::take(&mut self.ahead.has_new)) {
                index.retain(|thread, _| stays.contains(thread));
                let (folder, index) = (folder.to_owned(), index.clone());
                link.later(move || async move {
                    settle(folder, stays, index).await;
                    News::Inside
                });
            }
            return;
        };
        let params = GetParams { limit: Some(MESSAGES), max_bytes: Some(BYTES), ..GetParams::page(thread) };
        link.try_ask::<Get>(params, move |answer| {
            Change::Ahead(Came::One(thread, at, answer.ok().map(Box::new))).into()
        });
    }

    pub fn came_ahead(&mut self, came: Came) {
        let ahead = &mut self.ahead;
        let (thread, at) = match came {
            Came::Index(index) => return ahead.index = Some(index),
            Came::One(thread, at, Some(snapshot)) => return ahead.step = Step::Came(thread, at, snapshot),
            Came::Kept(thread, at, true) => {
                ahead.step = Step::None;
                return ahead.has(thread, at);
            }
            Came::One(thread, at, None) | Came::Kept(thread, at, false) => (thread, at),
        };
        ahead.step = Step::None;
        // One that was cut goes again with the next connection.
        if self.connected {
            ahead.failed.insert((thread, at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, Time};
    use serde_json::json;

    fn thread(at: i64, more: serde_json::Value) -> Thread {
        let mut thread = json!({
            "id": ThreadId::new(), "projectId": null, "title": "Said", "titleSource": "user", "providerId": "echo",
            "accountId": AccountId::new(), "permissionMode": "default", "cwd": "/", "status": "idle", "unread": false,
            "archived": false, "pinned": false, "createdAt": 0, "updatedAt": at,
        });
        thread.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(thread).expect("a conversation")
    }

    #[test]
    fn the_last_ones_that_changed_come_first_and_only_once() {
        let all = [
            thread(1, json!({})),
            thread(5, json!({ "incognito": true })),
            thread(4, json!({ "status": "running" })),
            thread(3, json!({})),
            thread(6, json!({ "archived": true })),
        ];
        let (old, new) = (all[0].id, all[3].id);
        let mut store = Store { threads: all.to_vec().into(), connected: true, ..Store::default() };
        let next = |store: &Store| store.ahead.next(store);
        assert_eq!(next(&store), None, "what is there already is not known yet");
        store.came_ahead(Came::Index(Index::from([(new, 2)])));
        assert_eq!(next(&store), Some((new, 3)), "it changed since");
        store.came_ahead(Came::Kept(new, 3, true));
        assert_eq!(next(&store), Some((old, 1)));
        store.came_ahead(Came::One(old, 1, None));
        assert_eq!(next(&store), None, "it is not asked for again as it is");
        store.threads.get_mut(old).unwrap().updated_at = Time(7);
        assert_eq!(next(&store), Some((old, 7)));
    }

    #[test]
    fn those_that_are_gone_leave_nothing() {
        let run = tokio::runtime::Runtime::new().unwrap();
        let folder = std::env::temp_dir().join(format!("boite-ahead-{}", ThreadId::new()));
        let (gone, stays) = (ThreadId::new(), ThreadId::new());
        let names = || {
            let mut all: Vec<_> =
                folder.join(talks::FOLDER).read_dir().unwrap().map(|one| one.unwrap().file_name()).collect();
            all.sort();
            all
        };
        for one in [gone, stays] {
            run.block_on(talks::write(&folder, one, b"{}".to_vec())).unwrap();
        }
        assert_eq!(names().len(), 2);
        run.block_on(settle(folder.clone(), BTreeSet::from([stays]), Index::from([(stays, 2)])));
        let mut left = [format!("{stays}.json"), FILE.to_string()].map(std::ffi::OsString::from);
        left.sort();
        assert_eq!(names(), left);
        assert_eq!(run.block_on(read(&folder)), Index::from([(stays, 2)]));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
