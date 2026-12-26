//! How long each step of a turn took, from its beginning to the first word of its agent, then from the last word to its
//! end. One line of the log has it all: `turn.pace`. It is always kept, for who finds an answer slow asks afterwards.

use super::story;
use api::{ThreadId, logs::Level, turns::Turn};
use parking_lot::Mutex;
use serde_json::json;
use std::{collections::HashMap, time::Instant};

/// The turns that run, by conversation: each has one at a time.
static TURNS: Mutex<Option<HashMap<ThreadId, Pace>>> = Mutex::new(None);

struct Pace {
    began: Instant,
    agent: &'static str,
    /// When each step was over, in milliseconds since then.
    steps: [Option<u64>; Step::ALL.len()],
}

/// What was over at a moment, in the usual order. The steps of a process are none of a turn whose agent was there.
#[derive(Clone, Copy)]
pub enum Step {
    /// The folder to work in is there.
    Folder,
    /// Its files have a copy.
    Copied,
    /// Nothing holds the prompt any more.
    Free,
    /// It is known what the agent is started with.
    Dressed,
    /// The host has its process.
    Process,
    /// It wrote its first line.
    Line,
    /// It was given the prompt.
    Told,
    /// Its model has the prompt.
    Heard,
    /// The first word, thought or call.
    Word,
    /// The last one so far.
    Last,
    /// It said that it is done.
    Over,
}

impl Step {
    const ALL: [&str; 11] = [
        "folderMs",
        "copiedMs",
        "freeMs",
        "dressedMs",
        "processMs",
        "lineMs",
        "toldMs",
        "heardMs",
        "wordMs",
        "lastMs",
        "overMs",
    ];
}

/// A turn began, with the agent that is there until another one [`comes`].
pub fn begun(thread: ThreadId, began: Instant) {
    let pace = Pace { began, agent: "there", steps: [None; Step::ALL.len()] };
    TURNS.lock().get_or_insert_default().insert(thread, pace);
}

/// The turn has a process of its own: one that is `new`, or that was made `ready` while the prompt was written.
pub fn comes(thread: ThreadId, agent: &'static str) {
    with(thread, |pace| pace.agent = agent);
}

/// A step is over. The first time counts, but for the last word.
pub fn mark(thread: ThreadId, step: Step) {
    with(thread, |pace| {
        let now = pace.began.elapsed().as_millis() as u64;
        let at = &mut pace.steps[step as usize];
        *at = at.filter(|_| !matches!(step, Step::Last)).or(Some(now));
    });
}

fn with(thread: ThreadId, change: impl FnOnce(&mut Pace)) {
    if let Some(pace) = TURNS.lock().as_mut().and_then(|turns| turns.get_mut(&thread)) {
        change(pace);
    }
}

pub fn ended(turn: &Turn) {
    let Some(pace) = TURNS.lock().as_mut().and_then(|turns| turns.remove(&turn.thread_id)) else { return };
    let ended = pace.began.elapsed().as_millis() as u64;
    let mut data = json!({ "agent": pace.agent, "endedMs": ended });
    for (name, at) in Step::ALL.into_iter().zip(pace.steps) {
        data[name] = json!(at);
    }
    let word = pace.steps[Step::Word as usize].map_or("no word".into(), |at| format!("the first word after {at} ms"));
    let message = format!("Its agent was {}, {word}", pace.agent);
    story::about_turn(turn, Level::Debug, ("turns", "turn.pace"), message, data);
}
