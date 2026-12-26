//! Conversations that go to another machine of the group, with their files and the end of what was said.
//!
//! One move is one row: who goes, where to, how far it is. What comes next is decided in [`state`] alone, and every
//! step is written down before it is taken, so a core that stops at any moment goes on from there. The other end is
//! in [`arrivals`], and what crosses in [`offer`]. The files are a matter of git: [`work`].
//!
//! The other machine may be off by the time it is asked to publish what it has. The question then waits for it like
//! a letter, and [the group](crate::group::call) asks it again.

mod arrivals;
mod brain;
mod former;
mod guests;
mod mochis;
mod nests;
mod offer;
pub mod parcel;
mod plain;
mod project;
mod sent;
mod state;
mod work;

pub use arrivals::expire;
pub use brain::PLAIN;
pub use former::{Former, answered, take_over};
pub use guests::hear;
pub use mochis::{at_work, leaving_of as leaving, queue};
pub use nests::{files, hear as hear_mochi};
pub use offer::{Agent, Answer, Asked};
pub use project::{relocate, since, to_project, unsay};
pub use work::remote as repository;

use crate::{
    App, contacts,
    error::{Error, Result, log},
    goals,
    group::{self, Member},
    messages::{self, Place},
    mochis::remark,
    router::Routes,
    snooze,
    store::{Db, Row, Tx},
    threads, token, turns,
};
use api::{
    MochiId, ThreadId, Time,
    messages::{Part, Text},
    moves::{Cancel, Machines, Notice, Propose, ToMachine},
    threads::{Thread, ThreadParams},
    turns::Turn,
};
use sent::{discard, history, machines, propose, settled, to_machine};
use serde::{Deserialize, Serialize};
use state::{Event, State, Step, next, target};
use std::{path::PathBuf, time::Duration};
use tokio::fs;

/// How long another machine has for work on a whole repository.
const WORK: Duration = Duration::from_secs(110);
/// How long a mochi waits before it tries once more to go to a machine that did not take it.
const LATER: Duration = Duration::from_secs(30);
const DOOR_CLOSED: &str = "groupThreads is off on this machine";

#[derive(Clone, Serialize, Deserialize)]
struct Move {
    thread: ThreadId,
    /// What the other machine knows it by: another one each time it is sent.
    request: String,
    state: State,
    /// The mochi whose conversation it is: it goes as a whole.
    #[serde(default)]
    mochi: Option<MochiId>,
    #[serde(default)]
    at: Time,
    /// When it tries again, once its person was told that the other machine does not answer.
    #[serde(default)]
    again: Option<Time>,
}

impl Row for Move {
    const TABLE: &'static str = "moves";
    const NAME: &'static str = "move of the conversation";
    type Id = ThreadId;

    fn id(&self) -> ThreadId {
        self.thread
    }
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Machines, _>(machines);
    routes.call::<ToMachine, _>(to_machine);
    routes.write::<Cancel>(|tx, ThreadParams { thread_id }| {
        refuse_locked(&tx.get(thread_id)?)?;
        drop_wish(tx, thread_id)?;
        threads::edit(tx, thread_id, |_| {})
    });
    routes.write::<Propose>(propose);
    project::routes(routes);
    mochis::routes(routes);
}

/// The core starts, and so does everything it was in the middle of.
pub fn start(app: &'static App) -> Result<()> {
    app.write(|tx| {
        // Those in the trash have nowhere to go.
        for it in tx.rows::<Move>("WHERE id IN (SELECT id FROM threads)", [])? {
            go_on(tx, &it)?;
        }
        let bound = "INDEXED BY threads_unsettled WHERE data ->> 'pendingMove' IS NOT NULL";
        for thread in tx.rows::<Thread>(bound, [])? {
            project::rested(tx, &thread)?;
        }
        arrivals::recover(tx)
    })
}

