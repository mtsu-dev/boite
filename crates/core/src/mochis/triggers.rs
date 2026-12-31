//! What wakes a mochi from outside: a [webhook](webhook), [files](files) of a project, a pull request or an incident of
//! one, or [mail](super::mail).
//!
//! What happened [waits](waiting) as a [fact](super::facts) that is told alone, in a turn that begins with the prompt of
//! the trigger. It waits for the mochi, and for the cooldown of the trigger; what happens meanwhile joins it.

mod again;
pub mod files;
mod glob;
mod news;
mod waiting;
pub mod webhook;

pub use again::{again, changed};
pub use news::{of_incident, of_pull};
pub use waiting::{began, ended, is_one, is_test, label, let_go, mail_waits};

use super::{Mochi, mail, of_thread, words::text};
use crate::{
    error::{Error, Result, refuse},
    mcp::safe::Safe,
    requests::Request,
    router::{Caller, Routes},
    secrets::check_link,
    store::{Db, Document, Row, Tx},
    token,
};
use api::{
    MochiId, ProjectId, Removed, ThreadId, Time, TriggerId,
    mails::Mail,
    mochis::Standing,
    projects::{Project, ProjectKind},
    triggers::{
        Draft, Event, Incident, Outcome, Pull, Remove, Rotate, Rotated, Save, SaveParams, Saved, Source, Test,
        TestParams, Tested, Trigger, TriggerParams,
    },
};
use serde_json::json;
use std::mem::discriminant;
use waiting::Held;

/// How many one mochi has.
pub const MOST: usize = 50;
const PATTERNS: usize = 20;

impl Row for Trigger {
    const TABLE: &'static str = "triggers";
    const NAME: &'static str = "trigger";
    type Id = TriggerId;

    fn id(&self) -> TriggerId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.mochis_changed();
    }
}

pub fn routes(routes: &mut Routes) {
    routes.write::<Save>(save);
    routes.write::<Remove>(|tx, asked| {
        let trigger = own(tx, asked.trigger_id, asked.thread_id)?;
        forget(tx, &trigger)?;
        Ok(Removed { removed: true })
    });
    routes.write::<Test>(test);
    routes.write::<Rotate>(|tx, TriggerParams { trigger_id, .. }| {
        let trigger = tx.get::<Trigger>(trigger_id)?;
        if trigger.own.source != Source::Webhook {
            refuse!("triggerId: expected a webhook trigger");
        }
        if check_link(tx.app, tx.client, "").is_err() {
            refuse!("triggerId: rotate webhook secrets over HTTPS, Tailscale, a private network or the local app");
        }
        Ok(Rotated { trigger, secret: new_secret(tx, trigger_id)? })
    });
}

pub fn all(db: &Db) -> Result<Vec<Trigger>> {
    db.rows("ORDER BY rowid", [])
}

pub fn of(db: &Db, mochi: MochiId) -> Result<Vec<Trigger>> {
    db.rows("WHERE mochi = ?1 ORDER BY rowid", [mochi])
}

/// A refusal of what one field says.
pub fn of_field(field: &str, why: &str) -> Error {
    Error::Because(format!("{field}: {why}"), json!({ "field": field }))
}

/// The mochi that does for itself what `does` says. None when it is its person.
pub fn speaker(tx: &Tx, thread: Option<ThreadId>, does: &str) -> Result<Option<Mochi>> {
    let own = if let Caller::Agent(own) = tx.caller { Some(own) } else { None };
    let Some(thread) = thread.or(own) else { return Ok(None) };
    let why = || of_field("threadId", &format!("only a mochi {does}, from its own conversation"));
    of_thread(tx, thread)?.map(Some).ok_or_else(why)
}

/// What only a mochi or its person does.
const CHANGES: &str = "changes its own triggers";

/// A trigger of whoever asks.
fn own(tx: &Tx, id: TriggerId, thread: Option<ThreadId>) -> Result<Trigger> {
    let trigger = tx.get::<Trigger>(id)?;
    match speaker(tx, thread, CHANGES)? {
        Some(mochi) if mochi.profile.id != trigger.own.agent_id => {
            Err(of_field("triggerId", &format!("{id} is not one of {}'s triggers", mochi.name())))
        }
        _ => Ok(trigger),
    }
}

