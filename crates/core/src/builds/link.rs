//! The two ends of a stream. The machine that asks makes a key and sends it [sealed](crate::group::seal) in a question,
//! whose answer is a ticket. A request to the address that answered becomes the stream then, for whoever has the ticket,
//! and says nothing to anybody without the key.

use super::{
    fleet, lends, shares,
    wire::{Fault, Frame, NO_FLEET, Reader, Sink, Source, Writer, carry, keys},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    group::{
        self, Member,
        ask::{self, LIMIT, OpenBuilds, PEER, named},
        seal,
    },
    keys, policy,
    server::{Body, bearer, reply},
    token, web,
};
use api::policy::Rule;
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use hyper::{
    Request, Response, StatusCode,
    body::Incoming,
    header::{CONNECTION, HeaderMap, ORIGIN, UPGRADE},
    upgrade,
};
use hyper_util::rt::TokioIo;
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, split},
    sync::watch,
    time::timeout,
};

/// Where another machine comes with its ticket.
pub const ROUTE: &str = "/builds/stream";
/// Where a program of this machine asks for the way to another: the name or the id of that one follows.
pub const NEAR: &str = "/builds/link/";
/// What both become.
const PROTOCOL: &str = "boite-builds";
const TICKET: &str = "x-boite-ticket";
/// How long a ticket is good, and how long it is still known, to say why it is not.
const GOOD: Duration = Duration::from_secs(5);
const KNOWN: Duration = Duration::from_secs(60);
/// How many streams may wait for their request at once.
const MOST: usize = 32;

#[derive(Default)]
pub struct Tickets(HashMap<String, Ticket>);

struct Ticket {
    until: Instant,
    from: Member,
    /// Until somebody came with it.
    fresh: Option<[u8; 32]>,
}

/// `builds.open`: the key of the stream, which nobody else knows and no other stream has.
#[derive(Serialize, Deserialize)]
pub struct Open {
    key: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Opened {
    Ticket(String),
    /// There is no fleet to take what it brings.
    NoFleet,
}

pub async fn open(app: &'static App, from: Member, Open { key }: Open) -> Result<Opened> {
    let fresh = BASE64.decode(&key).ok().and_then(|key| <[u8; 32]>::try_from(key).ok());
    let Some(fresh) = fresh else {
        return Err(Error::Invalid("builds.open.key: expected 32 bytes in base64url".into()));
    };
    if !fleet::is_here() {
        return Ok(Opened::NoFleet);
    }
    if !app.read(|view| lends(view))? {
        refuse!("{} does not lend itself to the builds of other machines.", group::own_name());
    }
    let (ticket, now) = (token::new(), Instant::now());
    let mut tickets = app.builds.tickets.lock();
    tickets.0.retain(|_, ticket| ticket.until + KNOWN > now);
    if tickets.0.values().filter(|ticket| ticket.fresh.is_some() && ticket.until > now).count() >= MOST {
        return Err(Error::Unavailable("Too many builds wait to begin there.".into()));
    }
    tickets.0.insert(token::hash(&ticket), Ticket { until: now + GOOD, from, fresh: Some(fresh) });
    Ok(Opened::Ticket(ticket))
}

impl Tickets {
    /// Takes the key that a ticket stands for, or says what is wrong with it.
    fn take(&mut self, ticket: &str, from: &str) -> Result<(Member, [u8; 32]), &'static str> {
        let known = self.0.get_mut(&token::hash(ticket)).filter(|ticket| ticket.from.card.core_id == from);
        let known = known.ok_or("This Boite gave no such ticket.")?;
        if known.until <= Instant::now() {
            return Err("This ticket is too old.");
        }
        Ok((known.from.clone(), known.fresh.take().ok_or("This ticket was used already.")?))
    }
}

/// The answer after which the connection is no HTTP any more.
fn becomes() -> Response<Body> {
    let mut answer = Response::new(Body::default());
    *answer.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    asks_for_it(answer.headers_mut());
    answer
}

fn asks_for_it(headers: &mut HeaderMap) {
    headers.insert(CONNECTION, "Upgrade".parse().expect("a word"));
    headers.insert(UPGRADE, PROTOCOL.parse().expect("a word"));
}

fn refused(status: StatusCode, why: &str) -> Response<Body> {
    reply(status, &json!({ "error": why }))
}

