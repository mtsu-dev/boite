//! How the test agent says a text: the way a model writes one, a piece at a time.

use super::{
    MOCHI, Output,
    agent::{Agent, Doing, say},
};
use std::{env, iter, time::Duration};

/// How much of a text it says at once, and how long it waits then.
const PIECE: usize = 16;
pub const PACE: Duration = Duration::from_millis(5);
/// The pieces a text has at most, and one for a mochi: a whole conversation told again would take minutes.
const PIECES: usize = 1000;
const FEW_PIECES: usize = 100;
/// What Boite says itself ahead of a request is long, and comes in larger pieces.
const GUIDE: usize = 512;
const REQUEST: &str = "User request:\n";

/// The words it said in a turn. One can come in two pieces.
#[derive(Default)]
pub struct Said {
    pub words: u64,
    is_inside: bool,
}

impl Agent {
    /// Says a text the way a model writes one.
    pub fn repeat(&mut self, text: &str) -> Doing<()> {
        if let Some(pace) = self.pace {
            for word in text.split_inclusive(' ') {
                self.tell(word);
                self.pause(pace)?;
            }
            return Ok(());
        }
        let most = if env::var_os(MOCHI).is_some() { FEW_PIECES } else { PIECES };
        let size = text.chars().count().div_ceil(most).max(PIECE);
        let (guide, text) = text.split_at(text.find(REQUEST).map_or(0, |at| at + REQUEST.len()));
        for piece in pieces(guide, GUIDE).chain(pieces(text, size)) {
            self.tell(piece);
            self.pause(PACE)?;
        }
        Ok(())
    }

    /// Says it at once.
    pub fn tell(&mut self, text: &str) {
        for letter in text.chars() {
            let is_inside = !letter.is_whitespace();
            self.said.words += u64::from(is_inside && !self.said.is_inside);
            self.said.is_inside = is_inside;
        }
        if !text.is_empty() {
            say(&Output::Text(text.into()));
        }
    }

    /// Thinks aloud, in two pieces.
    pub fn think(&mut self, text: &str) -> Doing<()> {
        for piece in pieces(text, text.chars().count().div_ceil(2)) {
            say(&Output::Thinking(piece.into()));
            self.pause(PACE)?;
        }
        Ok(())
    }

    /// So many characters, as fast as they go.
    pub fn flood(&mut self, mut left: usize) {
        for line in 0.. {
            if left == 0 {
                break;
            }
            let mut text = format!("flood {line:010} {}\n", ".".repeat(46));
            text.truncate(left);
            left -= text.len();
            self.tell(&text);
        }
    }
}

/// A text in pieces of so many characters.
fn pieces(text: &str, size: usize) -> impl Iterator<Item = &str> {
    let mut rest = text;
    iter::from_fn(move || {
        let end = rest.char_indices().nth(size).map_or(rest.len(), |(at, _)| at);
        let (piece, left) = rest.split_at(end);
        rest = left;
        (!piece.is_empty()).then_some(piece)
    })
}
