//! How somebody comes in: they show the invitation to the machine that made it and leave their card, and get that of
//! the machine. Both are signed and sealed, so an address that leads elsewhere learns nothing and can say nothing.

use super::{Card, Known, MOST, add, ask, card, change, check, find, get, invite, is_on, link, list, shown};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    group::{
        self,
        ask::{PEER, answered, closed, is_sealed, named, read, whole_body},
        seal::{self, SEALED, SIGNATURE, Way},
    },
    router::Ctx,
    server::{Body, text},
    store::Tx,
    token, web,
};
use api::{
    Time,
    contacts::{Contact, JoinParams, Role},
};
use hyper::{
    Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::CONTENT_TYPE,
};
use invite::Invite;
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const ROUTE: &str = "/contacts/join";
/// What is said here passes for nothing that is said elsewhere.
const SHOWS: &str = "boite-contact-join\n";
const ANSWERS: &str = "boite-contact-joined\n";
const LARGEST: usize = 16 << 10;
const LIMIT: Duration = Duration::from_secs(10);
const SPENT: &str = "token: this invitation was already used, cancelled or expired; ask for a new one";
const KNOWN: &str = "link: already a contact; remove it first to link again";

#[derive(Serialize, Deserialize)]
struct Plea {
    nonce: String,
    at: Time,
    token: String,
    card: Card,
}

#[derive(Default, Serialize, Deserialize)]
struct Reply {
    nonce: String,
    #[serde(default, skip_serializing_if = "api::none")]
    card: Option<Card>,
    #[serde(default, skip_serializing_if = "api::none")]
    error: Option<String>,
    /// The time there, for one whose clock is off. The invitation is still good then.
    #[serde(default, skip_serializing_if = "api::none")]
    now: Option<Time>,
}

/// The place among the contacts of one that this machine is going to.
struct Slot {
    app: &'static App,
    id: String,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.app.contacts.joining.lock().remove(&self.id);
    }
}

/// Goes to the machine that made an invitation.
pub async fn enter(Ctx { app, .. }: Ctx, JoinParams { link }: JoinParams) -> Result<Contact> {
    let invite = app.read(|view| {
        check(view)?;
        invite::read(&link, Time::now())
    })?;
    let _slot = slot(app, &invite.card.core_id)?;
    invite::check_name(&invite.url, "link.url").await?;
    let (id, name) = (&invite.card.core_id, &invite.card.machine);
    let mut reply = show(app, &invite).await?;
    // Its clock is not that of this machine: it said its time, signed, and is asked again by that. The date is looked
    // at before the invitation, which is still good.
    if let Some(now) = reply.now.filter(|_| reply.error.is_some()) {
        let apart = apart(now.0 - Time::now().0);
        if ask::learn(app, id, now) {
            log!("contacts: the clock of {name} and that of this machine are {apart} apart");
            reply = show(app, &invite).await?;
        }
        if reply.now.is_some() && reply.error.is_some() {
            refuse!(
                "{name} refused the join: {name}'s clock and this machine's are {apart} apart; turn automatic time on \
                 on both machines, then join again"
            );
        }
    }
    if let Some(error) = reply.error {
        refuse!("{name} refused the join: {}", crate::words::start(&error, 500));
    }
    let same = |card: &Card| card.core_id == *id && card.sealed == invite.card.sealed;
    if !reply.card.is_some_and(|card| same(&card) && invite::checked(card, "card").is_ok()) {
        return Err(Error::Unavailable(format!("{name} answered with keys other than its invitation's")));
    }
    let known = app.write(|tx| match find(tx, id)? {
        Some(known) if known.role == Role::Guest => refuse!("{KNOWN}"),
        // It came to this machine meanwhile.
        Some(_) => pair(tx, id, Some(invite.url.clone()), false, false),
        None => add(tx, invite.card.clone(), Role::Guest, Some(invite.url.clone()), false),
    })?;
    app.read(|view| shown(app, view, &known))
}

