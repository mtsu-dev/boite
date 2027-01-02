//! Long requests and long answers go in pieces: whatever else is said gets through between two of them. Who sends knows
//! from the other side when it has a piece, so that few of them wait in line on the way, and a click behind them.

use api::{Bit, LARGEST, PIECE_MARK};
use bytes::Bytes;
use std::{
    collections::{HashMap, VecDeque},
    future,
    time::Duration,
};
use tokio::{sync::watch, time::Instant};

/// How many requests may wait for their last piece: a client sends no more at a time.
const AT_ONCE: usize = 2;
/// How much of them.
const MOST: usize = AT_ONCE * LARGEST;
/// What a client is told that sends more.
pub const LIMIT: &str = "No more than 2 long requests may come at a time, and no more than 32 MB of them.";

#[derive(Default)]
pub struct Pieces(HashMap<String, Vec<u8>>);

/// What a message of a client turns out to be.
pub enum Came {
    Whole(Bytes),
    /// A piece of the request with this id, and the request itself if it was the last one.
    Piece(Bit, Option<Bytes>),
    /// That it has a piece of an answer.
    Heard,
    TooMuch,
}

impl Pieces {
    pub fn take(&mut self, said: Bytes) -> Came {
        // The text of a piece may end its line as well: what it is, the line before it says.
        let Some((bit, start)) = head(&said) else {
            let is_heard = said.starts_with(&[PIECE_MARK as u8]) && said.ends_with(b"\n");
            return if is_heard { Came::Heard } else { Came::Whole(said) };
        };
        let id = bit.id.get();
        let is_one_more = self.0.len() == AT_ONCE && !self.0.contains_key(id);
        if is_one_more || self.0.values().map(Vec::len).sum::<usize>() + said.len() > MOST {
            return Came::TooMuch;
        }
        let text = self.0.entry(id.into()).or_default();
        text.extend_from_slice(&said[start..]);
        let whole = if bit.more { None } else { self.0.remove(id).map(Bytes::from) };
        Came::Piece(bit, whole)
    }
}

/// The line before a piece, and where its text begins.
fn head(said: &[u8]) -> Option<(Bit, usize)> {
    let line = said.strip_prefix(PIECE_MARK.to_string().as_bytes())?;
    let end = line.iter().position(|byte| *byte == b'\n')?;
    Some((serde_json::from_slice(&line[..end]).ok()?, said.len() - line.len() + end + 1))
}

/// One piece travels while the client says that it has the other: with fewer the road would be empty in between.
const FEWEST: usize = 2;
/// How much longer than the quickest a piece may take. Beyond it they only wait in line.
const IN_LINE: Duration = Duration::from_millis(100);

/// The pieces that are on their way to a client that says when it has one: as many as the road takes.
pub struct Road {
    heard: watch::Receiver<usize>,
    /// How many of them are told of here, and when each of the others left.
    came: usize,
    left: VecDeque<Instant>,
    most: usize,
    quickest: Duration,
    slowed: Instant,
}

impl Road {
    /// `heard` counts the pieces that the client has.
    pub fn new(heard: watch::Receiver<usize>) -> Self {
        let left = VecDeque::new();
        Self { heard, came: 0, left, most: FEWEST, quickest: Duration::MAX, slowed: Instant::now() }
    }

    pub fn has_room(&self) -> bool {
        self.left.len() < self.most
    }

    pub fn takes(&mut self, now: Instant) {
        self.left.push_back(now);
    }

    /// Until the client has another piece.
    pub async fn news(&mut self) {
        if self.heard.changed().await.is_err() {
            return future::pending().await;
        }
        let all = *self.heard.borrow_and_update();
        self.learn(all - self.came, Instant::now());
        self.came = all;
    }

    fn learn(&mut self, arrived: usize, now: Instant) {
        for left in self.left.drain(..arrived.min(self.left.len())) {
            let took = now - left;
            self.quickest = self.quickest.min(took);
            if took < self.quickest + IN_LINE {
                self.most += 1;
            } else if took > self.quickest + 2 * IN_LINE && left > self.slowed {
                // Those that left before the last change say nothing of it. As few as there can be and still slow: the
                // road itself is.
                if self.most == FEWEST {
                    self.quickest = took;
                }
                self.most = FEWEST.max(self.most / 2);
                self.slowed = now;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Came, FEWEST, MOST, Pieces, Road};
    use std::{collections::VecDeque, time::Duration};
    use tokio::{sync::watch, time::Instant};

    fn say(pieces: &mut Pieces, head: &str, text: &str) -> Option<String> {
        match pieces.take(format!("\u{1e}{head}\n{text}").into()) {
            Came::Piece(_, whole) => whole.map(|whole| String::from_utf8(whole.into()).unwrap()),
            Came::Whole(_) | Came::Heard => panic!("not taken for a piece"),
            Came::TooMuch => Some("too much".into()),
        }
    }

    #[test]
    fn two_requests_come_at_once() {
        let mut pieces = Pieces::default();
        assert_eq!(say(&mut pieces, r#"{"id":7,"more":true}"#, "a photo, "), None);
        assert_eq!(say(&mut pieces, r#"{"id":8,"more":true}"#, "a long "), None);
        assert_eq!(say(&mut pieces, r#"{"id":8,"more":false}"#, "text"), Some("a long text".into()));
        assert!(matches!(pieces.take("{}".into()), Came::Whole(_)));
        assert_eq!(say(&mut pieces, r#"{"id":7,"more":false}"#, "whole"), Some("a photo, whole".into()));
        assert!(pieces.0.is_empty());
        for (text, whole) in [("{}\n", "{}\n"), ("", "")] {
            assert_eq!(
                say(&mut pieces, r#"{"id":9,"more":false}"#, text).as_deref(),
                Some(whole),
                "its last line ends"
            );
        }
        let heard = "\u{1e}{\"id\":7,\"bytes\":3,\"total\":9,\"paced\":true}\n";
        assert!(matches!(pieces.take(heard.into()), Came::Heard));
    }

    #[test]
    fn what_never_ends_does_not_fill_the_memory() {
        let begin = |ids: [u32; 5], text: &str| {
            let mut pieces = Pieces::default();
            let said = ids.map(|id| say(&mut pieces, &format!(r#"{{"id":{id},"more":true}}"#), text));
            said.map(|said| said.is_some())
        };
        assert_eq!(begin([0, 1, 0, 1, 0], &"a".repeat(MOST / 4 - 99)), [false, false, false, false, true]);
        assert_eq!(begin([0, 1, 0, 1, 2], "a"), [false, false, false, false, true]);
    }

    #[test]
    fn a_road_is_kept_full_and_no_more() {
        const COUNT: u32 = 300;
        for (each, trip, line) in [(130, 150, 6), (26, 60, 16), (500, 150, 5), (1, 150, 300)] {
            let (each, trip) = (Duration::from_millis(each), Duration::from_millis(trip));
            let mut road = Road::new(watch::channel(0).1);
            let (began, mut arrive) = (Instant::now(), VecDeque::new());
            let (mut now, mut free, mut most) = (began, began, 0);
            for _ in 0..COUNT {
                while !road.has_room() {
                    now = arrive.pop_front().unwrap();
                    road.learn(1, now);
                }
                road.takes(now);
                free = free.max(now) + each;
                arrive.push_back(free + trip);
                most = most.max(arrive.len());
            }
            let (took, least) = (free + trip - began, COUNT * each + trip);
            assert!(took < least * 5 / 4 + 10 * trip, "{took:?} for {least:?} of road");
            assert!((FEWEST..=line).contains(&most), "{most} at once, each of {each:?}");
        }
    }
}
