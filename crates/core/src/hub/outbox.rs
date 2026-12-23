//! What waits for a client: the frames, in the order it has to read them.

use crate::error::Error;
use api::{Event, PIECE, PIECE_MARK, close, messages::Delta};
use bytes::Bytes;
use serde::Serialize;
use serde_json::value::RawValue;
use std::{
    collections::VecDeque,
    io::Write,
    iter,
    mem::take,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};
use tokio::sync::{mpsc, oneshot};

/// A client that lets this much pile up is not keeping up. It is disconnected, and starts over from an answer.
const BEHIND: usize = 32 << 20;

/// One message for a client, written once however many receive it.
#[derive(Clone, Debug)]
pub struct Frame {
    bytes: Bytes,
    /// Which request it answers, when a long answer to that one leaves in pieces.
    pieces_of: Option<Box<RawValue>>,
    /// What it says of a text that grows.
    pub more: Option<Arc<Delta>>,
}

impl Frame {
    /// More of a text.
    pub fn more(delta: &Delta) -> Self {
        Self { more: Some(Arc::new(delta.clone())), ..Self::event(delta) }
    }

    pub fn event<E: Event>(event: &E) -> Self {
        Self::new(format_args!(r#"{{"jsonrpc":"2.0","method":"{}","params":"#, E::NAME), event)
    }

    pub fn answer(id: &RawValue, result: &Result<impl Serialize, Error>) -> Self {
        match result {
            Ok(answer) => Self::new(format_args!(r#"{{"jsonrpc":"2.0","id":{id},"result":"#), answer),
            Err(error) => Self::new(format_args!(r#"{{"jsonrpc":"2.0","id":{id},"error":"#), &error.problem()),
        }
    }

    fn new(start: std::fmt::Arguments, value: &impl Serialize) -> Self {
        let mut text = Vec::with_capacity(256);
        write!(text, "{start}").expect("memory takes every write");
        serde_json::to_writer(&mut text, value).expect("what crosses the wire serialises");
        text.push(b'}');
        Self { bytes: text.into(), pieces_of: None, more: None }
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }

    pub fn in_pieces(self, id: &RawValue) -> Self {
        Self { pieces_of: Some(id.to_owned()), ..self }
    }

    /// What is sent, in order: all of it, or its pieces.
    pub fn sent(self) -> impl Iterator<Item = Bytes> {
        let Self { bytes: mut rest, pieces_of, .. } = self;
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

/// What waits for one client, from both ends: whoever has something for it, and the task that sends it.
pub fn channel() -> (Outbox, Outgoing) {
    let (items, rest) = mpsc::unbounded_channel();
    let waiting = Arc::<AtomicUsize>::default();
    let outgoing = Outgoing {
        items: rest,
        slot: None,
        ready: VecDeque::new(),
        waiting: waiting.clone(),
        end: (close::ENDING, "Boite is closing."),
    };
    (Outbox { items, waiting }, outgoing)
}

pub struct Outbox {
    items: mpsc::UnboundedSender<Item>,
    waiting: Arc<AtomicUsize>,
}

enum Item {
    Now(Frame),
    Later(oneshot::Receiver<Vec<Frame>>),
    /// Nothing comes after this one, which says why.
    End(u16, &'static str),
}

impl Outbox {
    /// `false` once the client is gone or too far behind.
    pub fn push(&self, frame: Frame) -> bool {
        let waiting = self.waiting.fetch_add(frame.bytes.len(), Relaxed);
        waiting < BEHIND && self.items.send(Item::Now(frame)).is_ok()
    }

    pub fn end(&self, code: u16, reason: &'static str) {
        let _ = self.items.send(Item::End(code, reason));
    }
}

/// The place of an answer among the frames of a client.
pub struct Slot(oneshot::Sender<Vec<Frame>>);

impl Slot {
    /// A place that leads nowhere if the client has left.
    pub fn new(outbox: Option<&Outbox>) -> Self {
        let (slot, frame) = oneshot::channel();
        if let Some(outbox) = outbox {
            let _ = outbox.items.send(Item::Later(frame));
        }
        Self(slot)
    }

    pub fn fill(self, frame: Frame) {
        self.fill_all(vec![frame]);
    }

    pub fn fill_all(self, frames: Vec<Frame>) {
        // The client may have left in the meantime.
        let _ = self.0.send(frames);
    }
}

/// The frames of one client, for the task that sends them.
pub struct Outgoing {
    items: mpsc::UnboundedReceiver<Item>,
    /// An answer that everything after it waits for.
    slot: Option<oneshot::Receiver<Vec<Frame>>>,
    /// What came in it and did not leave yet.
    ready: VecDeque<Frame>,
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
                let frames = slot.await;
                self.slot = None;
                self.ready.extend(frames.into_iter().flatten());
            }
            if let Some(frame) = self.ready.pop_front() {
                return Some(frame);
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
        self.is_behind()
            || self.items.is_closed() && self.items.is_empty() && self.slot.is_none() && self.ready.is_empty()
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