/// Whether a mochi works in a project.
pub fn is_open(db: &Db, project: ProjectId) -> Result<bool> {
    let project = db.find::<Project>(project)?;
    Ok(project.is_some_and(|it| it.archived != Some(true) && it.kind != Some(ProjectKind::Drafts)))
}

/// The one that Boite came with works in none.
fn works_in(db: &Db, mochi: &Mochi, project: ProjectId) -> Result<bool> {
    Ok(mochi.profile.builtin.is_none() && is_open(db, project)?)
}

/// Whether there is somebody to wake, for something that may be watched.
fn may_wake(db: &Db, trigger: &Trigger) -> Result<bool> {
    let Some(mochi) = db.find::<Mochi>(trigger.own.agent_id)? else { return Ok(false) };
    let is_there = match &trigger.own.source {
        Source::Mail { mailbox_id, .. } => mail::is_of(db, *mailbox_id, mochi.profile.id)?,
        source => source.project().map_or(Ok(true), |project| works_in(db, &mochi, project))?,
    };
    Ok(trigger.own.enabled && mochi.profile.own.status == Standing::Active && is_there)
}

fn checked(own: Draft) -> Result<Draft> {
    let wrong = |why: &str| Err(Error::Invalid(why.into()));
    if !(1..=86_400).contains(&own.cooldown_seconds) {
        return wrong("cooldownSeconds: expected 1 to 86400");
    }
    let source = match own.source {
        Source::File { project_id, patterns, debounce_ms } => {
            if patterns.len() > PATTERNS || has_twins(&patterns) {
                return wrong("source.patterns: expected at most 20 paths or globs, each once");
            }
            for (at, pattern) in patterns.iter().enumerate() {
                glob::check(pattern).map_err(|why| Error::Invalid(format!("source.patterns[{at}]: {why}")))?;
            }
            if !(50..=60_000).contains(&debounce_ms) {
                return wrong("source.debounceMs: expected 50 to 60000");
            }
            Source::File { project_id, patterns, debounce_ms }
        }
        Source::Pr { events, .. } if events.is_empty() || has_twins(&events) => {
            return wrong("source.events: expected at least one pull request event, each once");
        }
        source @ (Source::Webhook | Source::Pr { .. } | Source::Mail { .. } | Source::Incidents { .. }) => source,
    };
    Ok(Draft {
        name: text("name", &own.name, 80, true)?,
        prompt: text("prompt", &own.prompt, 4_000, true)?,
        source,
        ..own
    })
}

fn has_twins<T: PartialEq>(all: &[T]) -> bool {
    all.iter().enumerate().any(|(at, one)| all[..at].contains(one))
}

/// What may not be saved, whoever asks.
fn refuse_change(tx: &Tx, own: &Draft, before: Option<&Trigger>, seen: Option<u64>, by: Option<&Mochi>) -> Result<()> {
    let owner = tx.get::<Mochi>(own.agent_id)?;
    if by.is_some_and(|by| by.profile.id != own.agent_id) {
        let why = format!("a mochi saves only its own triggers, and {} is not the calling mochi", owner.name());
        return Err(of_field("agentId", &why));
    }
    if let Some(before) = before {
        if before.own.agent_id != own.agent_id {
            refuse!("agentId: a trigger cannot change owner");
        }
        let Some(seen) = seen else {
            return Err(Error::Invalid("expectedRevision: expected the revision read".into()));
        };
        let Trigger { id, revision, config_revision, .. } = before;
        if !(config_revision.unwrap_or(*revision)..=*revision).contains(&seen) {
            let data = json!({ "kind": "trigger", "id": id, "expectedRevision": revision });
            return Err(Error::Because(format!("trigger {id}: expected revision {revision}, received {seen}"), data));
        }
    }
    let was = before.map(|before| &before.own.source);
    if own.source == Source::Webhook && was != Some(&Source::Webhook) {
        if by.is_some() {
            let why = "only the user creates a webhook trigger, in the mochi's settings, as its secret shows once";
            return Err(of_field("source.kind", why));
        }
        if check_link(tx.app, tx.client, "").is_err() {
            refuse!("source.kind: create webhook secrets over HTTPS, Tailscale, a private network or the local app");
        }
    }
    // Its project may have been put away since. It can still be turned off.
    if let Some(project) = own.source.project()
        && (own.enabled || !was.is_some_and(|was| is_same_place(was, &own.source)))
        && !works_in(tx, &owner, project)?
    {
        refuse!("source.projectId: expected an active local project outside drafts");
    }
    if before.is_none() && of(tx, own.agent_id)?.len() >= MOST {
        refuse!("trigger: a mochi may have at most {MOST} triggers");
    }
    Ok(())
}