fn go_on(tx: &mut Tx, Move { thread, request, state, mochi, .. }: &Move) -> Result<()> {
    tell(tx, *thread, request, Event::Restarted)?;
    // One that was cut goes once the other machine has put away what it had of it: its branch is taken until then.
    if matches!(state, State::Moving { .. }) && mochi.is_none() { Ok(()) } else { rested(tx, *thread) }
}

/// A conversation of the core before this one is here: its move goes on, if it was under way.
pub fn came_in(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.find::<Move>(thread)?.map_or(Ok(()), |it| go_on(tx, &it))
}

fn put(tx: &mut Tx, now: &Move) -> Result<()> {
    tx.put(now)?;
    if matches!(now.state, State::Moving { .. } | State::Confirming { .. }) {
        // It is listed where it goes, and nobody would come back to it here.
        snooze::end(tx, now.thread)?;
    }
    let shown = Some(now.state.clone());
    tx.edit(now.thread, |thread: &mut Thread| thread.machine_move = shown).map(drop)
}

/// Why nothing more can be said in a conversation: it left, or is leaving.
fn locked(thread: &Thread) -> Option<String> {
    match thread.machine_move.as_ref()? {
        State::Moved { target, .. } => Some(format!("This thread moved to {} and is read-only here", target.machine)),
        State::Moving { target } | State::Confirming { target, .. } => {
            Some(format!("This thread is moving to {}", target.machine))
        }
        _ => None,
    }
}

pub fn is_locked(thread: &Thread) -> bool {
    locked(thread).is_some()
}

/// Whether no turn may begin in a conversation: it left, or it goes somewhere first.
pub fn is_held(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(db.find::<Thread>(thread)?.is_some_and(|thread| is_locked(&thread) || thread.pending_move.is_some()))
}

/// For whoever would change it, or have its agent work.
pub fn refuse_locked(thread: &Thread) -> Result<()> {
    locked(thread).map_or(Ok(()), |why| Err(Error::Refused(why)))
}

/// For whoever would put it away. One that has left is a conversation like others, but for its agent.
pub fn refuse_leaving(thread: &Thread) -> Result<()> {
    if matches!(thread.machine_move, Some(State::Moved { .. })) { Ok(()) } else { refuse_locked(thread) }
}

/// A person goes on with a conversation here, so it does not leave.
pub fn drop_wish(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    match tx.find::<Move>(thread)? {
        Some(Move { request, .. }) => tell(tx, thread, &request, Event::Dropped),
        None => Ok(()),
    }
}

/// Somebody writes in it: it does not leave at the end of this turn.
pub fn said(tx: &mut Tx, thread: &Thread) -> Result<()> {
    // A mochi was told to go, whatever is said to it before.
    let is_waiting = thread.agent_session_id.is_none() && matches!(thread.machine_move, Some(State::Waiting { .. }));
    if is_waiting { drop_wish(tx, thread.id) } else { Ok(()) }
}

/// The same for what waits to be said.
pub fn queued(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(thread) = tx.find::<Thread>(thread)? else { return Ok(()) };
    refuse_locked(&thread)?;
    said(tx, &thread)
}

/// The first turn after a move begins: its agent is told of it ahead of what was said, which may be older.
pub fn begun(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let Some(notice) = tx.get::<Thread>(turn.thread_id)?.move_note else { return Ok(()) };
    let message = messages::opening(tx, turn.id)?;
    // A command of the agent has to come first: the next prompt says it.
    if messages::is_command(&messages::said(tx, message)?.0) {
        return Ok(());
    }
    let notice = api::to_value(&notice)?;
    messages::edit(tx, Place { message, index: 0 }, |part| {
        if let Part::Text(first) = part {
            first.more.insert(MOVED.into(), notice);
        }
    })?;
    tx.edit(turn.thread_id, |thread: &mut Thread| thread.move_note = None).map(drop)
}