/// Another machine comes with its ticket. `door` changes when the core ends.
pub fn accept(app: &'static App, mut request: Request<Incoming>, door: watch::Receiver<()>) -> Response<Body> {
    let headers = request.headers();
    let (from, ticket) = (named(headers, PEER), named(headers, TICKET));
    if headers.contains_key(ORIGIN) || named(headers, "upgrade") != PROTOCOL {
        return refused(StatusCode::BAD_REQUEST, "This path is for the builds of another machine.");
    }
    let (from, fresh) = match app.builds.tickets.lock().take(ticket, from) {
        Ok(taken) => taken,
        Err(why) => return refused(StatusCode::FORBIDDEN, why),
    };
    let id = &from.card.core_id;
    let Ok((theirs, own)) = keys(&fresh, id, &app.keys.id, ticket) else {
        return refused(StatusCode::INTERNAL_SERVER_ERROR, "This stream has no keys.");
    };
    let stream = upgrade::on(&mut request);
    host::task::spawn(async move {
        let Ok(stream) = stream.await else { return };
        let (from_there, to_there) = split(TokioIo::new(stream));
        let (mut reader, writer) = (Reader::new(from_there, Some(&theirs)), Writer::new(to_there, Some(&own)));
        // Whoever only saw the ticket pass by comes no further than this.
        if !matches!(timeout(LIMIT, reader.next()).await, Ok(Ok(Frame::Ping))) {
            log!("builds: a stream of {} did not begin", from.card.name);
            return;
        }
        let (mut from_there, mut to_there) = (Source::Frames(reader), Sink::Frames(writer));
        let done = async {
            // Before a fleet is started for nothing.
            allowed(app, &from, true).map_err(Fault::away)?;
            let (from_fleet, to_fleet) = split(fleet::join(app).await?);
            let (mut from_fleet, mut to_fleet) = (Source::Bytes(from_fleet), Sink::Bytes(to_fleet));
            let done = both(&mut from_there, &mut to_there, &mut from_fleet, &mut to_fleet);
            within(app, &from, true, door, done).await
        };
        end(done.await, &mut to_there).await;
    });
    becomes()
}

/// A program of the owner, on this machine, wants the way to another one. From here on whatever is wrong is said in the
/// stream, which that program ends with.
pub fn near(
    app: &'static App,
    mut request: Request<Incoming>,
    is_owner: impl Fn(&str) -> bool,
    door: watch::Receiver<()>,
) -> Response<Body> {
    let headers = request.headers();
    if headers.contains_key(ORIGIN) || !bearer(headers).is_some_and(is_owner) {
        return refused(StatusCode::UNAUTHORIZED, "Only the owner's own programs reach another machine this way.");
    }
    if named(headers, "upgrade") != PROTOCOL {
        return refused(StatusCode::BAD_REQUEST, "This path is for boite builds link.");
    }
    let to = percent_decode_str(&request.uri().path()[NEAR.len()..]).decode_utf8_lossy().into_owned();
    let stream = upgrade::on(&mut request);
    host::task::spawn(async move {
        let Ok(stream) = stream.await else { return };
        let (from_here, to_here) = split(TokioIo::new(stream));
        let mut from_here = Source::Frames(Reader::new(from_here, None));
        let mut to_here = Sink::Frames(Writer::new(to_here, None));
        let done = async {
            let (member, mut from_there, mut to_there) = reach(app, &to).await?;
            let done = both(&mut from_here, &mut to_here, &mut from_there, &mut to_there);
            let done = within(app, &member, false, door, done).await;
            if let Err(fault) = &done {
                to_there.fault(fault).await;
            }
            done
        };
        end(done.await, &mut to_here).await;
    });
    becomes()
}

/// Both directions, until each said that it is done.
async fn both(
    from_one: &mut Source<impl AsyncRead + Unpin>,
    to_one: &mut Sink<impl AsyncWrite + Unpin>,
    from_other: &mut Source<impl AsyncRead + Unpin>,
    to_other: &mut Sink<impl AsyncWrite + Unpin>,
) -> Result<(), Fault> {
    tokio::try_join!(carry(from_one, to_other), carry(from_other, to_one)).map(drop)
}

async fn end(done: Result<(), Fault>, to: &mut Sink<impl AsyncWrite + Unpin>) {
    match done {
        Ok(()) => to.close().await,
        Err(fault) => to.fault(&fault).await,
    }
}

/// Goes on with a stream as long as the two machines are in one group and this one takes part: it lends itself if it is
/// the one that builds.
async fn within(
    app: &'static App,
    with: &Member,
    is_lent: bool,
    mut door: watch::Receiver<()>,
    done: impl Future<Output = Result<(), Fault>>,
) -> Result<(), Fault> {
    let mut changed = app.builds.changed.subscribe();
    let over = async {
        loop {
            if let Err(why) = allowed(app, with, is_lent) {
                return Fault::away(why);
            }
            if changed.changed().await.is_err() {
                return Fault::away("Boite ended.");
            }
        }
    };
    tokio::select! {
        biased;
        fault = over => Err(fault),
        _ = door.changed() => {
            // The door that others come through shuts for what is not allowed any more too, and may be heard first.
            allowed(app, with, is_lent).map_err(Fault::away)?;
            Err(Fault::away(format!("Boite ends on {}.", group::own_name())))
        }
        done = done => done,
    }
}

