//! What an agent asks on a machine that has no [Operator](crate::contacts::operator), where another one is the
//! [home](super::home) of the mochis. The request [stays](asks) here and goes to the home, which [files](files) it under
//! the same name for its own Operator, or sends it to the contact at once. What becomes of it comes back the same way.
//!
//! Each side keeps what it has yet to say on the request itself, and says it at the next [visit](crate::group::visit)
//! to the other: a machine that sleeps hears it when it is back. A contact knows nothing of all this. It reads the
//! conversation of the other machine as one of the home, under an [alias].

mod asks;
mod files;

pub use asks::{answered, cancel, forwarded, leave, taken_back};
pub use files::{file, tell_asker, tell_forward, withdrawn};

use super::{Hand, Said, ask, home_id, others};
use crate::{
    App,
    contacts::{
        changed, face, find, operator,
        requests::{self, Kept, all, edit, keep},
    },
    error::{Error, Result},
    group::{self, Member, ask as machines},
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{
    Time,
    contacts::{AskParams, Direction, Outcome, Request, Stage},
    is_false,
    letters::{Correspondent, End},
    none,
    talk::Contact,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long the machines have to hear of each other.
const LONG: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const LOST: &str = "Not delivered: the group's Mochis host stayed unreachable for 7 days";
/// What a core says that does not know yet that a request can be taken back: it hears it once it does.
const TOO_OLD: &str = "hand.action: expected";

/// How a request stands between two machines of the group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Relay {
    /// The home has yet to take it, with who it names.
    #[serde(skip_serializing_if = "none")]
    pub pending_host: Option<Names>,
    /// The home has it.
    #[serde(skip_serializing_if = "is_false")]
    pub through_host: bool,
    /// The machine whose agent asked has yet to hear what became of it.
    #[serde(skip_serializing_if = "is_false")]
    pub pending_member: bool,
    /// The conversations that go with that.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<Contact>,
    /// The machines that have yet to hear that nobody wants it any more.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cancel_to: Vec<String>,
}

/// The contact and the conversation that an agent named. Only the home knows the contact.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Names {
    #[serde(default, skip_serializing_if = "none")]
    contact: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    target: Option<String>,
}

impl Relay {
    pub fn waits(&self) -> bool {
        self.pending_host.is_some() || self.pending_member || !self.cancel_to.is_empty()
    }

    fn is_relayed(&self) -> bool {
        self.pending_host.is_some() || self.through_host
    }
}

/// The machine that the agents of this one ask through: its home, when none has an Operator here.
pub fn home(db: &Db, app: &App) -> Result<Option<Member>> {
    let Some(home) = home_id(db)?.filter(|home| *home != app.keys.id) else { return Ok(None) };
    if operator::living(db)?.is_some() { Ok(None) } else { group::member(db, &home).map(Some) }
}

fn is_ours(app: &App, request: &Request) -> bool {
    request.direction == Direction::Out && request.from.core_id == app.keys.id
}

/// The name that a conversation of another machine of the group goes by here, for the contacts.
pub fn alias(app: &App, from: &Correspondent) -> Result<End> {
    if from.core_id == app.keys.id {
        return Ok(from.thread_id.clone());
    }
    let machine = from.core_id.get(..16).unwrap_or_default();
    format!("{}~{machine}", from.thread_id).parse().map_err(Error::Invalid)
}

/// Who asked, as a contact reads it.
pub fn as_ours(db: &Db, app: &App, from: &Correspondent) -> Result<Correspondent> {
    if from.core_id == app.keys.id {
        return Ok(from.clone());
    }
    let machine = face(db)?.unwrap_or_else(group::own_name);
    Ok(Correspondent { core_id: app.keys.id.clone(), thread_id: alias(app, from)?, machine, ..from.clone() })
}

/// The group changed, or who has an Operator in it: what waits goes where it can.
pub fn settle(tx: &mut Tx) -> Result<()> {
    let (own, home, others) = (&tx.app.keys.id, home_id(tx)?, others(tx, tx.app)?);
    let has_one = operator::living(tx)?.is_some();
    let before = all(tx)?;
    let mut requests = before.clone();
    for request in &mut requests {
        let (shown, relay) = (&mut request.shown, &mut request.relay);
        if relay.pending_member && !others.contains(&shown.from.core_id) {
            (relay.pending_member, relay.threads) = (false, vec![]);
        }
        relay.cancel_to.retain(|id| others.contains(id));
        // The Operator that had it left for its home.
        let is_left = !has_one && home.as_ref().is_some_and(|home| home != own) && shown.stage == Some(Stage::Bot);
        let is_open = shown.status == Outcome::Pending && shown.core_id.is_empty() && !relay.is_relayed();
        if is_left && is_open && is_ours(tx.app, shown) {
            (shown.stage, relay.pending_host) = (Some(Stage::Host), Some(Names::default()));
        }
    }
    if requests != before {
        keep(tx, requests.clone())?;
        changed(tx);
    }
    for request in requests {
        for other in &request.relay.cancel_to {
            group::call(tx, other)?;
        }
        if request.relay.pending_member {
            group::call(tx, &request.shown.from.core_id)?;
        }
        let id = request.shown.id.clone();
        match &home {
            _ if request.relay.pending_host.is_none() => {}
            _ if has_one => file_here(tx, request)?,
            None => asks::end(tx, &id, operator::NONE)?,
            Some(home) if home == own => {}
            Some(home) => {
                asks::limit(tx)?;
                group::call(tx, home)?;
            }
        }
    }
    Ok(())
}

