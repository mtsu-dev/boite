//! The list of another machine as it last was, which stands in its place while that machine is away.

use crate::{
    desk::away::Away,
    kept::talks,
    link::Link,
    store::{News, Store},
    vault,
};
use api::{Time, accounts::Account, projects::Category, projects::Project, providers::Provider, threads::Thread};
use egui::Context;
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
};

const FILE: &str = "list.json";
/// How long after the machine said what it has that is written, and how seldom after that, in seconds.
const SOON: f64 = 1.0;
const SELDOM: f64 = 60.0;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Copy {
    /// When the window heard of the machine for the last time.
    at: Time,
    projects: Vec<Project>,
    categories: Vec<Category>,
    accounts: Vec<Account>,
    providers: Vec<Provider>,
    threads: Vec<Thread>,
}

/// What became of the copy of a machine.
#[derive(Default)]
pub struct Copied {
    /// When what shows was so, as long as it is a copy.
    pub at: Option<Time>,
    /// When it is written next, and the lists that were.
    due: Option<f64>,
    of: u64,
    /// That was after the machine left.
    whole: bool,
}

impl Copied {
    /// The machine is there: what shows is its own again.
    pub fn over(&mut self) {
        (self.at, self.whole) = (None, false);
    }
}

impl Copy {
    /// Nothing when there is none, or none that this build can read.
    pub async fn read(folder: &Path) -> Option<Self> {
        serde_json::from_slice(&vault::read(&folder.join(FILE)).await.ok()??).ok()
    }

    fn of(store: &Store) -> Self {
        Self {
            at: Time::now(),
            projects: store.projects.clone(),
            categories: store.categories.clone(),
            accounts: store.accounts.clone(),
            providers: store.providers.clone(),
            // One that leaves nothing behind leaves nothing here.
            threads: store.threads.iter().filter(|thread| !thread.incognito).cloned().collect(),
        }
    }

    async fn write(&self, folder: &Path) -> io::Result<()> {
        vault::write(&folder.join(FILE), serde_json::to_vec(self)?).await
    }
}

/// What a machine that left, or turned this one away, said is kept no more.
pub fn forget(folder: &Path) {
    vault::forget(&folder.join(FILE));
    if vault::TALKS {
        vault::forget(&folder.join(talks::FOLDER));
    }
}

impl Store {
    /// What the machine had the last time stands there until it answers.
    pub fn stand(&mut self, copy: Copy) {
        if self.connected || self.listed || self.away == Away::Refused {
            return;
        }
        self.copied.at = Some(copy.at);
        (self.projects, self.categories, self.listed) = (copy.projects, copy.categories, true);
        (self.accounts, self.providers) = (copy.accounts, copy.providers);
        self.heard = [true, true, false];
        self.threads = copy.threads.into();
    }

    /// Nothing of a machine shows that turned this one away before it said anything.
    pub fn unstand(&mut self) {
        if self.copied.at.take().is_some() {
            self.lists_nothing();
        }
    }

    /// Nothing of the machine before shows, nor is written down as of this one, once the window is of another.
    #[cfg(any(test, target_os = "android"))]
    pub fn begins_elsewhere(&mut self) {
        (self.open, self.copied) = (None, Copied::default());
        self.requests.clear();
        self.lists_nothing();
    }

    fn lists_nothing(&mut self) {
        (self.listed, self.heard) = (false, [false; 3]);
        (self.projects, self.categories, self.accounts, self.providers) = Default::default();
        self.threads = Vec::new().into();
        self.version += 1;
    }

    /// Writes down what it has when that changed, seldom, and at once when the machine left.
    pub fn copies(&mut self, ctx: &Context, link: &Link, folder: impl FnOnce() -> Option<PathBuf>) {
        let is_known = self.listed && self.heard[2] && self.away != Away::Refused;
        if !is_known || self.copied.of == self.version || self.copied.whole && !self.connected {
            return;
        }
        let now = ctx.input(|input| input.time);
        let due = *self.copied.due.get_or_insert(now + SOON);
        if self.connected && now < due {
            return ctx.request_repaint_after_secs((due - now) as f32);
        }
        (self.copied.due, self.copied.of, self.copied.whole) = (Some(now + SELDOM), self.version, !self.connected);
        let Some(folder) = folder() else { return };
        let copy = Copy::of(self);
        link.later(move || async move {
            // Without it the list is empty while that machine is away, and nothing else.
            let _ = copy.write(&folder).await;
            News::Inside
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, ThreadId};
    use serde_json::json;
    use std::fs;

    fn thread(title: &str, incognito: bool) -> Thread {
        serde_json::from_value(json!({
            "id": ThreadId::new(), "projectId": null, "title": title, "titleSource": "user", "providerId": "echo",
            "accountId": AccountId::new(), "permissionMode": "default", "cwd": "/", "status": "idle", "unread": false,
            "archived": false, "pinned": false, "createdAt": 0, "updatedAt": 0, "incognito": incognito,
        }))
        .expect("a conversation")
    }

    #[test]
    fn a_copy_stands_until_the_machine_answers_and_leaves_out_what_is_private() {
        let run = tokio::runtime::Runtime::new().unwrap();
        let read = |folder: &Path| run.block_on(Copy::read(folder));
        let folder = std::env::temp_dir().join(format!("boite-copy-{}", ThreadId::new()));
        let known = vec![thread("Said", false), thread("Private", true)];
        let store = Store { threads: known.into(), listed: true, ..Store::default() };
        run.block_on(Copy::of(&store).write(&folder)).unwrap();
        let mut store = Store::default();
        store.stand(read(&folder).unwrap());
        assert_eq!(store.threads.iter().map(|thread| &*thread.title).collect::<Vec<_>>(), ["Said"]);
        assert!(store.copied.at.is_some() && !store.is_heard());
        store.unstand();
        assert!(store.threads.iter().next().is_none() && !store.listed);
        // One that answered already is not covered by what it had.
        store.connected = true;
        store.stand(read(&folder).unwrap());
        assert!(store.copied.at.is_none());
        // Another machine that answers has nothing of the one before, until it says what it has.
        (store.threads, store.listed, store.heard) = (vec![thread("Of the first", false)].into(), true, [true; 3]);
        store.begins_elsewhere();
        assert!(store.threads.iter().next().is_none() && !store.is_told() && !store.is_heard());
        forget(&folder);
        assert!(read(&folder).is_none());
        fs::remove_dir_all(folder).unwrap();
    }
}
