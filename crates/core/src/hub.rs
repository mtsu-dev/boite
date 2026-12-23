//! Who is connected and what they hear, and what is known only while the core runs.
//!
//! One lock guards it all, and a change commits under it. That is what keeps a client right: it hears every event
//! that follows an answer, and none that the answer already told.

mod live;
mod outbox;

pub use live::{Live, Running};
pub use outbox::{Frame, Outgoing, Slot};

use crate::Caller;
use api::{Audience, Callers, Event, SessionId, ThreadId, Time, messages::SentFrom};
use outbox::Outbox;
use parking_lot::{Mutex, MutexGuard};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tokio::sync::{Notify, watch};

pub type ClientId = u64;

#[derive(Default)]
pub struct Hub(Mutex<State>);

impl Hub {
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock()
    }
}

#[derive(Default)]
pub struct State {
    live: Arc<Live>,
    clients: HashMap<ClientId, Client>,
    joined: ClientId,
    /// Rung when a client joins and when something live changes, for whoever has work only then.
    pub stirred: Arc<Notify>,
    /// Rung when a client leaves, or closes a conversation: whoever works for those who look at it may be alone.
    pub closed: watch::Sender<()>,
}

struct Client {
    caller: Caller,
    /// The hash of the token it came with. What ends a token ends its connections.
    key: String,
    /// Set for one that says it is a desktop app: whether it runs on this machine.
    desktop: Option<bool>,
    outbox: Outbox,
    watched: HashSet<Audience>,
    /// The conversation a person has before their eyes there, and until when that is believed.
    look: Option<(ThreadId, Time)>,
    /// The app of the person who writes there, when it is one of Boite's.
    origin: Option<SentFrom>,
    /// Nobody between it and this core can read what it says.
    is_sealed: bool,
    /// The newer events it understands, as its hello names them.
    accepts: Vec<String>,
    /// Goes with it, which tells whoever works for it.
    here: watch::Sender<()>,
}

#[derive(Clone, Copy, Debug)]
pub enum To {
    /// Those an event is for, among those who may hear it.
    Audience(Audience, Callers),
    Client(ClientId),
    /// Everybody who may hear of it, but one who knows already, and only those that do or do not
    /// [accept](api::core::Hello::accepts) this event.
    Others {
        but: Option<ClientId>,
        accepts: Option<(&'static str, bool)>,
        hearers: Callers,
    },
}

impl State {
    pub fn live(&self) -> &Arc<Live> {
        &self.live
    }

    /// Views keep what they saw: only what one of them still holds is copied.
    pub fn live_mut(&mut self) -> &mut Live {
        self.stirred.notify_one();
        Arc::make_mut(&mut self.live)
    }

    pub fn emit<E: Event>(&mut self, event: &E) {
        self.send(To::Audience(event.audience(), E::HEARERS), Frame::event(event));
    }

    pub fn send(&mut self, to: To, frame: Frame) {
        // What everybody hears is not about the conversation of an agent.
        let is_open = |client: &Client| !matches!(client.caller, Caller::Agent(_));
        self.clients.retain(|id, client| {
            let hears = match to {
                To::Audience(audience, hearers) => {
                    let open = audience == Audience::Everyone && is_open(client);
                    client.caller.may(hearers) && (open || client.watched.contains(&audience))
                }
                To::Client(one) => one == *id,
                To::Others { but, accepts, hearers } => {
                    let fits = |(event, does)| client.accepts.iter().any(|name| name == event) == does;
                    but != Some(*id) && is_open(client) && client.caller.may(hearers) && accepts.is_none_or(fits)
                }
            };
            !hears || client.outbox.push(frame.clone())
        });
    }

    /// Keeps the place of an answer that is being written: whatever is sent after this comes after it.
    pub fn reserve(&self, client: ClientId) -> Slot {
        Slot::new(self.clients.get(&client).map(|client| &client.outbox))
    }

