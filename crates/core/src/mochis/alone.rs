//! What a mochi may propose to do without asking any more.
//!
//! Its person answers Go to something it asked. It may then propose, once, that this kind of thing needs no Go from
//! now on: a line for its rights, on a [card](super::settings). One they refuse is never proposed again.

use super::{Mochi, of_thread, profile::text};
use crate::{
    error::{Result, refuse},
    store::{Db, Tx},
};
use api::{ThreadId, mochis::Draft};
use serde::{Deserialize, Serialize};

/// The document `alone/<conversation>`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Proposals {
    /// A Go that no proposal followed yet.
    go: bool,
    refused: Vec<String>,
}

fn of(db: &Db, thread: ThreadId) -> Result<Proposals> {
    db.document(&format!("alone/{thread}"))
}

fn put(tx: &mut Tx, thread: ThreadId, proposals: &Proposals) -> Result<()> {
    tx.put_document(&format!("alone/{thread}"), proposals)
}

/// A line as it is compared: whatever its capitals and its spaces.
fn plain(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A person answered Go to a question.
pub fn said_go(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if of_thread(tx, thread)?.is_none() {
        return Ok(());
    }
    let proposals = of(tx, thread)?;
    put(tx, thread, &Proposals { go: true, ..proposals })
}

pub fn refused(tx: &mut Tx, thread: ThreadId, line: &str) -> Result<()> {
    let mut proposals = of(tx, thread)?;
    proposals.refused.push(plain(line));
    put(tx, thread, &proposals)
}

pub fn propose(tx: &mut Tx, thread: ThreadId, mochi: &Mochi, line: &str) -> Result<()> {
    if mochi.thread() != thread {
        let name = mochi.name();
        refuse!(
            "alone: only {name} proposes a line for its own Alone list, from its own conversation; the user edits the lists in its settings"
        );
    }
    let proposals = of(tx, thread)?;
    if proposals.refused.contains(&plain(line)) {
        refuse!("alone: the user refused {line:?} for Alone before; it is never proposed again");
    }
    if !proposals.go {
        refuse!(
            "alone: propose a line for Alone only after the user answered Go to one of your questions, once per Go"
        );
    }
    put(tx, thread, &Proposals { go: false, ..proposals })
}

/// One line more. No card changes what the mochi never does.
pub fn with(own: Draft, line: String) -> Result<Draft> {
    let line = text("alone", &line.split_whitespace().collect::<Vec<_>>().join(" "), 120, true)?;
    let mut rights = own.rights.clone().unwrap_or_default();
    if rights.never.iter().any(|never| plain(never) == plain(&line)) {
        refuse!("alone: {line:?} is on the Never list, which no card changes");
    }
    rights.alone.push(line);
    Ok(Draft { rights: Some(rights), ..own })
}
