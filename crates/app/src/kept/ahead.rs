//! The conversations that somebody spoke in last, kept before a person opens them: a phone that has no network any more
//! can read them. One is asked for at a time, seldom, and only when something changed there. They are beside those that a
//! person opened (`talks.rs`), which have more of each.

use super::talks;
use crate::{
    link::{Link, is_cut},
    store::{Change, Store},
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

/// Where they are, in the folder of their machine, and what says which.
pub const FOLDER: &str = "ahead";
const FILE: &str = "index.json";
/// How many are kept so, and how much of each: its last messages.
const MOST: usize = 30;
const MESSAGES: usize = 40;
const BYTES: usize = 128 << 10;
/// The machine gives the last message whatever its size: one that has more is not kept.
const LARGEST: usize = 2 << 20;
/// How many stay.
const STAY: usize = 100;
/// How long after the machine said what it has they are looked at, and how long until the next time, in seconds.
const SOON: f64 = 3.0;
const EVERY: f64 = 300.0;
/// How long the line is free between two of them.
const PAUSE: f64 = 1.0;
/// How many times one may be cut on its way, which it can be too much for, until it is asked for again much later. What
/// is cut has the line with it, so the others wait too.
const TRIES: u8 = 2;
const LATER: f64 = 3600.0;

/// Where that stands for one machine.
#[derive(Default)]
pub struct Ahead {
    /// Nothing until it was read.
    index: Option<Index>,
    reads: bool,
    due: Option<f64>,
    step: Step,
    /// One came just now.
    rests: bool,
    /// How many times those that were cut were tried, and when that is forgotten.
    cut: BTreeMap<ThreadId, (u8, f64)>,
    /// Those that the machine does not give, or that are not to be kept as they are.
    refused: BTreeSet<(ThreadId, i64)>,
    /// Nothing is asked for until then.
    held: f64,
    /// When they were looked at last.
    now: f64,
    /// Something came since the index was written down.
    has_new: bool,
    /// What is there was looked at since the window opened.
    is_swept: bool,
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
    /// One as it was then, or whether the line was cut before it came.
    One(ThreadId, i64, Result<Box<Json<Snapshot>>, bool>),
    /// Whether it was kept, or whether that is worth another try.
    Kept(ThreadId, i64, Result<(), bool>),
    /// One that is on screen was kept as it was then.
    Opened(ThreadId, i64),
    /// Those that are no more to be there are gone.
    Settled,
}

/// Those that may be kept, the last ones first. What a subagent says is in no list.
fn last(store: &Store) -> Vec<&Thread> {
    let is_private = |thread: &Thread| thread.incognito || thread.incognito_parent;
    let may = |thread: &&Thread| !is_private(thread) && !thread.archived && thread.parent_thread_id.is_none();
    let mut all: Vec<_> = store.threads.iter().filter(may).collect();
    all.sort_by_key(|thread| std::cmp::Reverse((thread.updated_at, thread.id)));
    all
}

impl Ahead {
    /// This one is kept as it was then.
    fn has(&mut self, thread: ThreadId, at: i64) {
        // Another machine has another index.
        if let Some(index) = &mut self.index {
            self.has_new |= index.insert(thread, at) != Some(at);
        }
    }

    /// The machine said again what it has: what is due since before knew less.
    pub fn anew(&mut self) {
        self.due = None;
    }

    /// Nothing of this one is kept any more.
    pub fn lost(&mut self, thread: ThreadId) {
        if self.index.as_mut().is_some_and(|index| index.remove(&thread).is_some()) {
            // The disk is to say so soon: it may come back as it was.
            (self.has_new, self.due) = (true, None);
        }
    }

    /// What the disk is to be made to say once no other is to come, when it says something else. Nothing is asked for
    /// until it does: one that came meanwhile would be let go of as it is written down.
    fn left(&mut self, stays: &BTreeSet<ThreadId>) -> Option<Index> {
        let has_new = std::mem::take(&mut self.has_new) || !std::mem::replace(&mut self.is_swept, true);
        // One that was deleted while this phone was away is said by nobody.
        let has_old = |index: &Index| index.keys().any(|thread| !stays.contains(thread));
        let index = self.index.as_mut().filter(|index| has_new || has_old(index));
        self.step = if index.is_some() { Step::Waits } else { Step::None };
        index.map(|index| {
            index.retain(|thread, _| stays.contains(thread));
            index.clone()
        })
    }

    /// The next one to ask for. One where an agent is at work changes all the time: it waits for its end.
    fn next(&self, store: &Store) -> Option<(ThreadId, i64)> {
        let index = self.index.as_ref()?;
        let open = store.open.as_ref().map(|open| open.thread);
        let is_new = |thread: &&Thread| {
            let is_kept = index.get(&thread.id) == Some(&thread.updated_at.0);
            let rests = !matches!(thread.status, ThreadStatus::Queued | ThreadStatus::Running);
            let may = !self.refused.contains(&(thread.id, thread.updated_at.0))
                && self.cut.get(&thread.id).is_none_or(|(tries, _)| *tries < TRIES);
            !is_kept && rests && open != Some(thread.id) && may
        };
        let thread = last(store).into_iter().take(MOST).find(is_new)?;
        Some((thread.id, thread.updated_at.0))
    }
}

async fn read(folder: &Path) -> Index {
    let read = vault::read(&folder.join(FOLDER).join(FILE)).await.ok().flatten();
    read.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

async fn write(folder: &Path, index: &Index) {
    if let Ok(text) = serde_json::to_vec(index) {
        // Without it all of them are asked for again, and nothing else.
        let _ = vault::write(&folder.join(FOLDER).join(FILE), text).await;
    }
}

/// Lets go of the conversations that are no more to be there, and writes down what the others are.
async fn settle(home: PathBuf, stays: BTreeSet<ThreadId>, index: Index) {
    let folder = home.join(FOLDER);
    for name in vault::names(&folder).await {
        let thread = name.split('.').next().and_then(|name| name.parse::<ThreadId>().ok());
        if thread.is_some_and(|thread| !stays.contains(&thread)) {
            vault::forget(&folder.join(name));
        }
    }
    write(&home, &index).await;
}

/// Writes one down, without what is only so while the machine is there. Says when it is not whether that is worth another
/// try.
async fn keep(folder: &Path, thread: ThreadId, came: &Json<Snapshot>) -> Result<(), bool> {
    let Some(mut snapshot) = Some(came).filter(|came| came.text().len() <= LARGEST).and_then(|came| came.read().ok())
    else {
        return Err(false);
    };
    match talks::may_stay(&snapshot) {
        Some(true) => {}
        Some(false) => {
            // What was kept before a secret was asked for goes too.
            talks::forget(folder, thread);
            return Ok(());
        }
        // The machine is newer than this phone, which has what a person opened without the part that it cannot read.
        None => return Err(false),
    }
    let shown = &mut snapshot.shown;
    (shown.background, shown.background_history, shown.memory_events) = Default::default();
    shown.suggestion = None;
    // The disk may be full.
    talks::write(&folder.join(FOLDER), &snapshot).await.map_err(|_| true)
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
        self.ahead.now = now;
        if std::mem::take(&mut self.ahead.rests) {
            self.ahead.due = Some(now + PAUSE);
        }
        let due = self.ahead.due.get_or_insert(now + SOON).max(self.ahead.held);
        if now < due {
            return ctx.request_repaint_after_secs((due - now) as f32);
        }
        match std::mem::replace(&mut self.ahead.step, Step::Waits) {
            Step::None => {}
            Step::Waits => return,
            // The phone may have gone to another machine meanwhile.
            Step::Came(thread, ..) if self.thread(thread).is_none() => {}
            Step::Came(thread, at, snapshot) => {
                let (folder, mut index) = (folder.to_owned(), self.ahead.index.clone().unwrap_or_default());
                return link.later(move || async move {
                    let is_kept = keep(&folder, thread, &snapshot).await;
                    if is_kept.is_ok() {
                        // The phone may end the application long before the last one of them.
                        index.insert(thread, at);
                        write(&folder, &index).await;
                    }
                    Change::Ahead(Came::Kept(thread, at, is_kept)).into()
                });
            }
        }
        let Some((thread, at)) = self.ahead.next(self) else {
            self.ahead.due = Some(now + EVERY);
            self.ahead.cut.retain(|_, (_, until)| *until > now);
            let stays: BTreeSet<_> = last(self).into_iter().take(STAY).map(|thread| thread.id).collect();
            if let Some(index) = self.ahead.left(&stays) {
                let folder = folder.to_owned();
                link.later(move || async move {
                    settle(folder, stays, index).await;
                    Change::Ahead(Came::Settled).into()
                });
            }
            return;
        };
        let params = GetParams { limit: Some(MESSAGES), max_bytes: Some(BYTES), ..GetParams::page(thread) };
        link.try_ask::<Get>(params, move |answer| {
            Change::Ahead(Came::One(thread, at, answer.map(Box::new).map_err(|problem| is_cut(&problem)))).into()
        });
    }

    pub fn came_ahead(&mut self, came: Came) {
        // One that was deleted as it was written down is not kept, nor one of the machine before.
        let is_there =
            matches!(&came, Came::Kept(thread, ..) | Came::Opened(thread, _) if self.thread(*thread).is_some());
        let ahead = &mut self.ahead;
        let (thread, at, is_cut) = match came {
            Came::Index(index) => return ahead.index = Some(index),
            Came::Settled => return ahead.step = Step::None,
            Came::Opened(thread, at) => {
                return if is_there {
                    ahead.has(thread, at)
                };
            }
            Came::One(thread, at, Ok(snapshot)) => return ahead.step = Step::Came(thread, at, snapshot),
            Came::Kept(thread, at, Ok(())) => {
                (ahead.step, ahead.rests) = (Step::None, true);
                if is_there {
                    ahead.has(thread, at);
                } else {
                    // The disk has it, and is looked at again.
                    ahead.has_new = true;
                }
                ahead.cut.remove(&thread);
                return;
            }
            Came::One(thread, at, Err(is_cut)) | Came::Kept(thread, at, Err(is_cut)) => (thread, at, is_cut),
        };
        (ahead.step, ahead.rests) = (Step::None, true);
        if is_cut {
            let (tries, until) = ahead.cut.entry(thread).or_default();
            (*tries, *until) = (*tries + 1, ahead.now + LATER);
            ahead.held = ahead.now + EVERY;
        } else {
            ahead.refused.insert((thread, at));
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
            thread(8, json!({ "parentThreadId": ThreadId::new() })),
        ];
        let (old, new) = (all[0].id, all[3].id);
        let mut store = Store { threads: all.to_vec().into(), connected: true, ..Store::default() };
        let next = |store: &Store| store.ahead.next(store);
        assert_eq!(next(&store), None, "what is there already is not known yet");
        store.came_ahead(Came::Index(Index::from([(new, 2)])));
        assert_eq!(next(&store), Some((new, 3)), "it changed since");
        store.came_ahead(Came::Kept(new, 3, Ok(())));
        assert_eq!(next(&store), Some((old, 1)));
        store.came_ahead(Came::One(old, 1, Err(true)));
        assert_eq!(next(&store), Some((old, 1)), "the line was cut");
        assert!(store.ahead.held >= EVERY, "and is left alone for a while");
        store.came_ahead(Came::One(old, 1, Err(false)));
        assert_eq!(next(&store), None, "it is not asked for again as it is");
        store.threads.get_mut(old).unwrap().updated_at = Time(7);
        assert_eq!(next(&store), Some((old, 7)));
        store.came_ahead(Came::Opened(old, 7));
        assert_eq!(next(&store), None);
        store.ahead.lost(old);
        assert_eq!(next(&store), Some((old, 7)), "it was deleted, and came back");
        store.came_ahead(Came::One(old, 7, Err(true)));
        store.threads.get_mut(old).unwrap().updated_at = Time(9);
        assert_eq!(next(&store), None, "it is too much for the line, whatever is new in it");
        store.ahead.has_new = false;
        store.came_ahead(Came::Kept(ThreadId::new(), 1, Ok(())));
        assert!(store.ahead.has_new, "the file of one that is gone goes too");
    }

    /// The words of a machine that is newer than this phone, and a secret that is asked for.
    #[test]
    fn what_cannot_be_read_leaves_what_a_person_opened() {
        let run = tokio::runtime::Runtime::new().unwrap();
        let folder = std::env::temp_dir().join(format!("boite-ahead-{}", ThreadId::new()));
        let one = thread(3, json!({}));
        let opened = folder.join(talks::FOLDER).join(format!("{}.json", one.id));
        run.block_on(vault::write(&opened, b"{}".to_vec())).unwrap();
        let came = |message: serde_json::Value| {
            let shown =
                json!({ "messages": [message], "turns": [], "commands": [], "permissions": [], "questions": [] });
            let mut snapshot = serde_json::to_value(&one).unwrap();
            snapshot.as_object_mut().unwrap().extend(shown.as_object().unwrap().clone());
            Json::<Snapshot>::trusted(snapshot.to_string())
        };
        let newer = came(json!({ "parts": 1 }));
        assert!(newer.read().is_ok(), "{:?}", newer.read().err());
        assert_eq!(run.block_on(keep(&folder, one.id, &newer)), Err(false));
        assert!(opened.exists(), "nothing says that a secret was asked for there");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// One that came while the others were let go of was let go of too.
    #[test]
    fn nothing_is_asked_for_while_the_disk_is_put_in_order() {
        let (gone, stays) = (ThreadId::new(), ThreadId::new());
        let mut store = Store::default();
        store.came_ahead(Came::Index(Index::from([(gone, 1), (stays, 2)])));
        let left = BTreeSet::from([stays]);
        assert_eq!(store.ahead.left(&left), Some(Index::from([(stays, 2)])));
        store.ahead.anew();
        assert!(matches!(store.ahead.step, Step::Waits), "whatever the machine says meanwhile");
        store.came_ahead(Came::Settled);
        assert!(matches!(store.ahead.step, Step::None));
        assert_eq!(store.ahead.left(&left), None, "it is as it is to be");
        assert!(matches!(store.ahead.step, Step::None), "so nothing is waited for");
    }

    #[test]
    fn those_that_are_gone_leave_nothing() {
        let run = tokio::runtime::Runtime::new().unwrap();
        let folder = std::env::temp_dir().join(format!("boite-ahead-{}", ThreadId::new()));
        let (gone, stays) = (ThreadId::new(), ThreadId::new());
        let names = || {
            let mut all: Vec<_> = folder.join(FOLDER).read_dir().unwrap().map(|one| one.unwrap().file_name()).collect();
            all.sort();
            all
        };
        for one in [gone, stays] {
            run.block_on(vault::write(&folder.join(FOLDER).join(format!("{one}.json")), b"{}".to_vec())).unwrap();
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
