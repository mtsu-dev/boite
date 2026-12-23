//! The side of the machine whose agent asks.

use super::{LONG, Names, Relay, is_ours, join, settle};
use crate::{
    App,
    contacts::{
        answers::check_name,
        find,
        machines::{Filed, Said, ask, check_home, home_id, others},
        notice,
        requests::{self, Kept, MOST, all, edit, keep, say},
        route::{Aim, Asked},
    },
    error::{Error, Result, refuse},
    group::{self, Member, ask as machines},
    store::{Db, Tx},
    timers::{self, Timer},
    words,
};
use api::{
    contacts::{AskParams, Direction, Near, Outcome, Relation, Request, Stage, Taken, Target, Want},
    letters::End,
    talk::{Contact, LONGEST},
    threads::Thread,
};

/// An agent here asks through the home. It reads who has it then, if the home says so at once.
pub async fn leave(app: &'static App, home: &Member, asked: AskParams, git_remote: Option<String>) -> Result<Request> {
    let id = app.write(|tx| {
        let from = requests::asker(tx, app, asked.thread_id)?;
        let text = words::text("text", &asked.text, LONGEST, true)?;
        let given = |field: Option<String>| field.filter(|field| !field.trim().is_empty());
        let contact = given(asked.contact).map(|name| words::text("contact", &name, 100, true)).transpose()?;
        let target = given(asked.target).map(|target| target.trim().to_string());
        let named = target.as_ref().map(|target| {
            let end = target.rsplit_once('/').filter(|(name, _)| !name.is_empty());
            end.and_then(|(_, id)| id.parse::<End>().ok())
                .ok_or_else(|| Error::Invalid("target: expected <contact>/<thread-id>".into()))
        });
        let named = named.transpose()?.map(|thread_id| Target { thread_id, title: None });
        let mut requests = all(tx)?;
        if requests.iter().filter(|one| one.relay.pending_host.is_some()).count() >= MOST {
            refuse!("at most {MOST} requests may wait for the group's Mochis host; wait for an answer");
        }
        let want = asked.want.unwrap_or(if named.is_some() { Want::Talk } else { Want::Thread });
        let new = requests::new(tx, Direction::Out, None, from, text);
        let shown = Request { want: Some(want), target: named, stage: Some(Stage::Host), git_remote, ..new };
        let relay = Relay { pending_host: Some(Names { contact, target }), ..Relay::default() };
        let id = shown.id.clone();
        requests.push(Kept { pending_send: false, relay, ..Kept::new(shown) });
        keep(tx, requests)?;
        limit(tx)?;
        Ok(id)
    })?;
    let request = |view: &Db| {
        let request = all(view)?.into_iter().find(|one| one.shown.id == id);
        request.ok_or_else(|| Error::Refused(format!("{id} is gone")))
    };
    let asked = app.read(|view| request(view))?;
    if !matches!(offer(app, home, asked).await, Ok(true)) {
        app.write(|tx| group::call(tx, &home.card.core_id))?;
    }
    app.read(|view| request(view)?.view(view))
}

/// What nobody hears is over one day.
pub fn limit(tx: &mut Tx) -> Result<()> {
    timers::set_first(tx, &Timer::Relays, tx.now + LONG)
}

/// Gives the home one that an agent here asked. Whether it is settled who has it.
pub async fn offer(app: &'static App, home: &Member, asked: Kept) -> Result<bool> {
    let Kept { shown: Request { id, from, text, want, git_remote, .. }, relay, .. } = asked;
    let Names { contact, target } = relay.pending_host.unwrap_or_default();
    let (action, from, text) = ("host-ask".into(), Some(from), Some(text));
    let (id_there, target) = (Some(id.clone()), target.map(Aim::Named));
    let route = Asked { action, id: id_there, from, text, contact, target, want, git_remote, ..Asked::default() };
    let filed: Filed = match ask::<machines::Route>(app, home, &route).await? {
        Said::So(filed) => serde_json::from_str(filed.get())?,
        Said::No(why) => return app.write(|tx| end(tx, &id, &why)).map(|()| true),
        Said::Nothing => return Ok(false),
    };
    if filed.retry || filed.id.as_ref() != Some(&id) {
        return Ok(false);
    }
    app.write(|tx| {
        edit(tx, &id, |request| {
            if request.relay.pending_host.take().is_none() {
                return;
            }
            request.relay.through_host = true;
            request.shown.core_id = filed.core_id.unwrap_or_default();
            request.shown.contact = filed.contact.unwrap_or_default();
            request.shown.stage = filed.stage.filter(|stage| matches!(stage, Stage::Bot | Stage::Owner));
        })
    })?;
    Ok(true)
}

/// One ends here, by the word of this owner's machines alone, and whoever asked hears why.
pub fn end(tx: &mut Tx, id: &str, why: &str) -> Result<()> {
    let (now, mut is_over) = (tx.now, false);
    let request = edit(tx, id, |request| {
        if request.shown.status != Outcome::Pending {
            return;
        }
        is_over = true;
        (request.shown.status, request.shown.decided_at) = (Outcome::Refused, Some(now));
        (request.shown.reason, request.shown.stage) = (Some(words::start(why, 500)), None);
        (request.own_end, request.relay.pending_host, request.relay.pending_holder) = (true, None, false);
    })?;
    match request.filter(|_| is_over) {
        Some(request) => notice::not_sent(tx, &request),
        None => Ok(()),
    }
}

