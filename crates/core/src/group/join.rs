//! How a machine comes into the group: one that is in makes an invitation, a text that is good once and for ten minutes,
//! and the other one takes it to the machine that made it.
//!
//! What it takes is sealed with the secret of the invitation, which is never said. So a machine that only knows of an
//! invitation gets nowhere, and one that listened to the answer reads nothing.

use super::{
    Entering,
    ask::{LIMIT, PEER, first, is_sealed, named, read, sealed, send, whole_body},
    card, for_owner, keep, refuse_lost, required, roster, roster as list,
    roster::{Admission, Card, Device, Member, Roster},
    seal::{self, Way},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    keys,
    router::Ctx,
    server::{Body, reply},
    store::Tx,
    token,
};
use anyhow::ensure;
use api::{
    Time,
    group::{Group, Invitation, JoinParams},
    rules::{Items, MachineId, Origin},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use hyper::{Request, Response, StatusCode, body::Incoming};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::HashSet, time::Duration};

pub const ROUTE: &str = "/group/join";
/// What comes before an invitation in a link to this machine.
pub const IN_LINK: &str = "join=";
const NAMED: &str = "x-boite-invite";
const PREFIX: &str = "boite-group:";
/// What is said here passes for nothing that is said elsewhere.
const KIND: &str = "boite-group-join\n";
const GOOD_FOR: Duration = Duration::from_secs(10 * 60);
const LARGEST: usize = 16 << 10;
/// How many times a machine may try with one invitation.
const TRIES: usize = 64;
/// How many of them come in a minute, by all invitations together.
const MOST: u32 = 30;

/// What the text of an invitation says.
#[derive(Serialize, Deserialize)]
struct Invite {
    v: u8,
    /// The group, and its name.
    g: String,
    n: String,
    /// The machine that made it, where it answers, and the key to seal for.
    c: MachineId,
    a: Items<Origin, 8>,
    x: String,
    /// The secret.
    t: String,
}

/// An invitation that this machine made.
pub struct Invited {
    expires_at: Time,
    secret: [u8; 32],
    /// The machine that came in with it. It may ask again, for the first answer can get lost on its way.
    joined: Option<String>,
    seen: HashSet<String>,
}

/// What a machine says when it comes.
#[derive(Serialize, Deserialize)]
struct Plea {
    v: u8,
    group: String,
    nonce: String,
    core: Card,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reply {
    nonce: String,
    public_key: String,
    #[serde(default, skip_serializing_if = "api::none")]
    roster: Option<Roster>,
    #[serde(default, skip_serializing_if = "api::none")]
    error: Option<String>,
}

fn id_of(grant: &str) -> String {
    token::hash(format!("boite-group-invite-id\n{grant}"))
}

fn secret_of(grant: &str) -> [u8; 32] {
    seal::secret(&format!("boite-group-invite-psk\n{grant}"))
}

impl Invite {
    /// The text itself, or a link that ends with it.
    fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.rsplit_once(IN_LINK).map_or(text, |(_, invite)| invite).replace("%3A", ":");
        let invite: Self = serde_json::from_slice(&BASE64.decode(text.strip_prefix(PREFIX)?).ok()?).ok()?;
        (invite.v == 1 && !invite.a.0.is_empty()).then_some(invite)
    }
}

pub fn invite(tx: &mut Tx) -> Result<Invitation> {
    keys::check()?;
    let roster = required(tx)?;
    let (own, grant, expires_at) = (&tx.app.keys, token::new(), tx.now + GOOD_FOR);
    let mut addresses = roster.addresses(&own.id);
    addresses.truncate(8);
    let invite = Invite {
        v: 1,
        g: roster.id,
        n: roster.name,
        c: MachineId(own.id.clone()),
        a: Items(addresses.into_iter().map(Origin).collect()),
        x: own.sealed_public.clone(),
        t: grant.clone(),
    };
    let mut invited = tx.app.group.invited.lock();
    invited.retain(|_, known| known.expires_at > tx.now);
    let secret = secret_of(&grant);
    invited.insert(id_of(&grant), Invited { expires_at, secret, joined: None, seen: HashSet::new() });
    Ok(Invitation { invite: format!("{PREFIX}{}", BASE64.encode(serde_json::to_vec(&invite)?)), expires_at })
}

/// An invitation that nobody used is worth nothing any more.
pub fn withdraw(app: &App, text: &str) {
    let id = Invite::read(text).map(|invite| id_of(&invite.t));
    app.group.invited.lock().retain(|known, invited| Some(known) != id.as_ref() || invited.joined.is_some());
}