fn slot(app: &'static App, id: &str) -> Result<Slot> {
    app.read(|view| {
        if app.keys.id == id {
            refuse!("link: this invitation is this core's own");
        }
        if find(view, id)?.is_some_and(|known| known.role == Role::Guest) {
            refuse!("{KNOWN}");
        }
        if group::roster(view)?.is_some_and(|roster| roster.member(id).is_some()) {
            refuse!("link: that core is already one of your machines");
        }
        let mut joining = app.contacts.joining.lock();
        if joining.contains(id) {
            refuse!("link: this core is already joining that contact");
        }
        if list(view)?.len() + joining.len() >= MOST {
            refuse!("at most {MOST} contacts; remove one first");
        }
        joining.insert(id.into());
        Ok(Slot { app, id: id.into() })
    })
}

/// Shows the invitation, and gives what the machine that made it answers. Another one cannot.
async fn show(app: &'static App, invite: &Invite) -> Result<Reply> {
    let (own, name, url) = (&app.keys.id, &invite.card.machine, &invite.url);
    let at = Time(Time::now().0 + ask::ahead(app, &invite.card.core_id));
    let card = app.read(|view| {
        check(view)?;
        card(view, app)
    })?;
    let plea = Plea { nonce: token::new(), at, token: invite.token.clone(), card };
    let text = seal::sign(&app.keys, SHOWS, &serde_json::to_string(&plea)?);
    let way = Way { from: own.clone(), to: invite.card.core_id.clone() };
    let (body, answer) = seal::seal(&text, &invite.card.sealed, way, None)?;
    let request = Request::post(format!("{url}{ROUTE}"))
        .header(CONTENT_TYPE, "application/json")
        .header(PEER, own)
        .header(SIGNATURE, SEALED)
        .body(body)?;
    let (head, body) = web::member(request, LIMIT, LARGEST)
        .await
        .map_err(|error| {
            log!(Info, "contacts: no answer to the invitation of {name}: {error:#}");
            away(invite)
        })?
        .into_parts();
    if named(&head.headers, SIGNATURE) != SEALED {
        let said = crate::words::start(&String::from_utf8_lossy(&body), 200);
        refuse!("{name} refused the join ({}: {said})", head.status.as_u16());
    }
    let theirs = &invite.card.public_key;
    let opened = answer.open(&body).ok();
    let reply = opened.and_then(|text| serde_json::from_str::<Reply>(read(theirs, ANSWERS, &text).ok()?).ok());
    let Some(reply) = reply else {
        return Err(Error::Unavailable(format!("{name} answered the join with something it did not sign")));
    };
    if reply.nonce != plea.nonce {
        return Err(Error::Unavailable(format!("{name} answered another join")));
    }
    Ok(reply)
}

/// The invitation is still good: nobody saw it.
fn away(invite: &Invite) -> Error {
    let at = format!("{} at {}", invite.card.machine, invite.url);
    Error::Unavailable(if invite.url.starts_with("https:") {
        format!(
            "could not reach {at}: its Boite or its Tailscale Funnel is off; ask the inviter to check, then join again"
        )
    } else {
        format!(
            "could not reach {at}: accept its Tailscale share, or ask for an invitation for another network, then \
             join again"
        )
    })
}

/// How far two clocks are apart, as a person says it.
fn apart(gap: i64) -> String {
    let seconds = (gap.abs() + 500) / 1000;
    match seconds {
        0..120 => format!("{seconds} seconds"),
        120..7200 => format!("{} minutes", (seconds + 30) / 60),
        7200..172_800 => format!("{} hours", (seconds + 1800) / 3600),
        _ => format!("{} days", (seconds + 43_200) / 86_400),
    }
}