fn allowed(app: &'static App, with: &Member, is_lent: bool) -> Result<(), String> {
    let (id, name, own) = (&with.card.core_id, &with.card.name, group::own_name());
    let now =
        app.read(|view| Ok((group::member(view, id).is_ok(), if is_lent { lends(view)? } else { shares(view)? })));
    match now.map_err(|error| error.problem().message)? {
        (true, true) => Ok(()),
        (false, _) => Err(format!("{name} and {own} are not in one group any more.")),
        _ if is_lent => Err(format!("{own} does not lend itself to the builds of other machines any more.")),
        _ => {
            let may = policy::check(Rule::NetworkGroups).and_then(|()| keys::check());
            may.map_err(|error| error.problem().message)?;
            Err(format!("Builds between machines is off on {own}, so its builds stay there."))
        }
    }
}

type Far = (Member, Source<Box<dyn AsyncRead + Send + Unpin>>, Sink<Box<dyn AsyncWrite + Send + Unpin>>);

/// Opens the stream to the machine of this name or id.
async fn reach(app: &'static App, to: &str) -> Result<Far, Fault> {
    let away = |error: Error| Fault::away(error.problem().message);
    let others = app.read(|view| group::others(view, app)).map_err(away)?;
    let is_it = |member: &&Member| member.card.core_id == to || member.card.name.eq_ignore_ascii_case(to);
    let member = others.iter().find(is_it).cloned();
    let member =
        member.ok_or_else(|| Fault::away(format!("No machine of the group is {to}. boite builds lists them.")))?;
    allowed(app, &member, false).map_err(Fault::away)?;
    let (id, name) = (&member.card.core_id, &member.card.name);
    let fresh = seal::random().map_err(away)?;
    let open = Open { key: BASE64.encode(fresh) };
    let ticket = match ask::ask::<OpenBuilds>(app, &member, &open).await.map_err(away)? {
        Opened::Ticket(ticket) => ticket,
        Opened::NoFleet => return Err(Fault::new(NO_FLEET, format!("{name} has no fleet."))),
    };
    let address = {
        let peers = app.group.peers.lock();
        peers.get(id).filter(|peer| !peer.carried).and_then(|peer| peer.address.clone())
    };
    let address = address.ok_or_else(|| {
        Fault::away(format!(
            "{name} is only reached through the app of its owner, which carries no builds: the two machines need a network in common."
        ))
    })?;
    let broken = |error: anyhow::Error| Fault::away(format!("{name} does not answer: {error:#}"));
    let mut request = Request::get(format!("{address}{ROUTE}")).header(PEER, &app.keys.id).header(TICKET, &ticket);
    request.headers_mut().into_iter().for_each(asks_for_it);
    let request = request.body(vec![]).map_err(|error| broken(error.into()))?;
    let stream = web::become_stream(request, LIMIT).await.map_err(broken)?;
    let (own, theirs) = keys(&fresh, &app.keys.id, id, &ticket).map_err(broken)?;
    let (from, to) = split(stream);
    let (from, to): (Box<dyn AsyncRead + Send + Unpin>, Box<dyn AsyncWrite + Send + Unpin>) =
        (Box::new(from), Box::new(to));
    let (reader, mut writer) = (Reader::new(from, Some(&theirs)), Writer::new(to, Some(&own)));
    writer.ping().await.map_err(|error| broken(error.into()))?;
    Ok((member, Source::Frames(reader), Sink::Frames(writer)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::talk::Peer;

    #[test]
    fn a_ticket_is_good_once_for_whoever_asked_and_not_for_long() {
        let (core_id, name, url) = ("a".into(), "A".into(), "http://127.0.0.1:1".into());
        let peer = Peer { core_id, name, url, public_key: String::new(), read_threads: None, via_client: None };
        let member = Member::linked(peer);
        let mut tickets = Tickets::default();
        let now = Instant::now();
        for (ticket, until) in [("new", now + GOOD), ("late", now)] {
            tickets.0.insert(token::hash(ticket), Ticket { until, from: member.clone(), fresh: Some([1; 32]) });
        }
        let mut take = |ticket: &str, from: &str| tickets.take(ticket, from).map(|(_, key)| key);
        assert_eq!(take("new", "b"), Err("This Boite gave no such ticket."));
        assert_eq!(take("new", "a"), Ok([1; 32]));
        assert_eq!(take("new", "a"), Err("This ticket was used already."));
        assert_eq!(take("late", "a"), Err("This ticket is too old."));
        assert_eq!(take("other", "a"), Err("This Boite gave no such ticket."));
    }
}
