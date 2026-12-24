//! What a client that is far away hears of a text while it is written: the same words in fewer frames. A frame costs
//! its envelope and its ids whatever it brings, and those would be most of what a phone pays for.

use super::Frame;
use api::messages::Delta;
use std::{mem::take, time::Duration};
use tokio::time::{Instant, sleep_until};

/// How long more of a text waits for what comes after it. What comes after a silence does not.
const BREATH: Duration = Duration::from_millis(150);

pub struct Pace {
    /// None for a client on this machine.
    breath: Duration,
    held: Vec<Delta>,
    /// When more of a text may go out again.
    free_at: Instant,
}

impl Pace {
    pub fn new(near: bool) -> Self {
        Self { breath: if near { Duration::ZERO } else { BREATH }, held: vec![], free_at: Instant::now() }
    }

    /// What goes out now that this came, in order: nothing passes what was written before it.
    pub fn take(&mut self, frame: Frame) -> Vec<Frame> {
        let Some(more) = &frame.more else {
            let mut frames = self.rest();
            frames.push(frame);
            return frames;
        };
        let now = Instant::now();
        if self.held.is_empty() && self.free_at <= now {
            self.free_at = now + self.breath;
            return vec![frame];
        }
        let is_same = |held: &&mut Delta| (held.message_id, held.part_index) == (more.message_id, more.part_index);
        match self.held.iter_mut().find(is_same) {
            Some(held) => held.text.push_str(&more.text),
            None => self.held.push(Delta::clone(more)),
        }
        vec![]
    }

    /// Comes to an end when what is held has waited long enough.
    pub async fn over(&self) {
        if self.held.is_empty() {
            std::future::pending::<()>().await;
        }
        sleep_until(self.free_at).await;
    }

    /// What was held.
    pub fn rest(&mut self) -> Vec<Frame> {
        if !self.held.is_empty() {
            self.free_at = Instant::now() + self.breath;
        }
        take(&mut self.held).iter().map(Frame::more).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{MessageId, ThreadId, code};
    use serde_json::{Value, json, value::RawValue};

    #[test]
    fn a_distant_client_hears_the_same_words_in_fewer_frames() {
        let (thread_id, message_id) = (ThreadId::new(), MessageId::new());
        let more =
            |part_index, text: &str| Frame::more(&Delta { thread_id, message_id, part_index, text: text.into() });
        let said = |frames: Vec<Frame>| {
            let read = |bytes: bytes::Bytes| serde_json::from_slice::<Value>(&bytes).unwrap();
            let texts = frames.into_iter().flat_map(Frame::sent).map(read);
            texts.map(|frame| frame["params"]["text"].as_str().unwrap_or("answer").to_string()).collect::<Vec<_>>()
        };
        let mut far = Pace { breath: Duration::from_mins(5), ..Pace::new(false) };
        assert_eq!(said(far.take(more(0, "One"))), ["One"], "the first word waits for nothing");
        for (part, text) in [(0, " two"), (1, "aside"), (0, " three")] {
            assert!(far.take(more(part, text)).is_empty());
        }
        assert_eq!(said(far.rest()), [" two three", "aside"]);
        assert!(far.take(more(0, " four")).is_empty());
        let answer = Frame::answer(RawValue::NULL, &Ok(json!(code::NOT_FOUND)));
        assert_eq!(said(far.take(answer)), [" four", "answer"], "in the order they were said");

        let mut near = Pace::new(true);
        for text in ["One", " two"] {
            assert_eq!(said(near.take(more(0, text))), [text]);
        }
    }
}