fn is_same_place(one: &Source, other: &Source) -> bool {
    discriminant(one) == discriminant(other) && one.project() == other.project()
}

fn save(tx: &mut Tx, asked: SaveParams) -> Result<Saved> {
    let own = checked(asked.value)?;
    let by = speaker(tx, asked.thread_id, CHANGES)?;
    let before = asked.id.map(|id| tx.get::<Trigger>(id)).transpose()?;
    refuse_change(tx, &own, before.as_ref(), asked.expected_revision, by.as_ref())?;
    mail::may_save(tx, &own, before.as_ref(), by.is_some())?;
    let was = before.as_ref().map(|before| before.own.source.clone());
    let is_webhook = own.source == Source::Webhook;
    let mut trigger = before.unwrap_or_else(|| Trigger {
        id: TriggerId::new(),
        revision: 0,
        created_at: tx.now,
        updated_at: tx.now,
        own: own.clone(),
        config_revision: None,
        has_secret: false,
        webhook_path: None,
        watch_unavailable: false,
        watch_unavailable_reason: None,
        last_fired_at: None,
        last_outcome: None,
        last_outcome_at: None,
    });
    let (id, had_secret) = (trigger.id, trigger.has_secret);
    // What waits was for what the trigger was.
    waiting::drop_all(tx, &trigger)?;
    if trigger.last_outcome == Some(Outcome::Queued) {
        (trigger.last_outcome, trigger.last_outcome_at) = (Some(Outcome::Skipped), Some(tx.now));
    }
    trigger.revision += 1;
    trigger.updated_at = tx.now;
    trigger.config_revision = Some(trigger.revision);
    trigger.has_secret = is_webhook;
    trigger.webhook_path = is_webhook.then(|| format!("{}{id}", webhook::ROUTE));
    trigger.own = own;
    tx.put(&trigger)?;
    let mut held = Held::of(tx, id)?;
    if !was.as_ref().is_some_and(|was| is_same_place(was, &trigger.own.source)) {
        held.root = files::root(tx, &trigger)?;
    }
    held.put(tx, id)?;
    mail::trigger_changed(tx, &trigger, was.as_ref())?;
    tx.then(files::follow);
    let secret = if is_webhook && !had_secret { Some(new_secret(tx, id)?) } else { None };
    if had_secret && !is_webhook {
        Safe::change(tx.app, |held| held.triggers.remove(&id))?;
    }
    Ok(Saved { trigger, secret })
}

/// 64 letters of 16, which every service that signs what it sends takes.
fn new_secret(tx: &Tx, id: TriggerId) -> Result<String> {
    let secret = token::hash(token::new());
    Safe::change(tx.app, |held| held.triggers.insert(id, secret.clone()))?;
    Ok(secret)
}

pub fn forget(tx: &mut Tx, trigger: &Trigger) -> Result<()> {
    let id = trigger.id;
    waiting::drop_all(tx, trigger)?;
    Held::forget(tx, id)?;
    tx.remove::<Trigger>(id)?;
    mail::trigger_gone(tx, trigger)?;
    tx.mochis_changed();
    tx.then(files::follow);
    // Last: while its secret cannot be erased, the trigger stays, and its person hears of it.
    if trigger.has_secret { Safe::change(tx.app, |held| held.triggers.remove(&id)).map(drop) } else { Ok(()) }
}

