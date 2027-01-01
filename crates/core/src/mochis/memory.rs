//! The memory of a mochi is written by a small model, in a [pass](super::pass) that reads the files with what was said
//! and gives them back rewritten: after each answer that its person sees, and [at night](super::tidy).
//!
//! The mochi never waits for it: what is said while one runs is read by the next, and so is what one that failed was to
//! read. It has no tool, and the core writes what it answers, [checked](super::rewrite). One that answers too long a
//! memory is asked once for less.

use super::{
    Mochi,
    copies::{self, Files},
    folder::{self, LONGEST_MEMORY, MEMORY},
    pass::{self, End, Pass, Purpose},
    quotes::{self, Said},
    rewrite::{self, Answer, TARGET},
    shelf::{self, Shelf},
    task,
    words::{joined, start},
};
use crate::{
    error::{Result, log},
    messages,
    store::{Db, Document, Tx},
    timers::{self, Timer},
    turns,
};
use api::{
    MochiId, ThreadId, Time, TurnId,
    mochis::{Pass as Shown, PassStatus, Standing},
    turns::{Operation, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The characters that are read of a message of its person, and of an answer.
const READ: (usize, usize) = (6_000, 8_000);
/// The messages of one turn that it reads.
const MOST: usize = 400;

/// What was said to a mochi, and answered, that no pass read yet.
#[derive(Default, Serialize, Deserialize)]
struct Unread(Vec<Said>);

impl Document for Unread {
    const NAME: &'static str = "unread";
    type Id = ThreadId;
}

/// The last pass of a mochi after an answer, that runs or is over.
#[derive(Default, Serialize, Deserialize)]
struct Last(Option<Shown>);

impl Document for Last {
    const NAME: &'static str = "remembered";
    type Id = MochiId;
}

/// An answer was seen: it is read now, or after the pass that runs.
pub fn after(tx: &mut Tx, mochi: &Mochi, turn: TurnId) -> Result<()> {
    let mut said = quotes::said(tx, "turn = ?1", [turn], READ, MOST)?;
    let Some(answer) = said.iter().find(|one| one.by_mochi()) else { return Ok(()) };
    if mochi.config().auto_memory == Some(false) {
        return Ok(());
    }
    if said.iter().all(Said::by_mochi) {
        let text = format!("[Not the user: Boite woke it with] {}", start(&messages::prompt_of(tx, turn)?.0, READ.0));
        said.insert(0, Said { by_user: false, by_script: false, at: answer.at, text });
    }
    let Unread(mut unread) = Unread::of(tx, mochi.thread())?;
    if unread.is_empty() {
        // What a "yes" may answer.
        let before = "messages.thread = ?1 AND messages.data ->> 'role' = 'assistant'
            AND messages.seq < (SELECT min(seq) FROM messages WHERE turn = ?2)";
        unread.extend(quotes::said(tx, before, (mochi.thread(), turn), READ, 1)?.pop());
    }
    unread.extend(said);
    Unread(quotes::latest(unread)).put(tx, mochi.thread())?;
    resume(tx, mochi)
}

/// Reads what was said since the last pass, unless one runs. One that is paused still learns from who writes to it.
pub fn resume(tx: &mut Tx, mochi: &Mochi) -> Result<()> {
    let (id, Unread(said)) = (mochi.profile.id, Unread::of(tx, mochi.thread())?);
    if said.is_empty() || mochi.config().auto_memory == Some(false) {
        return Ok(());
    }
    if mochi.profile.own.status == Standing::Archived || pass::writes(tx, id)? {
        return Ok(());
    }
    // Its person was told once that no model would do, and the end of that wakes it.
    if matches!(pass::choice(tx, mochi), Ok(None)) {
        return Ok(());
    }
    Unread::forget(tx, mochi.thread())?;
    let since = last(tx, id)?.map_or(Time(0), |last| last.at);
    match begin(tx, mochi, Purpose::Memory { said: said.clone(), first: None }, since)? {
        Ok(turn) => put_last(
            tx,
            id,
            Shown { thread_id: turn.thread_id, status: PassStatus::Running, summary: None, at: tx.now },
        ),
        Err(why) => {
            log!("warn: no memory pass for {}, and what was said waits: {why}", mochi.name());
            Unread(said).put(tx, mochi.thread())
        }
    }
}

/// Starts a pass over the memory of a mochi, or says why it cannot. It reads the notebooks that were written `since`
/// or that are named in what was said.
pub fn begin(tx: &mut Tx, mochi: &Mochi, purpose: Purpose, since: Time) -> Result<Result<Turn, String>> {
    let ready = match pass::bare(tx, mochi) {
        Ok(ready) => ready,
        Err(error) => return Ok(Err(error.problem().message)),
    };
    let (name, at_night) = (mochi.name(), matches!(purpose, Purpose::Tidy { .. }));
    let words = purpose.said().iter().map(|one| one.text.as_str()).collect::<Vec<_>>().join("\n");
    let shelf = shelf::of(&mochi.brain, &words, since)?;
    let prompt = task::prompt(mochi, purpose.said(), &shelf, at_night)?;
    let (title, label) = if at_night { ("Tidy", "Tidy") } else { ("Memory", "Update") };
    let names = (format!("{title} · {name}"), format!("{label} {name}'s memory"));
    let files = seen(tx, mochi, &shelf)?;
    pass::begin(tx, mochi, purpose, files, ready, names, prompt).map(Ok)
}

/// What a pass was shown, which must still be so when it ends.
fn seen(tx: &Tx, mochi: &Mochi, shelf: &Shelf) -> Result<Files> {
    let keep = |text: &str| copies::keep(tx.app, mochi.profile.id, text);
    let mut files = Files::from([(MEMORY.into(), keep(&folder::file(&mochi.brain.join(MEMORY))?)?)]);
    for (notebook, text) in &shelf.shown {
        files.insert(shelf::file(&notebook.name), keep(text)?);
    }
    Ok(files)
}

/// Asks a pass that answered too long a memory for a shorter one, once. Answers whether it goes on.
pub fn shortens(tx: &mut Tx, mochi: &Mochi, pass: &Pass, answer: &str) -> Result<bool> {
    let mut purpose = pass.purpose.clone();
    let (Purpose::Memory { first, .. } | Purpose::Tidy { first, .. }) = &mut purpose else { return Ok(false) };
    if first.is_some() {
        return Ok(false);
    }
    let Some(memory) = Answer::of(answer).memory.filter(|memory| memory.chars().count() > LONGEST_MEMORY) else {
        return Ok(false);
    };
    *first = Some(answer.into());
    let name = mochi.name();
    let prompt = format!(
        "Your rewrite of {name}'s MEMORY.md has {} characters: past {LONGEST_MEMORY} it is refused and the old file stays.\n\nAnswer again in the same shape (the SUMMARY line, then the whole file between <memory> and </memory>), under {TARGET} characters: keep every pointer (paths, addresses, ids), cut each line down to it, merge lines and drop what is finished. Do not use tools.\n\nMove the detail of its largest domains into their notebooks, in notebook blocks after </memory> as before, leaving one pointer line each. The notebook blocks, the note and the changes to the open list you already gave are kept: do not repeat them.\n\nYour refused rewrite, as JSON data: {}",
        memory.chars().count(),
        json!(memory)
    );
    let turn = turns::add_alone(tx, pass.thread, Operation::Delegation, prompt, &format!("Shorten {name}'s memory"))?;
    // It has as long for this one as it had for the first.
    let (at, limit) = (tx.now, purpose.limit());
    tx.put(&Pass { turn: turn.id, at, purpose, ..pass.clone() })?;
    timers::set(tx, &Timer::Pass(pass.thread), at + limit)?;
    Ok(true)
}

/// One is over: what it wrote is what its person sees of it. Answers whether the next one may begin at once.
pub fn ended(tx: &mut Tx, mochi: &Mochi, pass: &Pass, end: End) -> Result<bool> {
    let mut goes_on = true;
    let (status, summary) = match rewrite::write(tx, mochi, pass, end)? {
        Err(why) => {
            goes_on = give_back(tx, mochi, pass)?;
            (PassStatus::Error, Some(why))
        }
        Ok(plan) if plan.edits.is_empty() => (PassStatus::Unchanged, None),
        Ok(plan) => {
            let told = plan.told.unwrap_or_else(|| "Memory updated.".into());
            (PassStatus::Done, Some(joined([Some(told), plan.wrong], " ")))
        }
    };
    put_last(tx, mochi.profile.id, Shown { thread_id: pass.thread, status, summary, at: tx.now })?;
    Ok(goes_on)
}

/// What one that failed was to read is read by the next, with what was said since. That one begins at once if it has
/// something new to read or runs on another model. Else it would fail the same way, over and over.
fn give_back(tx: &mut Tx, mochi: &Mochi, pass: &Pass) -> Result<bool> {
    let Unread(since) = Unread::of(tx, mochi.thread())?;
    let is_new = !since.is_empty();
    let all = pass.purpose.said().iter().cloned().chain(since).collect();
    Unread(quotes::latest(all)).put(tx, mochi.thread())?;
    Ok(is_new || pass::is_refused(tx, pass)?)
}

pub fn last(db: &Db, mochi: MochiId) -> Result<Option<Shown>> {
    Ok(Last::of(db, mochi)?.0)
}

fn put_last(tx: &mut Tx, mochi: MochiId, last: Shown) -> Result<()> {
    tx.mochis_changed();
    Last(Some(last)).put(tx, mochi)
}

/// Whether a turn is one that a memory learns from.
pub fn is_read(turn: &Turn) -> bool {
    turn.status == TurnStatus::Done && turn.quiet != Some(true) && !turns::is_upkeep(turn)
}
