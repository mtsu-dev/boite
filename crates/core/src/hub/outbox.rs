//! What waits for a client: the frames, in the order it has to read them.

use crate::error::Error;
use api::{Bit, Event, PACED_PIECE, PIECE, PIECE_MARK, close, messages::Delta};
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
/// How much of that one frame counts for at most. A long answer is what its client asked for and not what it missed, so
/// one of whatever length says nothing of how it follows. Several that it does not take do.
const HEAVIEST: usize = BEHIND / 4;

/// A value of whatever type, written as JSON: what is around it is compiled once and not for each type.
pub trait Written {
    fn write(&self, to: &mut Vec<u8>);
}

impl<T: Serialize> Written for T {
    fn write(&self, to: &mut Vec<u8>) {
        serde_json::to_writer(to, self).expect("what crosses the wire serialises");
    }
}

/// One message for a client, written once however many receive it.
#[derive(Clone, Debug)]
pub struct Frame {
    bytes: Bytes,
    /// Which request it answers, when a long answer to that one leaves in pieces.
    pieces_of: Option<Box<RawValue>>,
    /// Whether what comes after it may overtake it: it tells nothing that an event changes.
    is_apart: bool,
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

    pub fn answer(id: &RawValue, result: Result<&dyn Written, &Error>) -> Self {
        match result {
            Ok(answer) => Self::new(format_args!(r#"{{"jsonrpc":"2.0","id":{id},"result":"#), answer),
            Err(error) => Self::new(format_args!(r#"{{"jsonrpc":"2.0","id":{id},"error":"#), &error.problem()),
        }
    }

    /// That a piece of a long request is there.
    pub fn taken(bit: &Bit) -> Self {
        Self::written(format_args!("{PIECE_MARK}"), bit, '\n')
    }

    fn new(start: std::fmt::Arguments, value: &dyn Written) -> Self {
        Self::written(start, value, '}')
    }

    fn written(start: std::fmt::Arguments, value: &dyn Written, end: char) -> Self {
        let mut text = Vec::with_capacity(256);
        write!(text, "{start}").expect("memory takes every write");
        value.write(&mut text);
        text.push(end as u8);
        Self { bytes: text.into(), pieces_of: None, is_apart: false, more: None }
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }

    pub fn in_pieces(self, id: &RawValue) -> Self {
        Self { pieces_of: Some(id.to_owned()), ..self }
    }

    pub fn apart(self) -> Self {
        Self { is_apart: true, ..self }
    }

    /// Whether its pieces leave between what else there is to say.
    pub fn gives_way(&self) -> bool {
        self.is_apart && self.pieces_of.is_some() && self.bytes.len() > PIECE
    }

    /// What is sent, in order: all of it, or its pieces.
    pub fn sent(self) -> impl Iterator<Item = Bytes> + Send {
        self.cut(PIECE, "")
    }

    fn cut(self, most: usize, paced: &'static str) -> impl Iterator<Item = Bytes> + Send {
        let Self { bytes: mut rest, pieces_of, .. } = self;
        let total = rest.len();
        let id = pieces_of.filter(|_| total > PIECE);
        iter::from_fn(move || {
            let Some(id) = &id else { return Some(take(&mut rest)).filter(|all| !all.is_empty()) };
            // Each piece is text by itself: no letter is cut in two.
            let goes_on = |at: &usize| rest.get(*at).is_some_and(|byte| byte & 0xC0 == 0x80);
            let end = (0..=rest.len().min(most)).rev().find(|at| !goes_on(at)).filter(|end| *end > 0)?;
            let mut piece =
                format!("{PIECE_MARK}{{\"id\":{id},\"bytes\":{end},\"total\":{total}{paced}}}\n").into_bytes();
            piece.extend_from_slice(&rest.split_to(end));
            Some(piece.into())
        })
    }
}

fn weight(bytes: usize) -> usize {
    bytes.min(HEAVIEST)
}

/// What waits for one client, from both ends: whoever has something for it, and the task that sends it.
pub fn channel() -> (Outbox, Outgoing) {
    let (items, rest) = mpsc::unbounded_channel();
    let waiting = Arc::<AtomicUsize>::default();
    let outgoing = Outgoing {
        items: rest,
        slot: None,
        ready: VecDeque::new(),
        long: VecDeque::new(),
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
        let waiting = self.waiting.fetch_add(weight(frame.bytes.len()), Relaxed);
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
    /// Long answers that nothing hangs on, each with how much of it is left, and that.
    long: VecDeque<(usize, Box<dyn Iterator<Item = Bytes> + Send>)>,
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
                    self.waiting.fetch_sub(weight(frame.bytes.len()), Relaxed);
                    return Some(frame);
                }
                Item::Later(slot) => self.slot = Some(slot),
                Item::End(code, reason) => self.end = (code, reason),
            }
        }
    }

    /// Keeps a long answer for when there is nothing else to say. `is_paced`: its client says when it has a piece.
    pub fn keep(&mut self, frame: Frame, is_paced: bool) {
        let all = frame.bytes.len();
        self.waiting.fetch_add(weight(all), Relaxed);
        self.long.push_back((
            all,
            if is_paced { Box::new(frame.cut(PACED_PIECE, r#","paced":true"#)) } else { Box::new(frame.sent()) },
        ));
    }

    pub fn keeps(&self) -> bool {
        !self.long.is_empty()
    }

    /// The next piece of a long answer. Several take turns.
    pub fn piece(&mut self) -> Option<Bytes> {
        while let Some((left, mut pieces)) = self.long.pop_front() {
            let piece = pieces.next();
            // The line before each piece makes the whole a little longer.
            let rest = piece.as_ref().map_or(0, |piece| left.saturating_sub(piece.len()));
            self.waiting.fetch_sub(weight(left) - weight(rest), Relaxed);
            if piece.is_some() {
                self.long.push_back((rest, pieces));
                return piece;
            }
        }
        None
    }

    pub fn is_behind(&self) -> bool {
        self.waiting.load(Relaxed) >= BEHIND
    }

    /// Whether [`next`](Self::next) has nothing left to give, ever. The rest of a long answer is not waited for.
    pub fn is_closed(&self) -> bool {
        self.is_behind()
            || self.items.is_closed() && self.items.is_empty() && self.slot.is_none() && self.ready.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{BEHIND, Frame, channel};
    use api::{PACED_PIECE, PIECE, PIECE_MARK};
    use serde_json::{Value, json, value::to_raw_value};

    #[test]
    fn a_long_answer_leaves_in_pieces_of_text() {
        let id = to_raw_value(&7).unwrap();
        for (letter, count, pieces) in [("a", 9, 1), ("\u{20ac}", PIECE, 4), ("a", 3 * PIECE, 4)] {
            let whole = Frame::answer(&id, Ok(&letter.repeat(count)));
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

    #[test]
    fn long_answers_take_turns_and_count_for_what_is_left() {
        let (_outbox, mut outgoing) = channel();
        let long = |id: u32, count| {
            let id = to_raw_value(&id).unwrap();
            Frame::answer(&id, Ok(&"a".repeat(count))).in_pieces(&id).apart()
        };
        outgoing.keep(long(1, 2 * PIECE), false);
        outgoing.keep(long(2, PIECE), false);
        let mut order = vec![];
        while let Some(piece) = outgoing.piece() {
            order.push(piece[PIECE_MARK.len_utf8() + 6] - b'0');
        }
        assert_eq!((order, outgoing.keeps(), outgoing.is_behind()), (vec![1, 2, 1, 2, 1], false, false));
        outgoing.keep(long(3, BEHIND), true);
        assert!(!outgoing.is_behind(), "one answer is what its client asked for, whatever its length");
        let piece = outgoing.piece().unwrap();
        let line = format!(r#"{PIECE_MARK}{{"id":3,"bytes":{PACED_PIECE},"total":{},"paced":true}}"#, BEHIND + 36);
        assert_eq!(piece.split(|byte| *byte == b'\n').next(), Some(line.as_bytes()));
        for id in 4..7 {
            assert!(!outgoing.is_behind(), "{} are on their way", id - 3);
            outgoing.keep(long(id, BEHIND / 4), true);
        }
        assert!(outgoing.is_behind(), "nobody takes that many");
    }

    #[tokio::test]
    async fn a_long_answer_that_waits_loses_no_event() {
        let (outbox, mut outgoing) = channel();
        let frame = |count| Frame::answer(&to_raw_value(&1).unwrap(), Ok(&"a".repeat(count)));
        assert!(outbox.push(frame(BEHIND)) && outbox.push(frame(1)), "its client stays");
        assert!(outgoing.next().await.is_some() && outgoing.next().await.is_some(), "it has both");
        while outbox.push(frame(BEHIND / 32)) {}
        assert!(outgoing.next().await.is_none(), "one that takes nothing is let go");
    }
}
