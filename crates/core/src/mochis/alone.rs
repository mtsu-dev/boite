//! What a mochi may propose to do without asking any more.
//!
//! Its person answers Go to something it asked. It may then propose, once, that this kind of thing needs no Go from
//! now on: a line for its rights, on a [card](super::settings). One they refuse is never proposed again.

use super::{Mochi, decisions, of_thread, words::line};
use crate::{
    error::{Result, refuse},
    store::{Document, Tx},
};
use api::{ThreadId, mochis::Draft};
use serde::{Deserialize, Serialize};

/// What became of those of a conversation.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Proposals {
    /// A Go that no proposal followed yet.
    go: bool,
    refused: Vec<String>,
}

impl Document for Proposals {
    const NAME: &'static str = "alone";
    type Id = ThreadId;
}

/// A line as it is compared: whatever its capitals and its spaces.
fn plain(typed: &str) -> String {
    line(typed).to_lowercase()
}

/// A mochi has what another one was refused, and no Go of it: that was for what the other one asked.
pub fn gather(tx: &mut Tx, thread: ThreadId, from: ThreadId) -> Result<()> {
    let (mut proposals, more) = (Proposals::of(tx, thread)?, Proposals::of(tx, from)?);
    proposals.refused.extend(more.refused);
    proposals.put(tx, thread)
}

/// What a mochi was refused in the Boite before this one, and whether it has a Go that no proposal followed.
pub fn take_over(tx: &mut Tx, thread: ThreadId, go: bool, lines: &[String]) -> Result<()> {
    Proposals { go, refused: lines.iter().map(|line| plain(line)).collect() }.put(tx, thread)
}

/// A person answered Go to a question.
pub fn said_go(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if of_thread(tx, thread)?.is_none() {
        return Ok(());
    }
    Proposals { go: true, ..Proposals::of(tx, thread)? }.put(tx, thread)
}

pub fn refused(tx: &mut Tx, thread: ThreadId, line: &str) -> Result<()> {
    let mut proposals = Proposals::of(tx, thread)?;
    proposals.refused.push(plain(line));
    proposals.put(tx, thread)
}

pub fn propose(tx: &mut Tx, thread: ThreadId, mochi: &Mochi, line: &str) -> Result<()> {
    if mochi.thread() != thread {
        let name = mochi.name();
        refuse!(
            { "field": "key" },
            "alone: only {name} proposes a line for its own Alone list, from its own conversation; the user edits the lists in its settings"
        );
    }
    let proposals = Proposals::of(tx, thread)?;
    if proposals.refused.contains(&plain(line)) {
        refuse!({ "field": "value" }, "alone: the user refused {line:?} for Alone before; it is never proposed again");
    }
    if !proposals.go {
        refuse!(
            { "field": "key" },
            "alone: propose a line for Alone only after the user answered Go to one of your questions, once per Go"
        );
    }
    Proposals { go: false, ..proposals }.put(tx, thread)
}

/// One line more. No card changes what the mochi never does.
pub fn with(own: Draft, given: &str) -> Result<Draft> {
    let line = decisions::said("value", &line(given), 120)?;
    let mut rights = own.rights.clone().unwrap_or_default();
    if rights.never.iter().any(|never| plain(never) == plain(&line)) {
        refuse!({ "field": "value" }, "alone: {line:?} is on the Never list, which no card changes");
    }
    rights.alone.push(line);
    Ok(Draft { rights: Some(rights), ..own })
}
