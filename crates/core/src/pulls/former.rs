//! What an agent watched in the core before this one, and what it knew of it.

use super::{
    news::{Change, Memory},
    remarks::{Remark, RemarkKind},
    told::Told,
};
use api::{
    Time,
    pulls::{PullRequestWatch, Seen},
};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Former {
    url: String,
    repository: String,
    number: u64,
    since: Time,
    seen: Option<Seen>,
    memory: Known,
    /// What it had not told yet.
    #[serde(default)]
    pending: Vec<Pending>,
}

/// The names of the checks that failed are not enough to know them again: one that still does is told once more.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Known {
    pub head: Option<String>,
    pub passed: Vec<String>,
    pub conflicting: bool,
    pub behind: bool,
    pub queued: bool,
    pub remarks_through: String,
    pub remark_ids: Vec<String>,
}

/// Only what people wrote is not found again by looking.
#[derive(Deserialize)]
struct Pending {
    #[serde(default)]
    remarks: Vec<Said>,
}

#[derive(Deserialize)]
struct Said {
    id: String,
    author: String,
    body: String,
    url: String,
    path: Option<String>,
    state: Option<String>,
}

/// Which pull requests that were over an agent was asked about, or a person did not want to hear of any more.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Asked {
    asked: Vec<String>,
    dismissed: Vec<String>,
    restored_checkout: Option<Checkout>,
}

/// What a conversation had at hand when a person brought it back.
#[derive(Deserialize)]
struct Checkout {
    cwd: String,
    branch: Option<String>,
}

impl Asked {
    pub fn split(self) -> (Vec<String>, Option<(String, Option<String>)>) {
        let Self { asked, dismissed, restored_checkout: restored } = self;
        ([asked, dismissed].concat(), restored.map(|Checkout { cwd, branch }| (cwd, branch)))
    }
}

impl Former {
    /// What the conversation shows, and what it knows.
    pub fn split(self) -> (PullRequestWatch, (String, Told)) {
        let Self { url, repository, number, since, seen, memory, pending } = self;
        let remarks = pending.into_iter().flat_map(|pending| pending.remarks).map(|said| {
            let Said { id, author, body, url, path, state } = said;
            let (at, kind) = (String::new(), RemarkKind::Comment);
            Remark { id, author, bot: false, body, url, at, edited: None, path, line: None, state, kind }
        });
        let remarks = remarks.collect::<Vec<_>>();
        let waiting = if remarks.is_empty() { vec![] } else { vec![Change::said(&remarks)] };
        let told = Told::before(Memory::from(memory), waiting);
        (PullRequestWatch { url: url.clone(), repository, number, since, seen, paused: None }, (url, told))
    }
}
