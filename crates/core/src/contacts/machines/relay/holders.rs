//! A contact that another machine of the group is linked to, the holder. The home writes nothing to it: the holder asks
//! it, as the conversation that wants to know, and tells the home what became of that.

use super::{
    Relay,
    asks::{Ended, end},
    files::{theirs, withdrawals},
    home_id, join,
};
use crate::{
    App,
    contacts::{
        Known,
        answers::check_name,
        copies::Through,
        find,
        machines::{Filed, Said, ask, is_home},
        mail::checked,
        notice, own_face, reach, repository,
        requests::{self, Kept, all, edit, keep, refuse_full, say},
        route::{Aim, Asked, needed},
        tier,
    },
    error::{Error, Result, refuse},
    group::{self, Member, ask as machines, readers::admission},
    store::{Db, Tx},
    words,
};
use api::{
    Time,
    contacts::{Direction, Outcome, Relation, Request},
    letters::Correspondent,
    talk::LONGEST,
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const HOST_ONLY: &str = "route.held: only the group's Mochis host sends an ask through this machine";
/// How long a holder may take another machine for the home: the list of the group reaches it before that.
const BEHIND: Duration = Duration::from_secs(10 * 60);

/// A holder and its contact, as both were when something was asked. One that went and came back is another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Admission {
    member: String,
    contact: Time,
}

// The side of the home.

/// How what is asked of a contact goes there: by its holder, if it has one.
pub fn by_holder(db: &Db, app: &App, known: &Known) -> Result<Relay> {
    let Some(Through { machine, since, .. }) = &known.through else { return Ok(Relay::default()) };
    let contact = since.unwrap_or(known.added_at);
    let holder_admission = Some(Admission { member: admission(db, app, machine)?, contact });
    Ok(Relay { holder: Some(machine.clone()), pending_holder: true, holder_admission, ..Relay::default() })
}

fn waiting(db: &Db, id: &str) -> Result<Option<Kept>> {
    let is_it = |one: &Kept| one.shown.id == id && one.shown.status == Outcome::Pending && one.relay.holder.is_some();
    Ok(all(db)?.into_iter().find(is_it))
}

/// A contact that came to this machine meanwhile is asked from here. It ignores what it heard already.
fn is_over(tx: &mut Tx, id: &str) -> Result<bool> {
    let Some(request) = waiting(tx, id)? else { return Ok(true) };
    let Some(known) = find(tx, &request.shown.core_id)? else { return Ok(false) };
    edit(tx, id, |request| (request.pending_send, request.relay) = (true, Relay::default()))?;
    say(tx, &known)?;
    Ok(true)
}

/// When the contact came in at its holder, if one can still go there.
pub fn stands(tx: &mut Tx, id: &str) -> Result<Option<Time>> {
    if is_over(tx, id)? {
        return Ok(None);
    }
    let Some(Kept { shown, relay, .. }) = waiting(tx, id)? else { return Ok(None) };
    let (Some(holder), Some(at)) = (relay.holder, relay.holder_admission) else { return Ok(None) };
    let why = match group::member(tx, &holder) {
        Err(_) => format!("Not delivered: the machine that held {} left the group", shown.contact),
        Ok(there) if admission(tx, tx.app, &holder)? != at.member => {
            format!("Not delivered: {} joined the group again since this ask; ask again", there.card.name)
        }
        Ok(_) => return Ok(Some(at.contact)),
    };
    end(tx, id, &why).map(|()| None)
}

/// Gives a holder what it is to ask.
pub async fn offer(app: &'static App, holder: &Member, Kept { shown, .. }: Kept) -> Result<()> {
    let Request { id, from, text, want, target, git_remote, core_id, created_at, forwarded_at, .. } = shown;
    let Some(contact) = app.write(|tx| stands(tx, &id))? else { return Ok(()) };
    let asked_at = forwarded_at.unwrap_or(created_at);
    let asked = Asked {
        action: "held-ask".into(),
        id: Some(id.clone()),
        from: Some(from),
        core_id: Some(core_id),
        admission: Some(contact),
        text: Some(text),
        target: target.map(Aim::Known),
        want,
        git_remote,
        ..Asked::default()
    };
    let said = ask::<machines::Route>(app, holder, &asked).await?;
    app.write(|tx| {
        if is_over(tx, &id)? {
            return Ok(());
        }
        match said {
            Said::Nothing => Ok(()),
            Said::No(why) if why == HOST_ONLY && is_home(tx, tx.app)? && tx.now < asked_at + BEHIND => Ok(()),
            Said::No(why) => end(tx, &id, &why),
            Said::So(said) => {
                if serde_json::from_str::<Filed>(said.get())?.id.as_ref() == Some(&id) {
                    edit(tx, &id, |request| request.relay.pending_holder = false)?;
                }
                Ok(())
            }
        }
    })
}