/// Goes into the group of an invitation. A group of this machine alone gives way, and its devices come along.
pub async fn enter(Ctx { app, .. }: Ctx, JoinParams { invite: text }: JoinParams) -> Result<Group> {
    keys::check()?;
    let own = &app.keys.id;
    let alone = |mine: Option<Roster>| match mine {
        Some(mine) if mine.members().any(|member| member.card.core_id != *own) => {
            let name = &mine.name;
            refuse!(
                { "says": "group-other", "name": name, "field": "invite" },
                "This machine already belongs to the group {name}. Leave it before joining another."
            )
        }
        mine => Ok(mine),
    };
    // A device that knocks meanwhile is told to come back: soon this machine knows it.
    let _entering = Entering::new(app);
    let before = app.read(|view| {
        let mine = alone(roster(view)?)?;
        if mine.is_none() {
            refuse_lost(view)?;
        }
        Ok(mine)
    })?;
    let Some(invite) = Invite::read(&text) else {
        let expected = "an invitation that starts with boite-group:, or the whole link for a computer";
        return Err(Error::Invalid(format!("invite: expected {expected}")));
    };
    if invite.c.0 == *own {
        // An app says it in its own words, and knows it by the first ones.
        refuse!({ "field": "invite" }, "this invitation was made on this machine; paste it on the machine that joins");
    }
    if let Some(before) = before.as_ref().filter(|before| before.id == invite.g) {
        refuse!(
            { "says": "group-same", "name": before.name, "field": "invite" },
            "This machine already belongs to the group {}.",
            before.name
        );
    }
    app.reach.opened().await;
    let card = app.read(|view| card(view, view.app))?;
    let theirs = match present(app, &invite, card).await {
        Ok(Reply { roster: Some(theirs), error: None, .. }) => theirs,
        Ok(Reply { error, .. }) => {
            refuse!({ "field": "invite" }, "{}", error.unwrap_or_else(|| "The machine gave no group.".into()))
        }
        Err(error) => {
            log!(Info, "group: no answer to the invitation: {error:#}");
            let at = invite.a.0.iter().map(|address| &*address.0).collect::<Vec<_>>().join(", ");
            refuse!(
                { "says": "group-unreached", "at": at, "field": "invite" },
                "No machine accepted the invitation at {at}. It is off or out of reach from here, or the invitation \
                 expired, was used, or is of another machine."
            );
        }
    };
    theirs.check()?;
    if theirs.id != invite.g || theirs.member(own).is_none() || theirs.member(&invite.c.0).is_none() {
        refuse!(
            { "says": "group-mismatch", "field": "invite" },
            "The machine that answered gave another group than that of the invitation."
        );
    }
    app.write(|tx| {
        let now = alone(roster(tx)?)?;
        if now.as_ref().map(|now| &now.id) != before.as_ref().map(|before| &before.id) {
            refuse!(
                { "says": "group-meanwhile", "field": "invite" },
                "This machine entered another group in the meantime."
            );
        }
        let roster = bring(app, theirs, now);
        keep(tx, Some(&roster))?;
        for_owner(tx, &roster)
    })
}

/// The devices of the group that this machine was alone in come into the new one, on its word.
fn bring(app: &App, mut roster: Roster, before: Option<Roster>) -> Roster {
    let rev = roster.next();
    let live = roster.device_keys.keys().filter(|id| roster.device(id).is_some()).count();
    let room = (list::DEVICES.saturating_sub(live)).min(list::DEVICES_EVER.saturating_sub(roster.device_keys.len()));
    let before = before.unwrap_or_else(|| roster.clone());
    let devices = before.device_keys.values().filter(|device| before.device(&device.id).is_some());
    let new: Vec<_> = devices.filter(|device| !roster.device_keys.contains_key(&device.id)).take(room).collect();
    for device in new {
        let admit = Admission::new(&app.keys, &list::admits_device(&roster.id, &device.id, device.role));
        roster.device_keys.insert(device.id.clone(), Device { admit, rev, ..device.clone() });
    }
    roster
}

/// Shows the invitation to the machine that made it, at every address at once: no other can read it or answer.
async fn present(app: &App, invite: &Invite, core: Card) -> anyhow::Result<Reply> {
    let (own, nonce) = (&app.keys.id, token::new());
    let asked = Plea { v: 1, group: invite.g.clone(), nonce, core };
    let text = seal::sign(&app.keys, KIND, &serde_json::to_string(&asked)?);
    let way = Way { from: own.clone(), to: invite.c.0.clone() };
    let sealed = seal::seal(&text, &invite.x, way, Some(&secret_of(&invite.t))).map_err(Error::into_anyhow)?;
    let ((body, answer), nonce) = (&sealed, &asked.nonce);
    let tries = invite.a.0.iter().map(|address| async move {
        let request = Request::post(format!("{}{ROUTE}", address.0)).header(PEER, own);
        let (_, text) = send(request.header(NAMED, id_of(&invite.t)).body(body.clone())?, answer, LIMIT).await?;
        let (_, body) = text.split_once('\n').unwrap_or_default();
        let reply: Reply = serde_json::from_str(body)?;
        ensure!(token::hash(&reply.public_key) == invite.c.0, "another machine answers");
        read(&reply.public_key, KIND, &text)?;
        ensure!(reply.nonce == *nonce, "it answers another question");
        anyhow::Ok(reply)
    });
    first(tries.collect(), Duration::ZERO).await.unwrap_or_else(|| Err(anyhow::anyhow!("it has no address")))
}

