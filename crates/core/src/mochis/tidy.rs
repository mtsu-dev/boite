//! The night of a mochi: once a day a [pass](super::memory) puts its memory in order, with what was said that day.
//!
//! One runs at a time on a core. Each file is [kept](super::copies) as it was, so that a person can undo a night, unless
//! somebody wrote there since. A line that leaves the memory for no other file goes to the archive.

use super::{
    Mochi, all, called, copies,
    folder::{self, ARCHIVE},
    memory,
    pass::{self, End, Pass, Purpose},
    quotes::{self, Said},
    rewrite::{self, Edit},
    schedule, wakes,
    words::joined,
};
use crate::{
    error::{Result, log, refuse},
    moves,
    store::{Db, Document, Tx, View},
    threads,
    timers::{self, Timer},
};
use api::{
    MochiId, Time,
    mochis::{MochiParams, Opened, Standing, Who},
    notebooks::{Tidies, TidyNote, TidyStatus, UndoParams, Undone},
    turns::Turn,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

const HOUR: Duration = Duration::from_secs(60 * 60);
/// When a night is, on the clocks of this machine.
const NIGHT: u32 = 3;
/// How many hours back one reads, the first time and at most.
const FIRST: u32 = 24;
const FURTHEST: u32 = 48;
/// The characters it reads of a message of its person, and of an answer.
const READ: (usize, usize) = (2_000, 1_500);
/// How many can be read and undone.
const KEPT: usize = 7;

/// The nights of a mochi.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Nights {
    /// What was said until then was read.
    until: Time,
    /// The last night that was tried.
    tried: Time,
    /// The last one last.
    kept: Vec<Night>,
}

impl Document for Nights {
    const NAME: &'static str = "nights";
    type Id = MochiId;
}