/// Somebody comes with an invitation of this machine. Whoever proves nothing is refused in plain words.
pub async fn welcome(app: &'static App, request: Request<Incoming>) -> Response<Body> {
    let (head, body) = request.into_parts();
    let guest = named(&head.headers, PEER).to_string();
    let forbidden = |why: &'static str| text(StatusCode::FORBIDDEN, why);
    if head.headers.contains_key("origin") || !app.read(|view| Ok(is_on(view))).unwrap_or_default() {
        return forbidden("forbidden");
    }
    if !invite::is_token(&guest) {
        return forbidden("x-boite-peer: expected a core id");
    }
    if !is_sealed(&head.headers) {
        return text(StatusCode::BAD_REQUEST, "contacts exchange sealed requests only");
    }
    let body = whole_body(body, LARGEST).await.unwrap_or_else(Bytes::new);
    let way = Way { from: guest.clone(), to: app.keys.id.clone() };
    let opened = seal::open(&body, &app.keys, way, None).ok();
    let opened = opened.and_then(|(text, answer)| {
        let plea = serde_json::from_str::<Plea>(text.split_once('\n')?.1).ok()?;
        Some((text, answer, plea))
    });
    let Some((text, answer, plea)) = opened else { return forbidden("invalid join request") };
    let nonce = plea.nonce.clone();
    // Whatever comes of it, an invitation that was shown is spent: what is refused is written too.
    let admitted = app.write(|tx| Ok(admit(tx, &guest, plea, &text))).flatten();
    let (status, reply) = match admitted {
        Ok(card) => (StatusCode::OK, Reply { card: Some(card), ..Reply::default() }),
        Err(error) => {
            let problem = error.problem();
            let now = problem.data.and_then(|data| data["clock"].as_i64()).map(Time);
            let error = if let Error::Internal(error) = error {
                log!("contacts: a join could not be processed: {error:?}");
                "the join could not be processed".into()
            } else {
                problem.message
            };
            (StatusCode::FORBIDDEN, Reply { error: Some(error), now, ..Reply::default() })
        }
    };
    answered(status, closed(app, ANSWERS, &Reply { nonce, ..reply }, &answer))
}

fn admit(tx: &mut Tx, guest: &str, plea: Plea, signed: &str) -> Result<Card> {
    check(tx)?;
    let theirs = invite::checked(plea.card, "card")?;
    if theirs.core_id != guest {
        return Err(Error::Invalid("card.coreId: expected the core named by x-boite-peer".into()));
    }
    // First of all: one who has none leaves no trace here.
    let hash = token::hash(&plea.token);
    if !invite::open(tx, tx.now)?.contains_key(&hash) {
        refuse!("{SPENT}");
    }
    if read(&theirs.public_key, SHOWS, signed).is_err() {
        return Err(Error::Invalid("signature: expected the card's key to sign the join".into()));
    }
    ask::fresh(tx.app, guest, &plea.nonce, plea.at)?;
    let Some(open) = invite::spend(tx, &hash)? else { refuse!("{SPENT}") };
    if theirs.core_id == tx.app.keys.id {
        refuse!("card: this is the inviting core itself");
    }
    match find(tx, guest)? {
        Some(known) if known.role == Role::Host => refuse!("card: already a contact of this core"),
        // This machine took an invitation of theirs meanwhile.
        Some(known) => drop(pair(tx, guest, known.url.clone(), known.lan, open.lan)?),
        None => {
            if group::roster(tx)?.is_some_and(|roster| roster.member(guest).is_some()) {
                refuse!("card: that core is already one of this owner's machines");
            }
            // Those that this machine is going to have their place already.
            let going = tx.app.contacts.joining.lock().iter().filter(|id| *id != guest).count();
            if list(tx)?.len() + going >= MOST {
                refuse!("this core has {MOST} contacts already");
            }
            add(tx, theirs, Role::Host, None, open.lan)?;
        }
    }
    card(tx, tx.app)
}

/// Each side took an invitation of the other: one link is enough, and the machine whose name comes first is called.
/// Each keeps the network of the invitation that is used from then on.
fn pair(tx: &mut Tx, id: &str, url: Option<String>, is_lan: bool, is_lan_here: bool) -> Result<Known> {
    let before = get(tx, id)?.role;
    let is_called = *tx.app.keys.id < *id;
    let known = change(tx, id, |known| {
        known.announced = None;
        if is_called {
            (known.role, known.url, known.lan) = (Role::Host, None, is_lan_here);
        } else {
            (known.role, known.lan) = (Role::Guest, is_lan);
            known.url = url.or(known.url.take());
        }
        Ok(())
    })?;
    if known.role != before {
        let id = id.to_string();
        tx.then(move |app| link::call_again(app, &id));
    }
    Ok(known)
}

#[cfg(test)]
mod tests {
    #[test]
    fn two_clocks_are_apart_by_what_a_person_would_say() {
        let said = [(-61_000, "61 seconds"), (240_000, "4 minutes"), (7_200_000, "2 hours"), (259_200_000, "3 days")];
        for (gap, words) in said {
            assert_eq!(super::apart(gap), words);
        }
    }
}
