//! Who is connected and what they hear, and what is known only while the core runs.
//!
//! One lock guards it all, and a change commits under it. That is what keeps a client right: it hears every event
//! that follows an answer, and none that the answer already told.

mod live;
mod outbox;
mod pace;
mod stream;

pub use live::{Live, Running};
pub use outbox::{Frame, Outgoing, Slot, Written};
pub use pace::Pace;
pub use stream::{Changed, Ear, Look, Piece};

use crate::Caller;
use api::{
    Audience, Callers, DEVICE, Event, SessionId, ThreadId, Time, core::Overheard, messages::SentFrom,
    plugins::permissions::Permissions,
};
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
    /// The devices that are taken to another machine, as often as each is.
    passing: Vec<SessionId>,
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
    pub ear: Ear,
    /// The conversation a person has before their eyes there, and until when that is believed.
    look: Option<(ThreadId, Time)>,
    /// The conversations with something written there and not sent. None where it cannot say which.
    unsent: Option<Vec<String>>,
    /// The app of the person who writes there, when it is one of Boite's.
    origin: Option<SentFrom>,
    /// Who between it and this core can read what it says.
    overheard: Overheard,
    /// The newer events it understands, as its hello names them.
    accepts: Vec<String>,
    /// It hears of every conversation and opens none: that is what plugins were always told.
    is_plugin: bool,
    /// It names itself a plugin, whoever it speaks for.
    says_plugin: bool,
    /// Goes with it, which tells whoever works for it.
    here: watch::Sender<()>,
}

#[derive(Clone, Copy, Debug)]
pub enum To {
    /// Those an event is for, among those who may hear it.
    Audience(Audience, Callers, &'static str),
    Client(ClientId),
    /// Everybody who may hear of it, but one who knows already, and only those that do or do not
    /// [accept](api::core::Hello::accepts) this event.
    Others {
        audience: Audience,
        but: Option<ClientId>,
        accepts: Option<(&'static str, bool)>,
        hearers: Callers,
        event: &'static str,
    },
    /// The programs of a plugin.
    Plugin(&'static str),
}

impl To {
    pub fn hearers<E: Event>(event: &E) -> Self {
        Self::Audience(event.audience(), E::HEARERS, E::NAME)
    }
}

impl Client {
    /// Whether it hears of an event that is for `audience`, among those who may.
    fn hears(&self, live: &Live, event: &str, audience: Audience, hearers: Callers) -> bool {
        let about = match audience {
            Audience::About(thread) | Audience::Watchers(thread) | Audience::Family(thread, _) => Some(thread),
            Audience::Everyone | Audience::Members(_) | Audience::Terminal(_) => None,
        };
        if about.is_some_and(|thread| live.hides(thread, self.caller)) {
            return false;
        }
        // What everybody hears is not about the conversation of an agent.
        let open = matches!(audience, Audience::Everyone | Audience::About(_) | Audience::Members(_))
            && !matches!(self.caller, Caller::Agent(_));
        let watches = |audience| self.watched.contains(&audience);
        let is_open = match audience {
            Audience::Family(child, parent) => [child, parent].map(Audience::Watchers).into_iter().any(watches),
            _ => watches(audience),
        };
        (open || self.is_plugin || is_open)
            && match self.caller {
                Caller::Plugin(plugin) => plugin.granted.meets(Permissions::hearing(event)),
                caller => caller.may(hearers),
            }
    }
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
        self.send(To::hearers(event), Frame::event(event));
    }

    pub fn send(&mut self, to: To, frame: Frame) {
        self.clients.retain(|id, client| {
            let hears = match to {
                To::Audience(audience, hearers, event) => client.hears(&self.live, event, audience, hearers),
                To::Client(one) => one == *id,
                To::Others { audience, but, accepts, hearers, event } => {
                    let fits = |(newer, does)| client.accepts.iter().any(|name| name == newer) == does;
                    but != Some(*id) && client.hears(&self.live, event, audience, hearers) && accepts.is_none_or(fits)
                }
                To::Plugin(one) => matches!(client.caller, Caller::Plugin(plugin) if plugin.id == one),
            };
            !hears || client.outbox.push(frame.clone())
        });
    }

    /// Tells each device of an event without the conversations [hidden](Live::hidden) from it, and all others the whole.
    pub fn emit_without<E: Event>(&mut self, event: &E, without: impl Fn(&E, &[ThreadId]) -> E) {
        let (live, whole) = (self.live.clone(), Frame::event(event));
        self.clients.retain(|_, client| {
            if !client.hears(&live, E::NAME, event.audience(), E::HEARERS) {
                return true;
            }
            let hidden = live.hidden(client.caller);
            let frame = if hidden.is_empty() { whole.clone() } else { Frame::event(&without(event, &hidden)) };
            client.outbox.push(frame)
        });
    }

    /// Tells of a message that is being written, each client in its own way.
    pub fn stream(&mut self, piece: &Piece) {
        let mut told: Vec<(Look, Frame)> = vec![];
        self.clients.retain(|_, client| {
            if !client.hears(&self.live, piece.event(), Audience::Watchers(piece.thread()), DEVICE) {
                return true;
            }
            let Some(look) = client.ear.look(piece) else { return true };
            let known = told.iter().find(|(known, _)| *known == look).map(|(_, frame)| frame.clone());
            let frame = known.unwrap_or_else(|| {
                let frame = piece.frame(look);
                told.push((look, frame.clone()));
                frame
            });
            !client.ear.is_news(piece, look, &frame) || client.outbox.push(frame)
        });
    }

    pub fn ear(&mut self, client: ClientId) -> Option<&mut Ear> {
        Some(&mut self.clients.get_mut(&client)?.ear)
    }

    /// Keeps the place of an answer that is being written: whatever is sent after this comes after it.
    pub fn reserve(&self, client: ClientId) -> Slot {
        Slot::new(self.clients.get(&client).map(|client| &client.outbox))
    }

    pub fn join(&mut self, caller: Caller, key: String, overheard: Overheard) -> (ClientId, Outgoing) {
        // An agent has its own conversation open from the start.
        let watched = match caller {
            Caller::Agent(own) => HashSet::from([Audience::Watchers(own)]),
            _ => HashSet::new(),
        };
        let (outbox, outgoing) = outbox::channel();
        self.joined += 1;
        self.stirred.notify_one();
        let here = watch::Sender::new(());
        let is_plugin = matches!(caller, Caller::Plugin(_));
        let (desktop, look, unsent, origin, ear) = (None, None, Some(vec![]), None, Ear::default());
        let accepts = vec![];
        let client = Client {
            caller,
            key,
            desktop,
            outbox,
            watched,
            ear,
            look,
            unsent,
            origin,
            overheard,
            accepts,
            is_plugin,
            says_plugin: false,
            here,
        };
        self.clients.insert(self.joined, client);
        (self.joined, outgoing)
    }

    /// A program that says it is a plugin. With the token of the owner, it is told what plugins are.
    pub fn is_plugin(&mut self, client: ClientId) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.says_plugin = true;
            client.is_plugin |= client.caller == Caller::Owner;
        }
    }

