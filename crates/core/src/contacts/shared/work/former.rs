//! The jobs of the Boite before this one. What was done stays done, on both sides. What was at work here is no more: like
//! any other start of the core, this one leaves it to whoever asked for it.

use super::{Kept, Root, Work};
use crate::{
    error::Result,
    protected::Bound,
    store::{Document, Tx},
    token::hex,
};
use api::{
    AccountId, ThreadId,
    shared::{Job, JobStatus, Task},
};
use ring::digest::{SHA256, digest};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashMap, path::PathBuf};

/// A job as that Boite wrote it down.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Former {
    role: Role,
    job: Job,
    /// The same, as it was written.
    said: Value,
    input: Task,
    repository: String,
    account_id: Option<AccountId>,
    root_id: Option<ThreadId>,
    cancel_request: Option<String>,
    /// A hash of the job as the other side last heard of it.
    notified: Option<String>,
    /// What it was to become as soon as nothing of it ran any more.
    stopping: Option<JobStatus>,
    checkout_path: Option<PathBuf>,
    /// The branch and the folder of its conversation.
    branch: Option<String>,
    cwd: Option<PathBuf>,
}

#[derive(PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Host,
    Source,
}

impl Former {
    /// With the name that its account has here.
    pub fn on(mut self, accounts: &HashMap<AccountId, AccountId>) -> Self {
        self.account_id = self.account_id.map(|id| accounts.get(&id).copied().unwrap_or(id));
        self
    }

    /// The job, and on which side of it this machine is.
    pub fn name(&self) -> String {
        let role = if self.role == Role::Host { "host" } else { "source" };
        format!("{}/{role}", self.job.id)
    }

    /// The conversations that it stands on here.
    pub fn threads(&self) -> impl Iterator<Item = ThreadId> {
        let source = self.job.source.thread_id.thread().filter(|_| self.role == Role::Source);
        self.root_id.into_iter().chain(source)
    }

    pub fn take_over(self, tx: &mut Tx) -> Result<()> {
        let (is_here, mut job) = (self.role == Role::Host, self.job);
        let mut told = self.notified.filter(|told| *told == hash(self.said)).map(|_| job.revision);
        // Its agent is held to that folder even if nothing else is known of whom it worked for.
        if let (true, Some(worker)) = (is_here, job.worker.as_ref().and_then(|worker| worker.thread_id.thread())) {
            let checkout = self.checkout_path.or(self.cwd);
            let bound = checkout.map(|checkout| Bound { checkout, branch: self.branch, reads: vec![] });
            bound.put(tx, worker)?;
        }
        if tx.find::<Kept>(job.shared_project_id.clone())?.is_none() {
            return Ok(());
        }
        if let Some(status) = self.stopping.filter(|_| is_here && !job.status.is_over()) {
            (job.status, job.result, job.error) = (status, None, None);
            job.revision += 1;
        }
        if let Some(here) = tx.find::<Work>(job.id.clone())? {
            let counts = match (here.is_here, is_here) {
                // The machine that does it knows most.
                (false, true) => true,
                (true, false) => false,
                (true, true) => job.status.is_over() || !here.job.status.is_over(),
                (false, false) => job.revision >= here.job.revision,
            };
            if !counts {
                return Ok(());
            }
            // The other side takes nothing with a count that it had.
            if here.is_here && here.job != job {
                (job.revision, told) = (job.revision.max(here.job.revision + 1), None);
            }
        }
        let root = self.root_id.zip(self.account_id).filter(|_| is_here);
        let root = root.map(|(thread, account)| Root { thread, account });
        let (task, repository, cancel) = (self.input, self.repository, self.cancel_request.filter(|_| !is_here));
        tx.put(&Work { job, is_here, task, repository, root, cancel, told })
    }
}

/// As that Boite makes them.
fn hash(mut job: Value) -> String {
    job.sort_all_objects();
    hex(digest(&SHA256, job.to_string().as_bytes()))
}