/// An Operator lives here now: this machine has it alone.
fn file_here(tx: &mut Tx, request: Kept) -> Result<()> {
    let mut requests = all(tx)?;
    requests.retain(|one| one.shown.id != request.shown.id);
    keep(tx, requests)?;
    let Request { id, from, text, want, git_remote, .. } = request.shown.clone();
    let Names { contact, target } = request.relay.pending_host.clone().unwrap_or_default();
    let Some(thread_id) = from.thread_id.thread() else { return Ok(()) };
    let asked = AskParams { thread_id, contact, text, target, want };
    if let Err(error) = requests::file(tx, asked, from, git_remote, id.clone()) {
        let mut requests = all(tx)?;
        requests.push(request);
        keep(tx, requests)?;
        asks::end(tx, &id, &error.problem().message)?;
    }
    Ok(())
}

/// What one machine has yet to hear.
fn waiting(db: &Db, app: &App, member: &str) -> Result<Vec<Kept>> {
    let is_home = home(db, app)?.is_some_and(|home| home.card.core_id == member);
    let mut requests = all(db)?;
    requests.retain(|Kept { shown, relay, .. }| {
        is_home && relay.pending_host.is_some()
            || relay.pending_member && shown.from.core_id == member
            || relay.cancel_to.iter().any(|id| id == member)
    });
    Ok(requests)
}

/// Since when the oldest of that waits.
pub fn since(db: &Db, app: &App, member: &str) -> Result<Option<Time>> {
    let waiting = waiting(db, app, member)?;
    Ok(waiting.iter().map(|one| one.shown.decided_at.unwrap_or(one.shown.created_at)).min())
}

pub async fn hand_over(app: &'static App, member: &Member) -> Result<()> {
    let to = &member.card.core_id;
    for request in app.read(|view| waiting(view, app, to))? {
        let id = request.shown.id.clone();
        if request.relay.pending_host.is_some() {
            asks::offer(app, member, request).await?;
        } else if request.relay.pending_member {
            let hand = app.read(|view| answer(view, request))?;
            if !matches!(ask::<machines::ContactHand>(app, member, &hand).await?, Said::Nothing) {
                app.write(|tx| edit(tx, &id, |now| (now.relay.pending_member, now.relay.threads) = (false, vec![])))?;
            }
        } else {
            let said = ask::<machines::ContactHand>(app, member, &Hand::Withdraw { id: id.clone() }).await?;
            let is_old = |why: &str| why.starts_with(TOO_OLD) && !why.contains("withdraw");
            if !matches!(&said, Said::Nothing) && !matches!(&said, Said::No(why) if is_old(why)) {
                app.write(|tx| edit(tx, &id, |now| now.relay.cancel_to.retain(|id| id != to)))?;
            }
        }
    }
    Ok(())
}

fn answer(db: &Db, request: Kept) -> Result<Hand> {
    let known = find(db, &request.shown.core_id)?;
    let name = known.map_or_else(|| request.shown.contact.clone(), |known| known.name.clone());
    let (threads, own_end) = (request.relay.threads.clone(), request.own_end);
    Ok(Hand::Answer { request: Box::new(request.view(db)?), name, threads, own_end })
}

/// What waited for too long is over.
pub fn late(tx: &mut Tx) -> Result<()> {
    let (now, mut next) = (tx.now, None::<Time>);
    for Kept { shown, relay, .. } in all(tx)? {
        if relay.pending_host.is_none() && relay.cancel_to.is_empty() {
            continue;
        }
        let until = shown.decided_at.unwrap_or(shown.created_at) + LONG;
        if now < until {
            next = Some(next.map_or(until, |next| next.min(until)));
        } else if relay.pending_host.is_some() {
            asks::end(tx, &shown.id, LOST)?;
        } else {
            edit(tx, &shown.id, |request| request.relay.cancel_to.clear())?;
        }
    }
    next.map_or(Ok(()), |next| timers::set(tx, &Timer::Relays, next))
}