/// A machine shows an invitation of this one. `None` for one that proves nothing.
pub async fn welcome(app: &'static App, request: Request<Incoming>) -> Option<Response<Body>> {
    let (head, body) = request.into_parts();
    let (from, invite) = (named(&head.headers, PEER), named(&head.headers, NAMED));
    // Nothing is computed for one that names no invitation.
    let secret = secret(app, invite, from).filter(|_| is_sealed(&head.headers) && list::is_id(from))?;
    let body = whole_body(body, LARGEST).await?;
    let name = seal::name(&body).ok()?;
    let is_known =
        |name: &String| app.group.invited.lock().get(invite).is_none_or(|invited| invited.seen.contains(name));
    if is_known(&name) {
        return None;
    }
    let way = Way { from: from.into(), to: app.keys.id.clone() };
    let (text, answer) = seal::open(&body, &app.keys, way, Some(&secret)).ok()?;
    let asked: Plea = serde_json::from_str(text.split_once('\n')?.1).ok()?;
    asked.core.check().ok()?;
    read(&asked.core.public_key, KIND, &text).ok().filter(|_| asked.core.core_id == from)?;
    {
        let mut invited = app.group.invited.lock();
        let known = invited.get_mut(invite)?;
        known.seen.insert(name);
        if known.seen.len() > TRIES {
            invited.remove(invite);
            return None;
        }
    }
    if app.group.came.lock().spend(MOST).is_some() {
        return Some(reply(StatusCode::TOO_MANY_REQUESTS, &json!({ "error": "too many join requests" })));
    }
    let nonce = asked.nonce.clone();
    let (status, roster, error) = match app.write(|tx| admit(tx, invite, asked)) {
        Ok(roster) => (StatusCode::OK, Some(roster), None),
        Err(error) => (StatusCode::BAD_REQUEST, None, Some(error.problem().message)),
    };
    let reply = Reply { nonce, public_key: app.keys.public.clone(), roster, error };
    Some(sealed(app, status, KIND, &reply, &answer))
}

/// The secret of an invitation that is good for this machine.
fn secret(app: &'static App, invite: &str, from: &str) -> Option<[u8; 32]> {
    let mut invited = app.group.invited.lock();
    invited.retain(|_, known| known.expires_at > Time::now());
    let known = invited.get(invite)?;
    known.joined.as_ref().is_none_or(|joined| joined == from).then_some(known.secret)
}

fn admit(tx: &mut Tx, invite: &str, Plea { group, core, .. }: Plea) -> Result<Roster> {
    let mut roster = required(tx)?;
    if group != roster.id {
        refuse!("The invitation is for another group.");
    }
    let id = core.core_id.clone();
    let (known, is_in) = (roster.cores.get(&id), roster.member(&id).is_some());
    let used = tx.app.group.invited.lock().get(invite).is_none_or(|invited| invited.joined.is_some());
    if used {
        if !is_in {
            refuse!("The invitation was already used, and the machine it let in was removed since. Ask for a new one.");
        }
        return Ok(roster);
    }
    if !is_in && roster.members().count() >= list::MACHINES {
        refuse!("A group holds at most {} machines.", list::MACHINES);
    }
    if known.is_none() && roster.cores.len() >= list::MACHINES_EVER {
        refuse!("This group has listed {} machines over its life and takes no new one.", list::MACHINES_EVER);
    }
    let own = &tx.app.keys;
    let epoch = known.map_or(0, |known| known.epoch) + 1;
    let admit = Admission::new(own, &list::admits_machine(&roster.id, &id, epoch));
    let member = Member { card: core, epoch, admit, rev: roster.next(), removed: false };
    roster.cores.insert(id.clone(), member);
    keep(tx, Some(&roster))?;
    let invite = invite.to_string();
    tx.then(move |app| {
        app.group.invited.lock().entry(invite).and_modify(|invited| invited.joined = Some(id));
    });
    Ok(roster)
}

pub fn unknown() -> Response<Body> {
    reply(StatusCode::FORBIDDEN, &json!({ "error": "unknown or expired invitation" }))
}
