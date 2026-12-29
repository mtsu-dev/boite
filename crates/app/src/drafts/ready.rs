//! A conversation made ready while its first prompt is still being written: the core makes its folder or its worktree,
//! and begins its agent. Nobody waits for them once it is sent.

use super::{Drafts, Written};
use crate::{
    app::Shown,
    choices,
    link::Link,
    store::{News, Store},
};
use api::{
    MessageId, Problem, ProjectId,
    composer::{Choice, Expect, Prepare, Queued, Release, ReleaseParams},
    projects::ProjectParams,
    threads::{CreateParams, First, NewWorktree},
};
use serde_json::Value;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// How long the core keeps one.
const LIFETIME: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Ready {
    /// The draft in view that begins in a worktree, once the remote of its project was asked.
    expected: Option<(Shown, ProjectId)>,
    now: Option<One>,
    /// What the core could not make, or took back after its time, with what was written by then.
    spent: Option<(String, Option<String>)>,
    /// The prompt whose conversation is being made of the last one, which another would take the place of.
    given: Option<String>,
}

struct One {
    id: String,
    /// All that was chosen for it: another choice needs another one.
    what: String,
    since: Instant,
    failed: Arc<AtomicBool>,
}

impl Ready {
    fn release(&mut self, link: &Link) {
        if let Some(One { id, .. }) = self.now.take() {
            give_back(link, id);
        }
    }

    /// The name of what was made ready for this. The conversation of the prompt takes it.
    pub fn take(&mut self, link: &Link, asked: &CreateParams, prompt: &str) -> Option<String> {
        if self.now.as_ref()?.what != what(asked) || self.now.as_ref()?.failed.load(Relaxed) {
            self.release(link);
            return None;
        }
        self.given = Some(prompt.into());
        self.now.take().map(|one| one.id)
    }

    /// The conversation of this prompt is there, or will not be.
    pub fn over(&mut self, prompt: &str) {
        self.given.take_if(|given| given == prompt);
    }
}

pub fn give_back(link: &Link, preparation_id: String) {
    link.try_ask::<Release>(ReleaseParams { preparation_id }, |_| News::Done);
}

/// Whether the core has no more what was made ready, which costs nothing but the time it would have saved.
pub fn is_lost(problem: &Problem) -> bool {
    let reason = problem.data.as_ref().and_then(|data| data["reason"].as_str());
    reason.is_some_and(|reason| reason.starts_with("draft-preparation-"))
}

fn what(asked: &CreateParams) -> String {
    serde_json::to_string(asked).unwrap_or_default()
}

/// The conversation of a draft, as the core is asked for it.
pub fn asked(shown: Shown, project_id: ProjectId, choice: Choice, isolated: bool) -> CreateParams {
    let Choice { provider_id, account_id, permission_mode, model, effort, speed } = choice;
    CreateParams {
        project_id,
        provider_id,
        account_id,
        title: None,
        cwd: None,
        worktree: isolated.then(NewWorktree::default),
        model,
        effort,
        speed: speed.flatten(),
        permission_mode: Some(permission_mode),
        incognito: shown.is_private(),
        context: None,
        client_request_id: None,
        preparation_id: None,
        subscribe: false,
        first: None,
    }
}

/// A prompt of nothing but words goes with its conversation, and saves a trip. It is in the box of that conversation as
/// well, by the same name: the core says it once.
pub fn first(prompt: &Queued) -> Option<First> {
    let is_bare = prompt.attachments.is_empty() && prompt.more.is_empty() && prompt.after_compaction.is_none();
    // One that begins so may be for Boite, and not for the agent.
    (is_bare && !prompt.text.is_empty() && !prompt.text.starts_with('/')).then(|| First {
        prompt: prompt.text.clone(),
        attachments: Vec::new(),
        attachment_ids: Vec::new(),
        preview_references: Vec::new(),
        client_request_id: Some(prompt.id.clone()),
    })
}

fn wanted(written: &Written, store: &Store, shown: Shown) -> Option<CreateParams> {
    let project = shown.draft()?.or_else(|| store.apart())?;
    let choice = written.choice.clone().or_else(|| choices::first(store))?;
    Some(asked(shown, project, choice, written.worktree == Some(true)))
}

impl Drafts {
    /// Has the core make ready what is in view. Nothing is in view of a window that is hidden, or of a machine that is
    /// not in front.
    pub fn prepare(&mut self, link: &Link, store: &Store, shown: Shown) {
        let shown = self.named(shown);
        let can = store.connected && store.features.get("draftPreparation").and_then(Value::as_bool) == Some(true);
        let written = self.boxes.get(&shown).filter(|_| can);
        let isolated = written.is_some_and(|written| written.worktree == Some(true));
        let expected = shown.draft().flatten().filter(|_| isolated).map(|project| (shown, project));
        if self.ready.expected != expected {
            self.ready.expected = expected;
            if let Some((_, project_id)) = expected {
                link.try_ask::<Expect>(ProjectParams { project_id }, |_| News::Done);
            }
        }
        let written = written.filter(|written| self.ready.given.is_none() && !written.is_empty());
        let Some((written, asked)) = written.and_then(|written| Some((written, wanted(written, store, shown)?))) else {
            self.ready.spent = None;
            return self.ready.release(link);
        };
        let what = what(&asked);
        if let Some(one) = &self.ready.now {
            let (is_same, failed) = (one.what == what, one.failed.load(Relaxed));
            if is_same && !failed && one.since.elapsed() < LIFETIME {
                return;
            }
            self.ready.spent = is_same.then(|| (what.clone(), (!failed).then(|| written.text.clone())));
            self.ready.release(link);
        }
        // The next letter has one made again after its time: whoever left the draft there for that long does not need it.
        // What cannot be made is not asked for again until something else is chosen.
        let is_same = |text: &Option<String>| text.as_ref().is_none_or(|text| *text == written.text);
        if self.ready.spent.as_ref().is_some_and(|(of, text)| *of == what && is_same(text)) {
            return;
        }
        let (id, failed) = (MessageId::new().to_string(), Arc::<AtomicBool>::default());
        let fails = failed.clone();
        link.try_ask::<Prepare>(CreateParams { preparation_id: Some(id.clone()), ..asked }, move |answer| {
            fails.store(answer.is_err(), Relaxed);
            News::Done
        });
        self.ready.now = Some(One { id, what, since: Instant::now(), failed });
    }
}
