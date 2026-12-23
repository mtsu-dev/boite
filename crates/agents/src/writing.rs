//! An answer that comes in pieces, each a little at a time.

use crate::Event;
use serde::{Deserialize, Serialize};

/// The piece that is being written: whether it is reasoning, and which one it is.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Writing(Option<(bool, String)>);

impl Writing {
    /// More of a piece. Two in a row, with nothing between them, are two paragraphs.
    pub fn more(&mut self, thinking: bool, piece: String, mut text: String) -> Event {
        if self.0.as_ref().is_some_and(|(before, last)| *before == thinking && *last != piece) {
            text.insert_str(0, "\n\n");
        }
        self.0 = Some((thinking, piece));
        if thinking { Event::Thinking(text) } else { Event::Text(text) }
    }

    /// Something else is shown between two pieces.
    pub fn stop(&mut self) {
        self.0 = None;
    }
}