/// Another mochi has the trigger now, with its address and its secret.
pub fn give(tx: &mut Tx, trigger: Trigger, agent_id: MochiId, enabled: bool) -> Result<()> {
    let revision = trigger.revision + 1;
    let own = Draft { agent_id, enabled, ..trigger.own };
    tx.put(&Trigger { own, revision, config_revision: Some(revision), updated_at: tx.now, ..trigger })
}

/// What waits for a trigger in its mailbox, which may be nothing any more.
pub fn mail_came(tx: &mut Tx, id: TriggerId, mails: Vec<Mail>, more: usize) -> Result<()> {
    match tx.find::<Trigger>(id)? {
        Some(trigger) if trigger.own.enabled => mail_waits(tx, &trigger, mails, more),
        _ => Ok(()),
    }
}

fn test(tx: &mut Tx, asked: TestParams) -> Result<Tested> {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "_-".contains(letter);
    if !(8..=100).contains(&asked.request_id.len()) || !asked.request_id.chars().all(is_plain) {
        let why = "requestId: expected 8 to 100 letters, numbers, underscores or hyphens";
        return Err(Error::Invalid(why.into()));
    }
    let request = Request::new("trigger-test", &asked.request_id, &json!(asked.trigger_id))?;
    if let Some(made) = request.before(tx)? {
        return Ok(serde_json::from_str(&made)?);
    }
    let trigger = own(tx, asked.trigger_id, asked.thread_id)?;
    if !trigger.own.enabled {
        refuse!("triggerId: enable the trigger before testing it");
    }
    let tested = waiting::try_out(tx, &trigger, &sample(&trigger.own.source, tx.now))?;
    request.remember(tx, serde_json::to_string(&tested)?)?;
    Ok(tested)
}

/// What a test sends.
fn sample(source: &Source, now: Time) -> Event {
    match source {
        Source::Webhook => Event::Webhook { summary: r#"{"test":true}"#.into(), event_name: Some("test".into()) },
        Source::File { .. } => Event::File { paths: vec!["example.txt".into()], more: 0 },
        Source::Pr { events, .. } => {
            let url = "https://example.invalid/owner/project/pull/1".into();
            Event::Pr { first: Pull { events: events.clone(), url }, additional: vec![] }
        }
        Source::Mail { .. } => Event::Mail { mails: vec![mail::sample(now)], more: 0 },
        Source::Incidents { project_id, .. } => {
            let incident = Incident {
                id: 1,
                change: api::incidents::Action::Created,
                status: api::incidents::IncidentStatus::Open,
                priority: api::incidents::Priority::P1,
                critical: true,
            };
            Event::Incidents { project_id: *project_id, incidents: vec![incident], more: 0 }
        }
    }
}

/// One of the Boite before this one.
pub struct Former {
    pub trigger: Trigger,
    /// When it last began a turn, but for a test, and when a webhook last came for it.
    pub fired_at: Option<Time>,
    pub tried_at: Option<Time>,
    /// What opens it.
    pub secret: Option<String>,
}

/// Unless it `goes_on` here, its person turns it on: that Boite may still answer there.
pub fn take_over(tx: &mut Tx, former: Former, goes_on: bool) -> Result<()> {
    let Former { trigger, fired_at, tried_at, secret } = former;
    let id = trigger.id;
    let queued = trigger.last_outcome == Some(Outcome::Queued);
    let last_outcome = if queued { Some(Outcome::Skipped) } else { trigger.last_outcome };
    let has_secret = secret.is_some();
    let mut held = Held::default();
    (held.fired_at, held.tried_at) = (fired_at, tried_at);
    held.root = files::root(tx, &trigger)?;
    held.put(tx, id)?;
    let own = Draft { enabled: trigger.own.enabled && goes_on, ..trigger.own };
    tx.put(&Trigger {
        own,
        has_secret,
        last_outcome,
        watch_unavailable: false,
        watch_unavailable_reason: None,
        ..trigger
    })?;
    if let Some(secret) = secret {
        Safe::change(tx.app, |held| held.triggers.insert(id, secret))?;
    }
    Ok(())
}