/// What a contact said to its holder of something that the home had it ask. Whether this was one of those.
pub fn heard_from(tx: &mut Tx, from: &Member, answer: &Request, said: &Ended) -> Result<bool> {
    let holder = Some(&from.card.core_id);
    let is_it = |one: &&Kept| {
        one.shown.id == answer.id && one.shown.direction == Direction::Out && one.relay.holder.as_ref() == holder
    };
    let Some(before) = all(tx)?.iter().find(is_it).map(|one| one.shown.clone()) else { return Ok(false) };
    if before.status != Outcome::Pending {
        return Ok(true);
    }
    if answer.core_id != before.core_id {
        return Err(Error::Invalid("hand.request.coreId: expected the contact the ask went to".into()));
    }
    let (name, now) = (said.check(answer)?, tx.now);
    let is_here = before.from.core_id == tx.app.keys.id;
    let met = |mut one: Relation| {
        let remote = checked(&before.core_id, &name, one.remote)?;
        let (contact, core_id, request_id) = (name.clone(), before.core_id.clone(), before.id.clone());
        if is_here {
            one.local.thread_id = before.from.thread_id.clone();
        }
        Ok::<_, Error>(Relation { remote, contact, core_id, request_id, ..one })
    };
    let relation = answer.relation.clone().map(met).transpose()?;
    let request = edit(tx, &before.id, |request| {
        let shown = &mut request.shown;
        (shown.status, shown.decided_by) = (answer.status, answer.decided_by);
        shown.decided_at = Some(answer.decided_at.unwrap_or(now));
        (shown.reason, shown.project) = (answer.reason.clone(), answer.project.clone());
        shown.relation = relation;
        (request.own_end, request.relay.pending_holder) = (said.is_own(answer), false);
    })?;
    match request.filter(|_| Some(&before.from.core_id) != holder) {
        Some(request) => {
            request.shown.relation.iter().filter(|_| is_here).try_for_each(|relation| join(tx, relation))?;
            notice::tell_asker(tx, &request, &said.threads).map(|()| true)
        }
        // Its own conversation heard it there.
        None => Ok(true),
    }
}

// The side of the holder.

/// The home has this machine ask one of its contacts, once.
pub fn send_for(tx: &mut Tx, host: &Member, asked: Asked) -> Result<Filed> {
    let Asked { id, from, core_id, admission, text, want, target, git_remote, .. } = asked;
    let (id, core_id) = (needed(id, "held.id")?, needed(core_id, "held.coreId")?);
    check_name("route.held.id", &id)?;
    let by = &host.card.core_id;
    if home_id(tx)?.as_ref() != Some(by) {
        refuse!("{HOST_ONLY}");
    }
    let stands = |status| Filed { id: Some(id.clone()), status: Some(status), ..Filed::default() };
    if withdrawals(tx)?.iter().any(|one| one.from == *by && one.id == id) {
        return Ok(stands(Outcome::Cancelled));
    }
    let mut requests = all(tx)?;
    let known = requests.iter().position(|one| one.shown.direction == Direction::Out && one.shown.id == id);
    let known = known.map(|at| requests.remove(at));
    match &known {
        Some(Kept { shown, relay, .. }) if relay.asked_by.as_ref() == Some(by) => return Ok(stands(shown.status)),
        Some(Kept { shown, .. }) if is_own(tx, &shown.from) && shown.status == Outcome::Cancelled => {
            return Ok(stands(Outcome::Cancelled));
        }
        _ => {}
    }
    let Some(contact) = find(tx, &core_id)? else {
        refuse!("route.held.coreId: {} no longer holds that contact", own_face(tx)?)
    };
    if admission != Some(contact.added_at) {
        refuse!("route.held.admission: {} was linked again since this ask; ask again", contact.name);
    }
    let from = asker(tx, needed(from, "held.from")?, known.as_ref(), &contact)?;
    // Nor does it count as one more.
    keep(tx, requests.clone())?;
    refuse_full(tx, &contact)?;
    let text = words::text("route.held.text", &needed(text, "held.text")?, LONGEST, true)?;
    let target = match target {
        Some(Aim::Named(_)) => return Err(Error::Invalid("route.held.target: expected { threadId }".into())),
        Some(Aim::Known(target)) => Some(target),
        None => None,
    };
    let git_remote = git_remote.map(|remote| repository::checked(&remote, "route.held.gitRemote")).transpose()?;
    let new = requests::new(tx, Direction::Out, Some(&contact), from.clone(), text);
    let created_at = known.map_or(new.created_at, |known| known.shown.created_at);
    let shown =
        Request { id: id.clone(), want: Some(needed(want, "held.want")?), target, git_remote, created_at, ..new };
    let relay = Relay { asked_by: Some(by.clone()), ..Relay::default() };
    requests.push(Kept { relay, ..Kept::new(shown) });
    keep(tx, requests)?;
    if let Some(thread) = from.thread_id.thread().filter(|_| is_own(tx, &from)) {
        reach::wrote(tx, thread, &contact.core_id)?;
    }
    say(tx, &contact)?;
    Ok(stands(Outcome::Pending))
}

fn is_own(tx: &Tx, from: &Correspondent) -> bool {
    from.core_id == tx.app.keys.id
}

/// A conversation here that asked through the home, or one of another machine of the group.
fn asker(tx: &Tx, from: Correspondent, known: Option<&Kept>, contact: &Known) -> Result<Correspondent> {
    if is_own(tx, &from) {
        let is_it = |one: &&Kept| {
            let is_open = one.relay.asked_by.is_none() && one.shown.status == Outcome::Pending;
            is_open && one.shown.from.thread_id == from.thread_id
        };
        let (Some(known), Some(thread)) = (known.filter(is_it), from.thread_id.thread()) else {
            refuse!("route.held.from: expected the thread here that asked under this id");
        };
        tier::check_sender(tx, Some(contact), &tx.get::<Thread>(thread)?)?;
        return Ok(known.shown.from.clone());
    }
    if known.is_some() {
        refuse!("route.held.id: already the id of another request");
    }
    let Ok(member) = group::member(tx, &from.core_id) else {
        refuse!("route.held.from: expected a thread of a machine of this group");
    };
    let from = theirs(&member, from)?;
    tier::check_heard(tx, Some(contact), from.agent.as_deref())?;
    Ok(from)
}
