//! What an agent watched in the core before this one, and what it knew of it.

use super::{
    news::{Change, Memory},
    remarks::{Remark, RemarkKind},
    told::Told,
};
use crate::outside;
use api::{
    Time,
    pulls::{PullRequestWatch, Seen},
};
use serde::Deserialize;
use std::{collections::BTreeMap, time::Duration};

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

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Known {
    pub head: Option<String>,
    pub passed: Vec<String>,
    pub conflicting: bool,
    pub behind: bool,
    pub queued: bool,
    /// By the name of a check, `[conclusion, address, start, end]`, or the first two of a status.
    failed_runs: BTreeMap<String, String>,
    /// `[commit, name, conclusion]`.
    base_failure: Option<String>,
    base_failure_at: Option<String>,
    remarks_through: String,
}

impl Known {
    /// The checks that it knew had failed, each as [`Run::key`](super::reading::Run::key) has it.
    pub fn failed(&self) -> Vec<String> {
        let known = self.failed_runs.iter().filter_map(|(name, run)| {
            let run = serde_json::from_str::<Vec<String>>(run).ok()?;
            let [conclusion, url, moments @ ..] = &run[..] else { return None };
            let moment = moments.iter().rfind(|at| !at.is_empty()).map_or("", |at| at);
            Some([name, conclusion, url, moment].join("\n"))
        });
        known.collect()
    }

    pub fn base(&self) -> Option<String> {
        let mut run = serde_json::from_str::<Vec<String>>(self.base_failure.as_ref()?).ok()?;
        run.push(self.base_failure_at.clone().unwrap_or_default());
        Some(run.join("\n"))
    }

    /// The second after the last remark. It gave remarks other names, by which none would be known again.
    pub fn through(&self) -> Time {
        outside::moment(&self.remarks_through) + Duration::from_secs(1)
    }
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