    pub fn join(&mut self, caller: Caller, key: String, is_sealed: bool) -> (ClientId, Outgoing) {
        // An agent has its own conversation open from the start.
        let watched = match caller {
            Caller::Agent(own) => HashSet::from([Audience::Watchers(own)]),
            _ => HashSet::new(),
        };
        let (outbox, outgoing) = outbox::channel();
        self.joined += 1;
        self.stirred.notify_one();
        let here = watch::Sender::new(());
        let (desktop, look, origin, accepts) = (None, None, None, vec![]);
        let client = Client { caller, key, desktop, outbox, watched, look, origin, is_sealed, accepts, here };
        self.clients.insert(self.joined, client);
        (self.joined, outgoing)
    }

    pub fn has_clients(&self) -> bool {
        !self.clients.is_empty()
    }

    pub fn is_desktop(&mut self, client: ClientId, near: bool) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.desktop = Some(near);
        }
    }

    pub fn desktop(&self, client: ClientId) -> Option<bool> {
        self.clients.get(&client)?.desktop
    }

    pub fn origin(&mut self, client: ClientId) -> Option<&mut Option<SentFrom>> {
        Some(&mut self.clients.get_mut(&client)?.origin)
    }

    pub fn accepts(&mut self, client: ClientId, events: Vec<String>) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.accepts = events;
        }
    }

    pub fn is_sealed(&self, client: ClientId) -> bool {
        self.clients.get(&client).is_some_and(|client| client.is_sealed)
    }

    /// Comes to an end when a client leaves.
    pub fn departure(&self, client: ClientId) -> impl Future<Output = ()> + use<> {
        let here = self.clients.get(&client).map(|client| client.here.subscribe());
        async move {
            if let Some(mut here) = here {
                while here.changed().await.is_ok() {}
            }
        }
    }

    pub fn leave(&mut self, client: ClientId) {
        self.clients.remove(&client);
        self.closed.send_replace(());
    }

    /// Whether a client may still ask for something.
    pub fn knows(&self, client: ClientId) -> bool {
        self.clients.contains_key(&client)
    }

    /// Ends the connections made with a token that is worth nothing any more.
    pub fn dismiss(&mut self, key: &str, code: u16, reason: &'static str) {
        for (_, client) in self.clients.extract_if(|_, client| client.key == key) {
            client.outbox.end(code, reason);
        }
    }

    /// The core ends: nobody hears anything more.
    pub fn close(&mut self) {
        self.clients.clear();
    }

    pub fn watch(&mut self, client: ClientId, what: Audience) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.watched.insert(what);
        }
    }

    pub fn unwatch(&mut self, client: ClientId, what: Audience) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.watched.remove(&what);
            self.closed.send_replace(());
        }
    }

    /// Whether one client hears of it.
    pub fn watches(&self, client: ClientId, what: Audience) -> bool {
        self.clients.get(&client).is_some_and(|client| client.watched.contains(&what))
    }

    /// The conversations whose agents are here.
    pub fn agents(&self) -> HashSet<ThreadId> {
        let own = |client: &Client| if let Caller::Agent(own) = client.caller { Some(own) } else { None };
        self.clients.values().filter_map(own).collect()
    }

    /// Whether a person may have it before their eyes.
    pub fn is_watched(&self, what: Audience) -> bool {
        let person = |client: &&Client| !matches!(client.caller, Caller::Agent(_));
        self.clients.values().filter(person).any(|client| client.watched.contains(&what))
    }

    /// Whether a device is connected.
    pub fn is_here(&self, device: SessionId) -> bool {
        self.clients.values().any(|client| matches!(client.caller, Caller::Paired(session, _) if session == device))
    }

    /// How many connections the owner has, whatever they are made from.
    pub fn owners(&self) -> usize {
        self.clients.values().filter(|client| client.caller.may(api::OWNER)).count()
    }

    pub fn look(&mut self, client: ClientId, look: Option<(ThreadId, Time)>) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.look = look;
        }
    }

    /// Who has a conversation before their eyes, and until when.
    pub fn looking(&self, thread: ThreadId) -> impl Iterator<Item = (Caller, Time)> {
        let now = Time::now();
        let looks = self.clients.values().filter_map(|client| Some((client.caller, client.look?)));
        looks
            .filter(move |(_, (what, until))| *what == thread && *until > now)
            .map(|(caller, (_, until))| (caller, until))
    }
}