/// A turn is over. What waits for the end of the last one goes before anything begins another.
pub fn rested(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    // The one above may be gone, and those that worked for it end after it.
    let Some(row) = tx.find::<Thread>(thread)? else { return Ok(()) };
    if project::rested(tx, &row)? {
        return Ok(());
    }
    // A mochi waits for those that work for it.
    if let Some(above) = row.parent_thread_id {
        return rested(tx, above);
    }
    let Some(Move { request, mochi, .. }) = tx.find::<Move>(thread)? else {
        return contacts::machines::rested(tx, thread);
    };
    let rests = if mochi.is_some() { at_work(tx, thread)?.is_none() } else { turns::is_free(tx, thread)? };
    if rests { tell(tx, thread, &request, Event::Rested) } else { Ok(()) }
}

/// Forgets a conversation that is gone for good.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.remove::<Move>(thread).map(drop)
}

/// Something happened to a move: writes where it stands now, then does what comes next. What is said of a request
/// that is no longer its own is about nothing.
fn tell(tx: &mut Tx, thread: ThreadId, request: &str, event: Event) -> Result<()> {
    let Some(before) = tx.find::<Move>(thread)?.filter(|it| it.request == request) else { return Ok(()) };
    let (state, step) = next(before.state.clone(), event);
    if step == Step::Forget {
        tx.remove::<Move>(thread)?;
        tx.edit(thread, |thread: &mut Thread| thread.machine_move = None)?;
        return before.mochi.map_or(Ok(()), |id| crate::mochis::consider(tx, id));
    }
    let mut now = Move { state, ..before.clone() };
    // One request makes one mochi, however often it is sent.
    if step == Step::Send && now.mochi.is_none() {
        now.request = token::id::<23>("tm_");
    }
    if now.state != before.state {
        let was_locked = is_locked(&tx.get(thread)?);
        put(tx, &now)?;
        tx.then(|app| app.stirred.ring());
        // The agent that waits for more has files open, and will hear nothing more.
        turns::review(tx, thread);
        if was_locked && !is_locked(&tx.get(thread)?) {
            goals::look(tx, thread)?;
            turns::pump(tx, thread)?;
            turns::read_letters(tx, thread)?;
            before.mochi.map_or(Ok(()), |id| crate::mochis::consider(tx, id))?;
        }
    }
    let Some(to) = target(&before.state).cloned() else { return Ok(()) };
    match step {
        Step::Send => tx.then(move |app| drop(host::task::spawn(send(app, now, false)))),
        Step::Ask => group::call(tx, &to.core_id)?,
        // Its files alone make nothing there, and may be sent again.
        Step::Discard if before.mochi.is_some() => {}
        Step::Discard => tx.then(move |app| {
            host::task::spawn(async move {
                discard(app, to.core_id, before.request).await;
                app.write(|tx| rested(tx, thread)).unwrap_or_else(|error| log!("{thread}: {error:?}"));
            });
        }),
        Step::Leave => {
            goals::pause(tx, thread)?;
            turns::stop_all(tx, thread)?;
            tx.edit(thread, |thread: &mut Thread| thread.wake = None)?;
            before.mochi.map_or(Ok(()), |id| crate::mochis::away::leave(tx, id, Some(&to.machine)))?;
        }
        Step::Nothing | Step::Forget => {}
    }
    Ok(())
}

/// The folder where the files of one move are put together, or taken apart.
fn scratch(app: &App, name: &str) -> PathBuf {
    app.dir.join("moves").join(token::hash(name))
}

/// Sends all of it, which makes nothing that anybody sees over there. Whoever looks on hears why it did not go.
async fn send(app: &'static App, now: Move, looks_on: bool) {
    let folder = scratch(app, &now.request);
    let sent = match (target(&now.state), now.mochi) {
        (None, _) => return,
        (Some(to), Some(id)) => match app.read(|view| group::member(view, &to.core_id)) {
            Ok(member) => mochis::hand_over(app, &now, id, &member).await,
            Err(error) => Err(error),
        },
        (Some(to), None) => sent::hand_over(app, now.thread, &now.request, to, &folder).await,
    };
    let _ = fs::remove_dir_all(&folder).await;
    let (thread, request, goes_alone) = (now.thread, now.request, now.mochi.is_some() && !looks_on);
    let told = app.write(|tx| {
        // What began here since then is not over there.
        let event = match sent.and_then(|()| settled(tx, thread)) {
            Ok(()) => Event::Held,
            // The memory of a mochi may learn more once its last turn is over. It goes after that.
            Err(_) if goes_alone && at_work(tx, thread)?.is_some() => Event::Restarted,
            Err(Error::Unavailable(why)) if goes_alone => return put_off(tx, thread, &request, &why),
            Err(error) => Event::Failed(error.problem().message),
        };
        tell(tx, thread, &request, event)
    });
    told.unwrap_or_else(|error| log!("{thread}: {error:?}"));
}