impl Nights {
    /// What another Boite read since is read. Its notes stay there.
    pub fn again(self, tx: &mut Tx, id: MochiId) -> Result<()> {
        let here = Self::of(tx, id)?;
        Self { until: here.until.max(self.until), tried: here.tried.max(self.tried), kept: here.kept }.put(tx, id)
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Night {
    note: TidyNote,
    /// The files it wrote, by the hashes of their texts.
    edits: Vec<Edit>,
}

fn before(at: Time, hours: u32) -> Time {
    Time(at.0 - (HOUR * hours).as_millis() as i64)
}

/// The last night that began.
fn last_night(now: Time) -> Time {
    schedule::midnight(before(now, NIGHT)) + HOUR * NIGHT
}

pub fn arm(tx: &mut Tx) -> Result<()> {
    let next = schedule::tomorrow(before(tx.now, NIGHT)) + HOUR * NIGHT;
    timers::set(tx, &Timer::Night, next)
}

pub fn night(tx: &mut Tx) -> Result<()> {
    arm(tx)?;
    consider(tx)
}

/// Starts the next night that is due, if none runs.
pub fn consider(tx: &mut Tx) -> Result<()> {
    all(tx)?.iter().try_for_each(|mochi| rested(tx, mochi))
}

/// The conversation of a mochi is free: its night runs if it is due.
pub fn rested(tx: &mut Tx, mochi: &Mochi) -> Result<()> {
    let (id, due) = (mochi.profile.id, last_night(tx.now));
    let nights = Nights::of(tx, id)?;
    if nights.tried >= due || !is_on(mochi) || !wakes::is_awake(tx, mochi)? {
        return Ok(());
    }
    let said = said(tx, mochi, &nights, due)?;
    if !said.iter().any(|one| one.by_user) {
        return Nights { until: due, tried: due, ..nights }.put(tx, id);
    }
    // Looked at again once it rests, or once the pass that runs is over. One that is moving takes its files along.
    let another = "SELECT 1 FROM passes WHERE data ->> '$.purpose.Tidy' IS NOT NULL";
    let is_leaving = moves::leaving(tx, mochi.thread())?.is_some();
    if is_leaving || is_held(tx, mochi)? || tx.one::<i64>(another, [])?.is_some() {
        return Ok(());
    }
    Nights { tried: due, ..nights }.put(tx, id)?;
    match memory::begin(tx, mochi, Purpose::Tidy { said, until: due }, due)? {
        Ok(_) => Ok(()),
        Err(why) => failed(tx, id, format!("The tidy could not start: {why}")),
    }
}

fn is_on(mochi: &Mochi) -> bool {
    let config = mochi.config();
    config.auto_memory != Some(false) && config.nightly_tidy != Some(false)
}

/// It works, or another pass writes its memory.
fn is_held(db: &Db, mochi: &Mochi) -> Result<bool> {
    Ok(pass::writes(db, mochi.profile.id)? || threads::is_busy(db, mochi.thread())?)
}

/// What was said since the last night.
fn said(db: &Db, mochi: &Mochi, nights: &Nights, until: Time) -> Result<Vec<Said>> {
    let since = if nights.until == Time(0) { before(until, FIRST) } else { nights.until.max(before(until, FURTHEST)) };
    let which = "messages.thread = ?1 AND messages.data ->> 'createdAt' >= ?2 AND messages.data ->> 'createdAt' < ?3
        AND turns.data ->> 'quiet' IS NOT 1
        AND coalesce(turns.data ->> '$.execution.operation', '') NOT IN ('compact', 'keepalive')";
    quotes::said(db, which, (mochi.thread(), since, until), READ)
}

/// Now, because its person asks.
pub fn run(tx: &mut Tx, MochiParams { agent_id }: MochiParams) -> Result<Opened> {
    let mochi = tx.get::<Mochi>(agent_id)?;
    let name = mochi.name();
    if mochi.profile.own.status == Standing::Archived {
        refuse!("{name} is archived");
    }
    if is_held(tx, &mochi)? {
        refuse!(
            { "says": "tidy-busy", "name": name },
            "{name} is at work or its memory pass runs; run the tidy once it ends"
        );
    }
    let until = tx.now;
    let said = said(tx, &mochi, &Nights::of(tx, agent_id)?, until)?;
    match memory::begin(tx, &mochi, Purpose::Tidy { said, until }, until)? {
        Ok(turn) => Ok(Opened { thread_id: turn.thread_id }),
        Err(why) => refuse!("{why}"),
    }
}

/// One is over: what it wrote is kept as it was before.
pub fn ended(tx: &mut Tx, mochi: &Mochi, pass: &Pass, until: Time, end: End) -> Result<()> {
    let id = mochi.profile.id;
    let plan = match rewrite::write(tx, mochi, pass, end)? {
        Ok(plan) => plan,
        // The next one reads the same day again.
        Err(why) => return failed(tx, id, why),
    };
    let is_same = plan.edits.is_empty();
    let none = if is_same { "Nothing to tidy." } else { "Memory tidied." };
    let changes = (!is_same).then(|| plan.changes());
    let note = joined([plan.told.or(Some(none.into())), changes, plan.wrong], "\n");
    let status = if is_same { TidyStatus::Unchanged } else { TidyStatus::Done };
    let hash = |text: &str| copies::keep(tx.app, id, text);
    let hashed = |edit: &Edit| {
        let before = edit.before.as_deref().map(hash).transpose()?;
        Ok(Edit { name: edit.name.clone(), before, after: hash(&edit.after)? })
    };
    let note = TidyNote {
        files: plan.edits.iter().map(|edit| edit.name.clone()).collect(),
        backup: (!is_same).then(|| copies::place(tx.app, id).to_string_lossy().into_owned()),
        usage: tx.get::<Turn>(pass.turn)?.usage,
        ..blank(pass.at, status, note)
    };
    let night = Night { note, edits: plan.edits.iter().map(hashed).collect::<Result<_>>()? };
    let nights = Nights { until, ..Nights::of(tx, id)? };
    keep(tx, id, nights, night)
}

fn blank(at: Time, status: TidyStatus, note: String) -> TidyNote {
    TidyNote { at, status, note, files: vec![], backup: None, undone_at: None, usage: None }
}

fn failed(tx: &mut Tx, id: MochiId, why: String) -> Result<()> {
    log!("warn: the night of {id}: {why}");
    let (note, nights) = (blank(tx.now, TidyStatus::Error, why), Nights::of(tx, id)?);
    keep(tx, id, nights, Night { note, edits: vec![] })
}

/// Puts a night with the others, and takes away the copies that none of them needs.
fn keep(tx: &mut Tx, id: MochiId, mut nights: Nights, night: Night) -> Result<()> {
    nights.kept.push(night);
    nights.kept.drain(..nights.kept.len().saturating_sub(KEPT));
    nights.put(tx, id)?;
    tx.mochis_changed();
    let passes = pass::of(tx, id)?;
    let edits = nights.kept.iter().flat_map(|night| &night.edits);
    let of_nights = edits.flat_map(|edit| edit.before.iter().chain([&edit.after]));
    let named: BTreeSet<_> = of_nights.chain(passes.iter().flat_map(|pass| pass.files.values())).collect();
    copies::sweep(tx.app, id, &named)
}

pub fn list(view: &View, who: Who) -> Result<Tidies> {
    let mochi = called(view, who)?;
    let is_tidy = |pass: &Pass| matches!(pass.purpose, Purpose::Tidy { .. });
    let running = pass::of(view, mochi.profile.id)?.iter().any(is_tidy);
    let notes = Nights::of(view, mochi.profile.id)?.kept.into_iter().rev().map(|night| night.note).collect();
    Ok(Tidies { enabled: is_on(&mochi), running, notes })
}

/// Gives the files of a night what they held before it.
pub fn undo(tx: &mut Tx, asked: UndoParams) -> Result<Undone> {
    let mochi = called(tx, asked.who)?;
    let id = mochi.profile.id;
    if pass::writes(tx, id)? {
        refuse!({ "says": "tidy-pass" }, "a pass over the memory is running; undo the tidy once it ends");
    }
    let mut nights = Nights::of(tx, id)?;
    let is_it = |night: &&mut Night| match asked.at {
        Some(at) => night.note.at == at,
        None => night.note.status == TidyStatus::Done && night.note.undone_at.is_none(),
    };
    let Some(night) = nights.kept.iter_mut().rev().find(is_it) else {
        let which = asked.at.map_or("no tidy to undo".into(), |at| format!("no tidy at {}", at.0));
        refuse!("{which}: boite mochi tidy lists them");
    };
    if let Some(at) = night.note.undone_at {
        refuse!({ "says": "tidy-undone", "at": at.iso() }, "that tidy was undone on {}", at.iso());
    }
    if night.note.status != TidyStatus::Done {
        refuse!({ "says": "tidy-nothing" }, "that tidy wrote nothing to undo");
    }
    if night.edits.is_empty() {
        let copies = night.note.backup.as_deref().unwrap_or("no folder any more");
        refuse!("that tidy was made by the Boite before this one: its files as they were are in {copies}");
    }
    let (mut changed, mut restored) = (vec![], BTreeMap::new());
    for Edit { name, before, after } in &night.edits {
        let now = folder::file(&mochi.brain.join(name))?;
        let text = |hash: &String| copies::text(tx.app, id, hash);
        let (before, after) = (before.as_ref().map(text).transpose()?, text(after)?);
        // What was put in the archive since is no change of what the night wrote.
        let since = now.strip_prefix(&after).filter(|since| since.is_empty() || name == ARCHIVE);
        if since.is_none() {
            changed.push(name.as_str());
        }
        let text = match since.unwrap_or_default() {
            "" => before,
            since => Some(before.unwrap_or_default() + since),
        };
        copies::keep(tx.app, id, &now)?;
        restored.insert(name.clone(), text);
    }
    if !changed.is_empty() && asked.force != Some(true) {
        refuse!(
            "changed since that tidy: {}. Undoing would lose those changes; boite mochi tidy undo --force keeps them in {} first",
            changed.join(", "),
            copies::place(tx.app, id).display()
        );
    }
    for (name, text) in &restored {
        copies::restore(tx, &mochi, name, text.as_deref())?;
    }
    night.note.undone_at = Some(tx.now);
    let at = night.note.at;
    nights.put(tx, id)?;
    tx.mochis_changed();
    Ok(Undone { at, restored: restored.into_keys().collect() })
}
