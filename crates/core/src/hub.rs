//! Who is connected and what they hear, and what is known only while the core runs.
//!
//! One lock guards it all, and a change commits under it. That is what keeps a client right: it hears every event
//! that follows an answer, and none that the answer already told.

use crate::{Caller, error::Error};
use api::{
    Audience, Callers, Event, MessageId, PIECE, PIECE_MARK, SessionId, ThreadId, Time, close,
    messages::{Part, SentFrom, Text, Thinking, Tool},
    threads::{Load, Progress},
};
use bytes::Bytes;
use parking_lot::{Mutex, MutexGuard};
use serde::Serialize;
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Write,
    iter,
    mem::take,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};
use tokio::sync::{Notify, mpsc, oneshot, watch};

/// A client that lets this much pile up is not keeping up. It is disconnected, and starts over from an answer.
const BEHIND: usize = 32 << 20;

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
    /// Goes with it, which tells whoever works for it.
    here: watch::Sender<()>,
}

#[derive(Clone, Copy, Debug)]
pub enum To {
    /// Those an event is for, among those who may hear it.
    Audience(Audience, Callers),
    Client(ClientId),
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
        self.clients.retain(|id, client| {
            let hears = match to {
                To::Audience(audience, hearers) => {
                    // What everybody hears is not about the conversation of an agent.
                    let open = audience == Audience::Everyone && !matches!(client.caller, Caller::Agent(_));
                    client.caller.may(hearers) && (open || client.watched.contains(&audience))
                }
                To::Client(one) => one == *id,
            };
            !hears || client.outbox.push(frame.clone())
        });
    }

    /// Keeps the place of an answer that is being written: whatever is sent after this comes after it.
    pub fn reserve(&mut self, client: ClientId) -> Slot {
        let (slot, frame) = oneshot::channel();
        if let Some(client) = self.clients.get(&client) {
            let _ = client.outbox.items.send(Item::Later(frame));
        }
        Slot(slot)
    }

    pub fn join(&mut self, caller: Caller, key: String, is_sealed: bool) -> (ClientId, Outgoing) {
        // An agent has its own conversation open from the start.
        let watched = match caller {
            Caller::Agent(own) => HashSet::from([Audience::Watchers(own)]),
            _ => HashSet::new(),
        };
        let (items, rest) = mpsc::unbounded_channel();
        let waiting = Arc::<AtomicUsize>::default();
        self.joined += 1;
        self.stirred.notify_one();
        let outbox = Outbox { items, waiting: waiting.clone() };
        let here = watch::Sender::new(());
        let client = Client { caller, key, desktop: None, outbox, watched, look: None, origin: None, is_sealed, here };
        self.clients.insert(self.joined, client);
        (self.joined, Outgoing { items: rest, slot: None, waiting, end: (close::ENDING, "Boite is closing.") })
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
    }

    /// Whether a client may still ask for something.
    pub fn knows(&self, client: ClientId) -> bool {
        self.clients.contains_key(&client)
    }

    /// Ends the connections made with a token that is worth nothing any more.
    pub fn dismiss(&mut self, key: &str, code: u16, reason: &'static str) {
        for (_, client) in self.clients.extract_if(|_, client| client.key == key) {
            let _ = client.outbox.items.send(Item::End(code, reason));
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
        }
    }

    /// Whether one client hears of it.
    pub fn watches(&self, client: ClientId, what: Audience) -> bool {
        self.clients.get(&client).is_some_and(|client| client.watched.contains(&what))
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

/// What is known only while the core runs, by conversation.
#[derive(Clone, Debug, Default)]
pub struct Live(HashMap<ThreadId, Arc<Running>>);

/// A conversation at work.
#[derive(Clone, Debug, Default)]
pub struct Running {
    pub progress: Option<Progress>,
    pub load: Option<Load>,
    /// Parts of a message that are ahead of the journal, by place: text that is still being written, the output of a
    /// call that still runs. They are shown over what the journal has.
    pub parts: BTreeMap<(MessageId, usize), Part>,
}

impl Live {
    pub fn get(&self, thread: ThreadId) -> Option<&Running> {
        self.0.get(&thread).map(|running| &**running)
    }

    pub fn threads(&self) -> impl Iterator<Item = ThreadId> {
        self.0.keys().copied()
    }

    pub fn edit(&mut self, thread: ThreadId) -> &mut Running {
        Arc::make_mut(self.0.entry(thread).or_default())
    }

    pub fn clear(&mut self, thread: ThreadId) {
        self.0.remove(&thread);
    }
}

impl Running {
    /// The parts of one message that are ahead of the journal, in order.
    pub fn parts_of(&self, message: MessageId) -> impl Iterator<Item = (usize, &Part)> {
        self.parts.range((message, 0)..=(message, usize::MAX)).map(|((_, index), part)| (*index, part))
    }

    /// Adds to a text that is being written.
    pub fn append(&mut self, message: MessageId, index: usize, more: &str) {
        if let Some(
            Part::Text(Text { text, .. })
            | Part::Thinking(Thinking { text, .. })
            | Part::Tool(Tool { input_text: Some(text), .. }),
        ) = self.parts.get_mut(&(message, index))
        {
            text.push_str(more);
        }
    }
}

/// One message for a client, written once however many receive it.
#[derive(Clone, Debug)]
pub struct Frame {
    bytes: Bytes,
    /// Which request it answers, when a long answer to that one leaves in pieces.
    pieces_of: Option<Box<RawValue>>,
}

impl Frame {
    pub fn event<E: Event>(event: &E) -> Self {
        Self::new(format_args!(r#"{{"jsonrpc":"2.0","method":"{}","params":"#, E::NAME), event)
    }

    pub fn answer(id: &RawValue, result: &Result<impl Serialize, Error>) -> Self {
        match result {
            Ok(answer) => Self::new(format_args!(r#"{{"jsonrpc":"2.0","id":{id},"result":"#), answer),
            Err(error) => {
                if let Error::Internal(error) = error {
                    crate::error::log!(Error, "{error:?}");
                }
                Self::new(format_args!(r#"{{"jsonrpc":"2.0","id":{id},"error":"#), &error.problem())
            }
        }
    }

    fn new(start: std::fmt::Arguments, value: &impl Serialize) -> Self {
        let mut text = Vec::with_capacity(256);
        write!(text, "{start}").expect("memory takes every write");
        serde_json::to_writer(&mut text, value).expect("what crosses the wire serialises");
        text.push(b'}');
        Self { bytes: text.into(), pieces_of: None }
    }

    pub fn in_pieces(self, id: &RawValue) -> Self {
        Self { pieces_of: Some(id.to_owned()), ..self }
    }

    /// What is sent, in order: all of it, or its pieces.
    pub fn sent(self) -> impl Iterator<Item = Bytes> {
        let Self { bytes: mut rest, pieces_of } = self;
        let total = rest.len();
        let id = pieces_of.filter(|_| total > PIECE);
        iter::from_fn(move || {
            let Some(id) = &id else { return Some(take(&mut rest)).filter(|all| !all.is_empty()) };
            // Each piece is text by itself: no letter is cut in two.
            let goes_on = |at: &usize| rest.get(*at).is_some_and(|byte| byte & 0xC0 == 0x80);
            let end = (0..=rest.len().min(PIECE)).rev().find(|at| !goes_on(at)).filter(|end| *end > 0)?;
            let mut piece = format!("{PIECE_MARK}{{\"id\":{id},\"bytes\":{end},\"total\":{total}}}\n").into_bytes();
            piece.extend_from_slice(&rest.split_to(end));
            Some(piece.into())
        })
    }
}

struct Outbox {
    items: mpsc::UnboundedSender<Item>,
    waiting: Arc<AtomicUsize>,
}

enum Item {
    Now(Frame),
    Later(oneshot::Receiver<Frame>),
    /// Nothing comes after this one, which says why.
    End(u16, &'static str),
}

impl Outbox {
    /// `false` once the client is gone or too far behind.
    fn push(&self, frame: Frame) -> bool {
        let waiting = self.waiting.fetch_add(frame.bytes.len(), Relaxed);
        waiting < BEHIND && self.items.send(Item::Now(frame)).is_ok()
    }
}

/// The place of an answer among the frames of a client.
pub struct Slot(oneshot::Sender<Frame>);

impl Slot {
    pub fn fill(self, frame: Frame) {
        // The client may have left in the meantime.
        let _ = self.0.send(frame);
    }
}

/// The frames of one client, for the task that sends them.
pub struct Outgoing {
    items: mpsc::UnboundedReceiver<Item>,
    /// An answer that everything after it waits for.
    slot: Option<oneshot::Receiver<Frame>>,
    waiting: Arc<AtomicUsize>,
    /// What the client is told when there is nothing left.
    pub end: (u16, &'static str),
}

impl Outgoing {
    /// The next frame, or `None` when there will be no other. Giving up on it loses nothing.
    pub async fn next(&mut self) -> Option<Frame> {
        loop {
            if self.is_behind() {
                return None;
            }
            if let Some(slot) = &mut self.slot {
                let frame = slot.await;
                self.slot = None;
                if let Ok(frame) = frame {
                    return Some(frame);
                }
            }
            match self.items.recv().await? {
                Item::Now(frame) => {
                    self.waiting.fetch_sub(frame.bytes.len(), Relaxed);
                    return Some(frame);
                }
                Item::Later(slot) => self.slot = Some(slot),
                Item::End(code, reason) => self.end = (code, reason),
            }
        }
    }

    pub fn is_behind(&self) -> bool {
        self.waiting.load(Relaxed) >= BEHIND
    }

    /// Whether [`next`](Self::next) has nothing left to give, ever.
    pub fn is_closed(&self) -> bool {
        self.is_behind() || self.items.is_closed() && self.items.is_empty() && self.slot.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::Frame;
    use api::{PIECE, PIECE_MARK};
    use serde_json::{Value, json, value::to_raw_value};

    #[test]
    fn a_long_answer_leaves_in_pieces_of_text() {
        let id = to_raw_value(&7).unwrap();
        for (letter, count, pieces) in [("a", 9, 1), ("\u{20ac}", PIECE, 4), ("a", 3 * PIECE, 4)] {
            let whole = Frame::answer(&id, &Ok(letter.repeat(count)));
            let sent = whole.clone().in_pieces(&id).sent().map(|piece| String::from_utf8(piece.into()).unwrap());
            let sent = sent.collect::<Vec<_>>();
            let whole = whole.sent().map(|all| String::from_utf8(all.into()).unwrap()).collect::<Vec<_>>();
            assert_eq!((whole.len(), sent.len()), (1, pieces));
            if pieces == 1 {
                assert_eq!(sent, whole);
                continue;
            }
            let texts = sent.iter().map(|piece| {
                let (head, text) = piece.strip_prefix(PIECE_MARK).unwrap().split_once('\n').unwrap();
                let head = serde_json::from_str::<Value>(head).unwrap();
                assert_eq!(head, json!({ "id": 7, "bytes": text.len(), "total": whole[0].len() }));
                text
            });
            assert_eq!(texts.collect::<String>(), whole[0]);
        }
    }
}