/// The machine of a mochi that goes by itself is off. It waits for that one, and says so once.
fn put_off(tx: &mut Tx, thread: ThreadId, request: &str, why: &str) -> Result<()> {
    tell(tx, thread, request, Event::Restarted)?;
    let Some(now) = tx.find::<Move>(thread)? else { return Ok(()) };
    let State::Waiting { target } = &now.state else { return Ok(()) };
    group::soon(tx, &target.core_id, LATER)?;
    if now.again.is_none() {
        let machine = &target.machine;
        let text = format!("Not moved yet: {why}. It goes once {machine} answers, unless the move is cancelled.");
        remark(tx, thread, Text { text, ..Text::default() })?;
    }
    tx.put(&Move { again: Some(tx.now + LATER), ..now })
}

/// Those that wait for the word of a machine.
fn confirming(db: &Db, core: &str) -> Result<Vec<Move>> {
    db.rows("WHERE core = ?1 AND state = 'confirming'", [core])
}

pub fn waits(db: &Db, core: &str) -> Result<bool> {
    Ok(!confirming(db, core)?.is_empty())
}

/// Those that could not go to a machine when they were to.
fn late(db: &Db, core: &str) -> Result<Vec<Move>> {
    let waiting = db.rows::<Move>("WHERE core = ?1 AND state = 'waiting'", [core])?;
    Ok(waiting.into_iter().filter(|now| now.again.is_some()).collect())
}

/// When the next of them tries again. One whose time has passed goes at the end of its turn.
pub fn again(tx: &Tx, core: &str) -> Result<Option<Time>> {
    Ok(late(tx, core)?.into_iter().filter_map(|now| now.again).filter(|at| *at > tx.now).min())
}

/// Asks a machine to publish what it was given, or whether it has already. What it refuses or publishes is the end of
/// it, and anything else says nothing: it may have done it.
pub async fn confirm(app: &'static App, member: &Member) -> Result<()> {
    let core = &member.card.core_id;
    let mut silent = None;
    for now in app.read(|view| confirming(view, core))? {
        // One question at a time: the next one may be needless.
        let _alone = app.repositories.lock(scratch(app, &now.request)).await;
        if !app.read(|view| confirming(view, core))?.iter().any(|it| it.request == now.request) {
            continue;
        }
        let said = match now.mochi {
            Some(id) => mochis::publish(app, &now, id, member).await,
            None => sent::publish(app, &now, member).await,
        };
        let event = said.unwrap_or_else(|error| Event::Silent(error.problem().message));
        if let Event::Silent(why) = &event {
            silent = Some(why.clone());
        }
        app.write(|tx| tell(tx, now.thread, &now.request, event))?;
    }
    app.write(|tx| late(tx, core)?.into_iter().try_for_each(|now| rested(tx, now.thread)))?;
    silent.map_or(Ok(()), |why| Err(Error::Unavailable(why)))
}

/// Where a message carries it.
const MOVED: &str = "moved";

/// What the agent is told ahead of the message at `seq`.
pub fn note(db: &Db, seq: i64) -> Result<String> {
    let moved = format!("SELECT head -> '{MOVED}' FROM parts WHERE message = ?1 AND idx = 0");
    let moved = db.one::<Option<String>>(&moved, [seq])?.flatten();
    Ok(moved.map(|moved| serde_json::from_str::<Notice>(&moved)).transpose()?.map_or_else(String::new, |it| it.note))
}