    /// Whether a plugin speaks there, with a token of its own, that of the owner or that of a device.
    pub fn is_of_plugin(&self, client: ClientId) -> bool {
        self.clients.get(&client).is_some_and(|client| client.is_plugin || client.says_plugin)
    }

    /// Whoever asks there.
    pub fn caller(&self, client: ClientId) -> Option<Caller> {
        Some(self.clients.get(&client)?.caller)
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

    pub fn overheard(&self, client: ClientId) -> Overheard {
        self.clients.get(&client).map_or(Overheard::Anywhere, |client| client.overheard)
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

    /// The last thing a client hears: why its connection ends.
    pub fn end(&self, client: ClientId, code: u16, reason: &'static str) {
        if let Some(client) = self.clients.get(&client) {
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
            if let Audience::Watchers(thread) = what {
                client.ear.forget(thread);
            }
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
        let person = |client: &&Client| !client.is_plugin && !matches!(client.caller, Caller::Agent(_));
        self.clients.values().filter(person).any(|client| client.watched.contains(&what))
    }

    /// A client is taken to another machine through this one, or not any more.
    pub fn passes(&mut self, caller: Caller, is_on: bool) {
        let Caller::Paired(device, _) = caller else { return };
        if is_on {
            self.passing.push(device);
        } else if let Some(at) = self.passing.iter().position(|it| *it == device) {
            self.passing.swap_remove(at);
        }
    }

    /// Whether a device is connected, here or through this machine to another one.
    pub fn is_here(&self, device: SessionId) -> bool {
        self.passing.contains(&device)
            || self
                .clients
                .values()
                .any(|client| matches!(client.caller, Caller::Paired(session, _) if session == device))
    }

    /// How many connections the owner has, whatever they are made from. A plugin of theirs has no window.
    pub fn owners(&self) -> usize {
        self.clients.values().filter(|client| client.caller.may(api::OWNER) && !client.is_plugin).count()
    }

    pub fn look(&mut self, client: ClientId, look: Option<(ThreadId, Time)>) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.look = look;
        }
    }

    pub fn writes(&mut self, client: ClientId, unsent: Option<Vec<String>>) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.unsent = unsent;
        }
    }

    /// Whether somebody may have written something in a conversation that they did not send.
    pub fn is_written_in(&self, thread: ThreadId) -> bool {
        let thread = thread.to_string();
        self.clients.values().any(|client| client.unsent.as_ref().is_none_or(|unsent| unsent.contains(&thread)))
    }

    /// Until when somebody is at a computer of the owner with a conversation before their eyes, whichever that is. A
    /// phone may say that it is a desktop app too, but it comes in as a guest.
    pub fn at_computer(&self) -> Option<Time> {
        let computers = self.clients.values().filter(|it| it.desktop.is_some() && it.caller.may(api::OWNER));
        computers.filter_map(|client| Some(client.look?.1)).max()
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
