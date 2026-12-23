//! What the agents of the other side did here, and what was refused to them: who, which kind of thing, and why. None of
//! their words is kept, and no name of a file. It is what the owner here reads, and what [a model](super::review) looks
//! at when the owner wants that.

use super::{Kept, actor, get, review, side_of};
use crate::{
    contacts::flags,
    error::{Error, Result, refuse},
    store::{Db, Tx, View},
};
use api::{
    RequestId, ThreadId,
    shared::{Action, Activity, ActivityPage, ActivityParams, Actor, Deed, Ruling, Secret},
    threads::Thread,
};
use serde::de::DeserializeOwned;

/// How many of them a page has.
const PAGE: u32 = 100;
/// What is said of every agent of the other side, whatever it calls itself.
const SOMEBODY: &str = "shared agent";

/// What became of what one of them wanted.
#[derive(Clone, Copy, Debug)]
pub enum What {
    /// It asked for something of the project, and got it.
    Given,
    NotGiven,
    /// What it answered left this machine.
    Published,
    /// What was to leave this machine looks like a secret, by what it says.
    SecretWords(Secret),
    /// The same, by the name of the file.
    SecretFile(Secret),
    /// A file that says by its name that it is of another place.
    WrongPlace,
    /// It called something that does not hold to a closed room.
    WrongTool,
    /// The owner here lent a file, or took it back.
    Lent,
    TakenBack,
}

impl What {
    fn said(self) -> (Ruling, &'static str, Option<Secret>) {
        use Ruling::{Allowed, Denied};
        match self {
            Self::Given => (Allowed, "scoped-request", None),
            Self::NotGiven => (Denied, "request-denied", None),
            Self::Published => (Allowed, "publication", None),
            Self::SecretWords(kind) => (Denied, "secret-content", Some(kind)),
            Self::SecretFile(kind) => (Denied, "secret-file", Some(kind)),
            Self::WrongPlace => (Denied, "path-boundary", Some(Secret::OutsideProject)),
            Self::WrongTool => (Denied, "unsupported-tool", None),
            Self::Lent => (Allowed, "override-created", None),
            Self::TakenBack => (Allowed, "override-revoked", None),
        }
    }
}

/// Keeps what somebody did. What the other side did is looked at, and a secret that it reached for is put before the
/// owner.
pub fn record(tx: &mut Tx, kept: &Kept, who: &Actor, action: Action, what: What, job: Option<&str>) -> Result<()> {
    let mut actor = who.clone();
    if let Actor::Agent { agent, .. } = &mut actor {
        *agent = SOMEBODY.into();
    }
    let (decision, reason, classification) = what.said();
    let deed = Deed {
        id: format!("sae_{}", RequestId::new()),
        shared_project_id: kept.shared.id.clone(),
        actor,
        action,
        decision,
        reason: reason.into(),
        classification,
        job_id: job.map(Into::into),
        at: tx.now,
    };
    let is_theirs = side_of(kept, who.project()) == Some(1 - kept.own);
    let waits = if is_theirs { review::authority(tx, kept)? } else { None };
    let sql = "INSERT INTO shared_deeds (id, shared, data, waits) VALUES (?1, ?2, ?3, ?4)";
    tx.execute(sql, (&deed.id, &kept.shared.id, serde_json::to_string(&deed)?, &waits))?;
    if waits.is_some() {
        review::look(tx, kept);
    }
    if is_theirs && let Some(kind) = classification {
        let (action, kind) = (word(&action)?, word(&kind)?);
        let why = format!("A shared project refused its {action} ({reason}, {kind}).");
        flags::raise(tx, &kept.contact, api::contacts::Danger::Boundary, why)?;
    }
    Ok(())
}

/// How something is written for the other side and the clients.
fn word<T: serde::Serialize>(of: &T) -> Result<String> {
    Ok(serde_json::from_value(serde_json::to_value(of)?)?)
}

/// Rows of JSON, as what they are.
pub fn read<T: DeserializeOwned>(db: &Db, sql: &str, params: impl rusqlite::Params) -> Result<Vec<T>> {
    let rows = db.all(sql, params, |row| row.get::<_, String>(0))?;
    rows.iter().map(|row| serde_json::from_str(row).map_err(Into::into)).collect()
}

/// A page of what happened, for whoever has a conversation of the project here. An association that ended still says it.
pub fn page(view: &View, ActivityParams { scope, after }: ActivityParams) -> Result<ActivityPage> {
    let kept = get(view, &scope.shared_project_id)?;
    if view.caller.is_agent() {
        kept.check_active(view)?;
        actor(view, view.app, true, scope.thread_id, &kept)?;
    } else if !is_of(view, scope.thread_id, &kept)? {
        refuse!("threadId: expected a local thread of this audit project");
    }
    let id = &kept.shared.id;
    let seq =
        |after: &String| view.one::<i64>("SELECT seq FROM shared_deeds WHERE id = ?1 AND shared = ?2", (after, id));
    let after = after.as_ref().map(seq).transpose()?;
    if after == Some(None) {
        return Err(Error::Invalid("after: expected an event cursor of this association".into()));
    }
    let after = after.flatten().unwrap_or_default();
    let sql = "SELECT data FROM shared_deeds WHERE shared = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3";
    let mut events: Vec<Deed> = read(view, sql, (id, after, PAGE + 1))?;
    let is_more = events.len() > PAGE as usize;
    events.truncate(PAGE as usize);
    let next = events.last().filter(|_| is_more).map(|deed| deed.id.clone());
    let sql = "SELECT data FROM shared_verdicts WHERE id IN
        (SELECT verdict FROM shared_deeds WHERE shared = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3) ORDER BY seq";
    Ok(ActivityPage { events, verdicts: read(view, sql, (id, after, PAGE))?, next })
}

fn is_of(db: &Db, thread: ThreadId, kept: &Kept) -> Result<bool> {
    Ok(db.get::<Thread>(thread)?.project_id.is_some_and(|project| project.to_string() == kept.project))
}

pub fn routes(routes: &mut crate::router::Routes) {
    routes.read::<Activity>(page);
}
