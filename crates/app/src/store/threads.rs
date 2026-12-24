//! The conversations in the order the core gave them, each found at once by its id: every row of the list asks for its
//! own at each frame.

use api::{ThreadId, threads::Thread};
use std::{collections::HashMap, mem, slice};

#[derive(Default)]
pub struct Threads {
    all: Vec<Thread>,
    places: HashMap<ThreadId, usize>,
}

impl From<Vec<Thread>> for Threads {
    fn from(all: Vec<Thread>) -> Self {
        let places = all.iter().enumerate().map(|(place, thread)| (thread.id, place)).collect();
        Self { all, places }
    }
}

impl Threads {
    pub fn iter(&self) -> slice::Iter<'_, Thread> {
        self.all.iter()
    }

    pub fn get(&self, id: ThreadId) -> Option<&Thread> {
        self.all.get(*self.places.get(&id)?)
    }

    pub fn get_mut(&mut self, id: ThreadId) -> Option<&mut Thread> {
        self.all.get_mut(*self.places.get(&id)?)
    }

    /// Takes the place of the one known by its id, or the last place.
    pub fn put(&mut self, thread: Thread) {
        if let Some(known) = self.get_mut(thread.id) {
            *known = thread;
        } else {
            self.places.insert(thread.id, self.all.len());
            self.all.push(thread);
        }
    }

    pub fn retain(&mut self, stays: impl Fn(&Thread) -> bool) {
        let mut all = mem::take(&mut self.all);
        all.retain(stays);
        *self = all.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::AccountId;
    use serde_json::json;

    #[test]
    fn a_conversation_is_found_after_another_left() {
        let thread = |title: &str| -> Thread {
            serde_json::from_value(json!({
                "id": ThreadId::new(), "projectId": null, "title": title, "titleSource": "user", "providerId": "echo",
                "accountId": AccountId::new(), "permissionMode": "default", "cwd": "/", "status": "idle", "unread": false,
                "archived": false, "pinned": false, "createdAt": 0, "updatedAt": 0,
            }))
            .expect("a conversation")
        };
        let mut threads = Threads::from(vec![thread("first"), thread("second")]);
        let ids: Vec<_> = threads.iter().map(|thread| thread.id).collect();
        threads.put(thread("third"));
        threads.retain(|thread| thread.id != ids[0]);
        assert!(threads.get(ids[0]).is_none());
        assert_eq!(threads.get(ids[1]).map(|thread| &*thread.title), Some("second"));
        let titles: Vec<_> = threads.iter().map(|thread| &*thread.title).collect();
        assert_eq!(titles, ["second", "third"]);
    }
}
