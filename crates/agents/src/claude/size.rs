//! How full the window will be for the next request, before anybody counted it.
//!
//! The program counts what a request had the model read. What the model wrote for it, and what its calls gave back, are
//! in the next one: they are guessed from their length, unless the program says how much the model wrote.

use crate::{
    MOST,
    read::{list, words},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How many letters make a token, more or less.
const LETTERS: u64 = 4;
/// What a picture takes at the size the program sends, whatever the size of its file.
const PICTURE: u64 = 1_600;

/// Whether a count of a request cannot be one: a gateway may send any number.
pub fn is_off(usage: &Value) -> bool {
    ["input_tokens", "output_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"]
        .iter()
        .filter_map(|field| usage[*field].as_f64())
        .any(|tokens| !(0.0..=MOST as f64).contains(&tokens))
}

/// The same of what each model did since the last answer, which is of many requests.
pub fn is_off_in_all(models: &Value) -> bool {
    let most = MOST as f64 * 100.;
    ["inputTokens", "outputTokens", "cacheReadInputTokens", "cacheCreationInputTokens"].iter().any(|field| {
        let counts = models.as_object().into_iter().flat_map(|models| models.values());
        counts.filter_map(|used| used[*field].as_f64()).any(|tokens| !(0.0..=most).contains(&tokens))
    })
}

/// Who counted, the least sure first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum By {
    #[default]
    Nobody,
    /// The whole request, with all the passes that a server ran tools for.
    Sum,
    /// One pass, which may not be the last.
    Pass,
    /// The end of the answer.
    End,
}

/// What one request takes, and what came since.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Size {
    /// What the model read, or what that was guessed to be.
    read: Option<u64>,
    by: By,
    /// What it wrote in its last pass, if that was counted.
    wrote: Option<u64>,
    /// It took several passes. All but the last are in what that one read.
    is_long: bool,
    /// The letters of its answer, and of what comes in it after the last result of a server.
    letters: u64,
    late: Option<u64>,
    /// The tokens of what its calls gave back, in letters.
    given: u64,
}

impl Size {
    /// Nothing but this many tokens is known of the window.
    pub fn of(tokens: Option<u64>) -> Self {
        Self { read: tokens, ..Self::default() }
    }

    /// Of the next request, which has not said anything yet.
    pub fn next(&self) -> Self {
        Self::of(self.grown())
    }

    /// How full the window is with all that came. `None` when it was never counted.
    pub fn grown(&self) -> Option<u64> {
        let letters = if self.is_long { self.late.unwrap_or(self.letters) } else { self.letters };
        let more = match self.wrote {
            Some(wrote) => wrote + self.given.div_ceil(LETTERS),
            None => (letters + self.given).div_ceil(LETTERS),
        };
        self.read.map(|read| read + more)
    }

    pub fn read(&self) -> Option<u64> {
        self.read
    }

    /// The program counted. Gives what the model read when that is news.
    pub fn counts(&mut self, usage: &Value, by: By) -> Option<u64> {
        let passes = list(&usage["iterations"]).filter(|pass| pass["type"] == "message").collect::<Vec<_>>();
        let (last, by) = match passes.last() {
            Some(last) => (*last, by),
            None if by == By::End => return None,
            None => (usage, By::Sum),
        };
        if is_off(last) {
            return None;
        }
        let input = last["input_tokens"].as_u64().filter(|_| by >= self.by)?;
        let cached = ["cache_read_input_tokens", "cache_creation_input_tokens"].map(|field| last[field].as_u64());
        let read = input + cached.into_iter().flatten().sum::<u64>();
        let is_news = by > self.by || self.read != Some(read);
        let wrote = last["output_tokens"].as_u64().filter(|_| by > By::Sum);
        (self.read, self.by, self.wrote, self.is_long) = (Some(read), by, wrote, passes.len() > 1);
        is_news.then_some(read)
    }

    /// A block of the answer. The next pass read all that came up to the result of a server.
    pub fn writes(&mut self, block: &Value) {
        let letters = block.to_string().chars().count() as u64;
        let kind = words(&block["type"]);
        self.letters += letters;
        if kind.ends_with("_tool_result") && kind != "tool_result" {
            self.late = Some(0);
        } else if let Some(late) = &mut self.late {
            *late += letters;
        }
    }

    /// What a call gave back.
    pub fn hears(&mut self, said: &str, pictures: usize) {
        self.given += said.chars().count() as u64 + pictures as u64 * PICTURE * LETTERS;
    }
}
