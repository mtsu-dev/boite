//! The conversations that the change under way read or wrote, as they are now. The end of a turn asks for its own some
//! forty times, from one part of the core after the other, and reading its JSON each time was a tenth of that change.

use api::{ThreadId, threads::Thread};
use std::{cell::RefCell, collections::BTreeMap};

/// How many at once: a change that goes through them all holds no more.
const MOST: usize = 16;

/// Empty outside of a change: a connection hears nothing of what another one wrote.
#[derive(Default)]
pub struct Kept(RefCell<Option<BTreeMap<ThreadId, Thread>>>);

impl Kept {
    /// A change begins, or what it read until here may no longer be so.
    pub(super) fn begin(&self) {
        self.0.replace(Some(BTreeMap::new()));
    }

    pub(super) fn end(&self) {
        self.0.take();
    }

    pub fn find(&self, id: ThreadId) -> Option<Thread> {
        self.0.borrow().as_ref()?.get(&id).cloned()
    }

    pub fn put(&self, thread: &Thread) {
        if let Some(kept) = &mut *self.0.borrow_mut() {
            if kept.len() >= MOST && !kept.contains_key(&thread.id) {
                kept.clear();
            }
            kept.insert(thread.id, thread.clone());
        }
    }
}

/// A conversation for the tests.
#[cfg(test)]
pub(super) fn sample() -> Thread {
    use api::accounts::{Account, AccountStatus};
    let account = Account {
        id: api::AccountId::new(),
        provider_id: "echo".into(),
        label: "Echo".into(),
        isolation_dir: None,
        status: AccountStatus::Ok,
        identity: None,
        created_at: api::Time(0),
        login_revision: None,
    };
    crate::threads::blank(api::Time(0), &account, "/".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_its_last_conversations_until_it_is_over() {
        let mut thread = sample();
        let kept = Kept::default();
        let title = |thread: &Thread| kept.find(thread.id).map(|thread| thread.title);
        kept.put(&thread);
        assert_eq!(title(&thread), None, "no change is under way");

        kept.begin();
        kept.put(&thread);
        thread.title = "Another".into();
        kept.put(&thread);
        assert_eq!(title(&thread).as_deref(), Some("Another"));
        for _ in 0..3 * MOST {
            kept.put(&Thread { id: ThreadId::new(), ..thread.clone() });
            assert!(kept.0.borrow().as_ref().unwrap().len() <= MOST);
        }

        kept.put(&thread);
        kept.end();
        assert_eq!(title(&thread), None);
        kept.begin();
        assert_eq!(title(&thread), None, "the next change reads it again");
    }
}
