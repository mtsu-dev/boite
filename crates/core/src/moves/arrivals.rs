//! What another machine sends here: a [conversation](super::guests) or a [mochi](super::nests). It comes in steps, and
//! is seen by nobody before the last.
//!
//! What was decided of one is written down for good: a question that comes late, or by a second address, has the
//! answer of the first. Until then it is held for a while only, and what it left here is taken back.

use super::{
    brain::Manifest,
    guests::Ready,
    nests,
    offer::History,
    parcel::{Parcel, Receipt},
    scratch, work,
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    messages,
    store::{Db, Row, Tx},
    timers::{self, Timer},
    turns, worktrees,
};
use api::{
    MessageId, Time, TurnId,
    messages::{Head, MessageState, Role},
    moves::Link,
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Duration,
};

/// How long something is held for a machine that says nothing more, and how much at once.
const LEASE: Duration = Duration::from_secs(10 * 60);
const MOST: i64 = 8;
pub const EXPIRED: &str = "The prepared move expired. Try moving it again.";

#[derive(Serialize, Deserialize)]
struct Arrival {
    /// The machine it comes from, and its name there.
    id: String,
    stage: Stage,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum Stage {
    /// Its files come, piece by piece.
    Receiving,
    /// They are put in their place. This is written before anything is made, for whoever has to take it back.
    Placing {
        place: Place,
    },
    /// A conversation that waits for the word of the other machine.
    #[serde(deserialize_with = "api::apart")]
    Ready(Box<Ready>),
    /// It lives here, as a conversation or as a mochi.
    Here {
        thread: Link,
    },
    Lives {
        #[serde(deserialize_with = "api::apart")]
        receipt: Receipt,
        /// All that was said of it and what it had, for whoever hears what changed since.
        #[serde(default, deserialize_with = "api::apart")]
        before: Option<Box<Parcel>>,
        list: Manifest,
    },
    Refused {
        reason: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Place {
    Worktree(work::Place),
    /// The folder of a mochi, made beside where it will be.
    Folder {
        made: PathBuf,
        brain: PathBuf,
    },
}

impl Row for Arrival {
    const TABLE: &'static str = "arrivals";
    const NAME: &'static str = "arrival from another machine";
    type Id = String;

    fn id(&self) -> String {
        self.id.clone()
    }
}

pub fn stage(db: &Db, id: &str) -> Result<Option<Stage>> {
    Ok(db.find::<Arrival>(id.into())?.map(|known| known.stage))
}

/// Notes that a machine still sends something, or refuses to begin with more of it.
pub fn hold(tx: &mut Tx, id: &str) -> Result<Stage> {
    let stage = match stage(tx, id)? {
        Some(Stage::Refused { reason }) => return Err(Error::Refused(reason)),
        Some(known) => known,
        None => {
            let open = "SELECT count(*) FROM arrivals WHERE stage IN ('receiving', 'placing', 'ready')";
            if tx.one::<i64>(open, [])?.unwrap_or_default() >= MOST {
                refuse!({ "says": "moves-full" }, "This machine is receiving too many moves. Try again shortly.");
            }
            tx.put(&Arrival { id: id.into(), stage: Stage::Receiving })?;
            Stage::Receiving
        }
    };
    timers::set(tx, &Timer::Arrival(id.into()), tx.now + LEASE)?;
    Ok(stage)
}

/// Writes down where one stands. Nothing more is awaited of one that is over.
pub fn put(tx: &mut Tx, id: &str, stage: Stage) -> Result<()> {
    let timer = Timer::Arrival(id.into());
    if is_over(&stage) {
        timers::unset(tx, &timer)?
    } else {
        timers::set(tx, &timer, tx.now + LEASE)?
    }
    tx.put(&Arrival { id: id.into(), stage })
}

fn is_over(stage: &Stage) -> bool {
    matches!(stage, Stage::Here { .. } | Stage::Lives { .. } | Stage::Refused { .. })
}

/// Adds a piece to a file that comes in several, unless one before it is missing. How much of the file is here then.
pub fn add(file: &Path, at: u64, piece: &[u8]) -> Result<u64> {
    let mut file = fs::OpenOptions::new().create(true).write(true).truncate(false).open(file)?;
    let (known, end) = (file.metadata()?.len(), at + piece.len() as u64);
    // One that came already is the same.
    if known < at || known >= end {
        return Ok(known);
    }
    file.seek(SeekFrom::Start(at))?;
    file.write_all(piece)?;
    Ok(end)
}

/// Takes back what was made of one that does not live here, and nothing else.
pub async fn undo(app: &'static App, id: &str) -> Result<()> {
    let place = match app.read(|view| stage(view, id))? {
        Some(Stage::Placing { place }) => place,
        Some(Stage::Ready(ready)) => match ready.place {
            Some(place) => Place::Worktree(place),
            None => return Ok(()),
        },
        _ => return Ok(()),
    };
    match place {
        Place::Worktree(place) => {
            let _alone = worktrees::gate(app, &place.project.to_string_lossy()).await;
            work::remove(&place).await
        }
        Place::Folder { made, brain } => nests::clear(app, &made, &brain),
    }
}

/// Nothing will come of it: what it left here goes, then it is said once and for all.
pub async fn give_up(app: &'static App, id: &str, reason: &str) -> Result<()> {
    undo(app, id).await.unwrap_or_else(|error| log!("moves: {}", error.problem().message));
    let _ = fs::remove_dir_all(scratch(app, id));
    app.write(|tx| {
        let is_known = stage(tx, id)?.is_some_and(|known| is_over(&known));
        if is_known { Ok(()) } else { put(tx, id, Stage::Refused { reason: reason.into() }) }
    })
}

/// The same, but it may begin again: a mochi comes under the name it had, however long its machine was away.
async fn forget(app: &'static App, id: String) -> Result<()> {
    let undone = undo(app, &id).await;
    let _ = fs::remove_dir_all(scratch(app, &id));
    app.write(|tx| match stage(tx, &id)? {
        // It came meanwhile, and its machine may ask for it once more.
        Some(known) if is_over(&known) => Ok(()),
        // What stays here is taken back later.
        _ if undone.is_err() => hold(tx, &id).map(drop),
        _ => tx.remove::<Arrival>(id).map(drop),
    })?;
    undone
}

/// A machine said nothing for long. It may be about to: then it counts from there.
pub fn expire(tx: &mut Tx, id: String) {
    tx.then(move |app| {
        host::task::spawn(async move {
            let _alone = app.repositories.lock(scratch(app, &id)).await;
            let timer = serde_json::to_string(&Timer::Arrival(id.clone()));
            let over = match app.read(|view| view.one::<i64>("SELECT 1 FROM timers WHERE what = ?1", [timer?])) {
                Ok(None) if nests::is_one(&id) => forget(app, id).await,
                Ok(None) => give_up(app, &id, EXPIRED).await,
                Ok(Some(_)) => Ok(()),
                Err(error) => Err(error),
            };
            over.unwrap_or_else(|error| log!("moves: {error:?}"));
        });
    });
}

/// The core starts. What it was cut in is not whole: a conversation is sent anew under another name, so this one is
/// over, and a mochi is made when it is asked for once more.
pub fn recover(tx: &mut Tx) -> Result<()> {
    let cut: Vec<String> = tx.all("SELECT id FROM arrivals WHERE stage = 'placing'", [], |row| row.get(0))?;
    for id in cut.into_iter().filter(|id| !nests::is_one(id)) {
        timers::set(tx, &Timer::Arrival(id), tx.now)?;
    }
    Ok(())
}

/// What was said elsewhere, as turns that are over.
pub fn write_history(tx: &mut Tx, thread: &Thread, history: &History, came: &str) -> Result<()> {
    let mut turns = BTreeMap::<usize, (TurnId, Time, Time)>::new();
    for said in &history.messages {
        let turn = turns.entry(said.turn).or_insert_with(|| (TurnId::new(), said.at, said.at));
        turn.2 = turn.2.max(said.at);
    }
    for (id, began, ended) in turns.values() {
        turns::add_past(tx, thread, *id, *began, *ended)?;
    }
    let mut add = |role, text: String, turn_id, created_at| {
        let state = MessageState::Complete;
        let head = Head { id: MessageId::new(), thread_id: thread.id, turn_id, role, state, created_at };
        messages::add(tx, head, &[text.into()])
    };
    if let Some(first) = history.messages.first().filter(|_| history.omitted > 0) {
        let text = format!("{} older messages stayed on the machine this {came} came from.", history.omitted);
        add(Role::System, text, turns[&first.turn].0, first.at)?;
    }
    for said in &history.messages {
        add(said.role, said.text.clone(), turns[&said.turn].0, said.at)?;
    }
    Ok(())
}