/// The home has news of what an agent here asked: whom its Operator asks.
pub fn forwarded(tx: &mut Tx, from: &Member, id: &str, contact: &str) -> Result<()> {
    check_home(tx, from)?;
    let contact = words::text("hand.contact", contact, 100, true)?;
    let own = tx.app;
    edit(tx, id, |request| {
        if is_ours(own, &request.shown) && request.shown.status == Outcome::Pending {
            (request.shown.contact, request.shown.stage) = (contact, None);
        }
    })
    .map(drop)
}

/// What another machine says beside the request that is over.
pub struct Ended {
    /// What it calls the contact.
    pub name: String,
    pub threads: Vec<Contact>,
    pub own_end: bool,
}

impl Ended {
    /// Refuses an end that is none. Gives the name of the contact.
    pub fn check(&self, request: &Request) -> Result<String> {
        if !matches!(request.status, Outcome::Accepted | Outcome::Refused) {
            return Err(Error::Invalid("hand.request.status: expected accepted or refused".into()));
        }
        words::text("hand.name", &self.name, 100, true)
    }

    /// Whether the machines of this owner ended it by themselves.
    pub fn is_own(&self, request: &Request) -> bool {
        self.own_end && request.status == Outcome::Refused && request.decided_by.is_none()
    }
}

/// What became of it.
pub fn answered(tx: &mut Tx, request: Request, said: &Ended) -> Result<()> {
    let asker = request.from.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten();
    if request.from.core_id != tx.app.keys.id || asker.is_none() {
        return Err(Error::Invalid("hand.request: expected a request of a thread here".into()));
    }
    check_name("hand.request.id", &request.id)?;
    let (contact, own_end) = (said.check(&request)?, said.is_own(&request));
    let mut requests = all(tx)?;
    let is_it = |one: &Kept| one.shown.direction == Direction::Out && one.shown.id == request.id;
    // It is said again until this machine is heard.
    if requests.iter().any(|one| is_it(one) && one.shown.status != Outcome::Pending) {
        return Ok(());
    }
    requests.retain(|one| !is_it(one));
    let relay = Relay { through_host: true, ..Relay::default() };
    // Told as the contact calls the conversation here.
    let from = &request.from.thread_id;
    let relation = request.relation.map(|one| Relation { local: Near { thread_id: from.clone(), ..one.local }, ..one });
    let shown = Request { direction: Direction::Out, contact, stage: None, relation, ..request };
    let answered = Kept { pending_send: false, own_end, relay, ..Kept::new(shown) };
    requests.push(answered.clone());
    keep(tx, requests)?;
    answered.shown.relation.iter().try_for_each(|relation| join(tx, relation))?;
    notice::tell_asker(tx, &answered, &said.threads)
}

/// The machine that was the home gives one back, for it puts its Operator away.
pub fn taken_back(tx: &mut Tx, from: &Member, id: &str) -> Result<()> {
    let (home, member) = (home_id(tx)?, &from.card);
    if home.as_ref().is_none_or(|home| *home == tx.app.keys.id || *home == member.core_id) {
        let still = if home.as_ref() == Some(&member.core_id) { "still" } else { "not" };
        refuse!("contact.hand: {} is {still} the group's Mochis machine here; the ask stays there", member.name);
    }
    let own = tx.app;
    let mut is_back = false;
    edit(tx, id, |request| {
        let shown = &mut request.shown;
        let is_open = is_ours(own, shown) && shown.status == Outcome::Pending && shown.core_id.is_empty();
        if is_open && request.relay.pending_host.is_none() {
            (shown.stage, shown.contact) = (Some(Stage::Host), String::new());
            request.relay = Relay { pending_host: Some(Names::default()), ..Relay::default() };
            is_back = true;
        }
    })?;
    if is_back { settle(tx) } else { Ok(()) }
}

/// Takes one back that went to another machine of the group, or that waits for it. All of them hear it when it went to
/// the home, for that may be another one by now.
pub fn cancel(tx: &mut Tx, before: &Kept) -> Result<Option<Taken>> {
    let (request, relay, is_relayed) = (&before.shown, &before.relay, before.relay.is_relayed());
    let is_sent = !is_relayed && request.stage != Some(Stage::Bot) && relay.holder.is_none();
    let known = if is_sent { find(tx, &request.core_id)? } else { None };
    if !is_ours(tx.app, request) || is_sent && known.is_none() {
        let id = &request.id;
        refuse!({ "field": "id" }, "id: {id} is sent by another machine of this group; cancel it there");
    }
    let there = relay.holder.as_ref().or(relay.asked_by.as_ref());
    let cancel_to = if is_relayed { others(tx, tx.app)? } else { there.cloned().into_iter().collect() };
    if !is_relayed && cancel_to.is_empty() {
        return Ok(None);
    }
    let (now, tell) = (tx.now, cancel_to.clone());
    edit(tx, &request.id, |request| {
        (request.shown.status, request.shown.decided_at) = (Outcome::Cancelled, Some(now));
        request.shown.stage = None;
        (request.pending_send, request.pending_cancel) = (false, known.is_some());
        let Relay { holder, asked_by, .. } = std::mem::take(&mut request.relay);
        request.relay = Relay { through_host: is_relayed, holder, asked_by, cancel_to, ..Relay::default() };
    })?;
    if let Some(known) = known {
        say(tx, &known)?;
    }
    limit(tx)?;
    tell.iter().try_for_each(|other| group::call(tx, other))?;
    Ok(Some(Taken { cancelled: true }))
}
