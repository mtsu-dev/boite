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
mod mochis;
mod nests;
mod offer;
pub mod parcel;
mod project;
mod sent;
mod state;
mod work;

pub use arrivals::{expire, hear};
pub use former::{Former, answered, take_over};
pub use mochis::leaving_of as leaving;
pub use nests::{files, hear as hear_mochi};
pub use offer::{Answer, Asked};

use crate::{
    App, agent, drafts,
    error::{Error, Result, log, refuse},
    goals,
    group::{self, Member},
    messages::{self, Place},
    router::Routes,
    store::{Db, Row, Tx},
    threads, token, turns,
};
use api::{
    DONE, Done, Json, MochiId, ThreadId, Time,
    messages::Part,
    moves::{Cancel, Link, MachineMove, Machines, Notice, Propose, ProposeParams, Target, ToMachine, ToMachineParams},
    projects::{Project, ProjectKind},
    threads::{Thread, ThreadParams},
    turns::Turn,
};
use sent::{ask, hand_over, history, machines};
use serde::{Deserialize, Serialize};
use state::{Event, State, Step, next};
use std::{path::PathBuf, time::Duration};
use tokio::fs;

/// How long another machine has for work on a whole repository.
const WORK: Duration = Duration::from_secs(110);
const DOOR_CLOSED: &str = "groupThreads is off on this machine";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Move {
    thread: ThreadId,
    /// Nobody chose yet where one goes that is only proposed.
    to: Option<Target>,
    /// What the other machine knows it by: another one each time it is sent.
    request: String,
    state: State,
    /// The mochi whose conversation it is: it goes as a whole.
    #[serde(default)]
    mochi: Option<MochiId>,
    #[serde(default)]
    at: Time,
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
    routes.write::<ToMachine>(to_machine);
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
        for Move { thread, request, .. } in tx.rows::<Move>("WHERE id IN (SELECT id FROM threads)", [])? {
            tell(tx, thread, &request, Event::Restarted)?;
            rested(tx, thread)?;
        }
        for thread in tx.rows::<Thread>("WHERE data ->> 'pendingMove' IS NOT NULL", [])? {
            project::rested(tx, &thread)?;
        }
        arrivals::recover(tx)
    })
}

/// What a person sees of it.
fn shown(Move { to, state, .. }: Move) -> Option<MachineMove> {
    let is = match (state, to) {
        (State::Proposed { reason }, _) => MachineMove::Proposed { reason },
        (_, None) => return None,
        (State::Waiting, Some(target)) => MachineMove::Waiting { target },
        (State::Sending, Some(target)) => MachineMove::Moving { target },
        (State::Confirming { reason }, Some(target)) => MachineMove::Confirming { target, reason },
        (State::Failed { reason }, Some(target)) => MachineMove::Failed { target, reason },
        (State::Moved { thread }, Some(target)) => MachineMove::Moved { target, thread },
    };
    Some(is)
}

fn put(tx: &mut Tx, now: &Move) -> Result<()> {
    tx.put(now)?;
    let shown = shown(now.clone());
    tx.edit(now.thread, |thread: &mut Thread| thread.machine_move = shown).map(drop)
}

/// Why nothing more can be said in a conversation: it left, or is leaving.
fn locked(thread: &Thread) -> Option<String> {
    match thread.machine_move.as_ref()? {
        MachineMove::Moved { target, .. } => {
            Some(format!("This thread moved to {} and is read-only here", target.machine))
        }
        MachineMove::Moving { target } | MachineMove::Confirming { target, .. } => {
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
    if matches!(thread.machine_move, Some(MachineMove::Moved { .. })) { Ok(()) } else { refuse_locked(thread) }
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
    let is_waiting =
        thread.agent_session_id.is_none() && matches!(thread.machine_move, Some(MachineMove::Waiting { .. }));
    if is_waiting { drop_wish(tx, thread.id) } else { Ok(()) }
}

/// The first turn after a move begins: its agent is told of it ahead of what was said, which may be older.
pub fn begun(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let Some(notice) = tx.get::<Thread>(turn.thread_id)?.move_note else { return Ok(()) };
    let message = messages::opening(tx, turn.id)?;
    // A command of the agent has to come first: the next prompt says it.
    if messages::said(tx, message)?.0.starts_with('/') {
        return Ok(());
    }
    let notice = serde_json::to_value(notice)?;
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
    match tx.find::<Move>(thread)? {
        Some(Move { request, mochi: Some(_), .. }) if mochis::at_work(tx, thread)?.is_none() => {
            tell(tx, thread, &request, Event::Rested)
        }
        Some(Move { request, mochi: None, .. }) if turns::is_free(tx, thread)? => {
            tell(tx, thread, &request, Event::Rested)
        }
        _ => Ok(()),
    }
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
        now.request = String::from_utf8_lossy(&api::random::<23>("tm_")).into();
    }
    if now.state != before.state {
        let was_locked = is_locked(&tx.get(thread)?);
        put(tx, &now)?;
        // The agent that waits for more has files open, and will hear nothing more.
        turns::review(tx, thread);
        if was_locked && !is_locked(&tx.get(thread)?) {
            goals::look(tx, thread)?;
            turns::pump(tx, thread)?;
            turns::read_letters(tx, thread)?;
            before.mochi.map_or(Ok(()), |id| crate::mochis::consider(tx, id))?;
        }
    }
    let Some(to) = before.to else { return Ok(()) };
    match step {
        Step::Send => tx.then(move |app| drop(tokio::spawn(send(app, now, to)))),
        Step::Ask => group::call(tx, &to.core_id)?,
        // Its files alone make nothing there, and may be sent again.
        Step::Discard if before.mochi.is_some() => {}
        Step::Discard => tx.then(move |app| drop(tokio::spawn(discard(app, to.core_id, before.request)))),
        Step::Leave => {
            goals::pause(tx, thread)?;
            turns::stop_all(tx, thread)?;
            tx.edit(thread, |thread: &mut Thread| thread.wake = None)?;
            before.mochi.map_or(Ok(()), |id| crate::mochis::away::leave(tx, id, &to.machine))?;
        }
        Step::Nothing | Step::Forget => {}
    }
    Ok(())
}

/// A conversation that can go, and its project.
fn source(db: &Db, thread: ThreadId) -> Result<(Thread, Project)> {
    let thread = db.get::<Thread>(thread)?;
    if thread.pending_move.is_some() {
        refuse!("Cancel the move to another project before moving this thread to another machine");
    }
    let is_own = thread.agent_session_id.is_none() && thread.parent_thread_id.is_none() && thread.council_id.is_none();
    let Some(project) = thread.project_id.filter(|_| is_own && !thread.archived && !thread.incognito) else {
        refuse!("Only an active project conversation can move between machines");
    };
    let project = db.get::<Project>(project)?;
    if project.kind == Some(ProjectKind::Drafts) {
        refuse!("This conversation has no available project to move");
    }
    Ok((thread, project))
}

/// Refuses to go while something would be left behind.
fn settled(db: &Tx, thread: ThreadId) -> Result<()> {
    if drafts::waits(db, thread)? {
        refuse!("Send or clear the queued messages before moving this thread");
    }
    for id in threads::family(db, thread)? {
        if db.one::<i64>("SELECT 1 FROM terminals WHERE thread = ?1", [id])?.is_some() {
            refuse!("Close the open terminals before moving this thread");
        }
        let runs = "SELECT 1 FROM workflows WHERE thread = ?1 AND state IN ('running', 'paused')";
        if agent::goes_on(db, &db.get(id)?)?.is_some() || db.one::<i64>(runs, [id])?.is_some() {
            refuse!("Stop the background work, subagents or other move before moving this thread");
        }
    }
    Ok(())
}

fn to_machine(tx: &mut Tx, asked: ToMachineParams) -> Result<Json<Thread>> {
    let ToMachineParams { thread_id: id, core_id, project_id } = asked;
    let machine = group::member(tx, &core_id)?.card.name;
    if core_id == tx.app.keys.id || project_id.is_empty() || project_id.len() > 160 {
        refuse!("coreId: pick another machine of this group, and a project there");
    }
    let before = tx.find::<Move>(id)?;
    let is_same = |to: &Target| (&to.core_id, &to.project_id) == (&core_id, &project_id);
    if let Some(Move { state: State::Confirming { .. }, to: Some(to), .. }) = &before
        && is_same(to)
    {
        group::call(tx, &core_id)?;
        return threads::edit(tx, id, |_| {});
    }
    let (thread, _) = source(tx, id)?;
    refuse_locked(&thread)?;
    if drafts::waits(tx, id)? {
        refuse!("Send or clear the queued messages before moving this thread");
    }
    let to = Some(Target { core_id, machine, project_id, project: String::new() });
    put(tx, &Move { thread: id, to, request: String::new(), state: State::Waiting, mochi: None, at: tx.now })?;
    rested(tx, id)?;
    threads::edit(tx, id, |_| {})
}

fn propose(tx: &mut Tx, ProposeParams { thread_id: id, reason }: ProposeParams) -> Result<Done> {
    let reason = reason.trim().to_string();
    if reason.is_empty() || offer::length(&reason) > 500 {
        return Err(Error::Invalid("reason: expected 1 to 500 characters".into()));
    }
    let (thread, _) = source(tx, id)?;
    refuse_locked(&thread)?;
    if matches!(thread.machine_move, Some(MachineMove::Waiting { .. })) {
        refuse!("The owner already chose a destination");
    }
    let state = State::Proposed { reason };
    put(tx, &Move { thread: id, to: None, request: String::new(), state, mochi: None, at: tx.now })?;
    Ok(DONE)
}

/// Tells a machine to forget what it was sent. It does so by itself in the end.
async fn discard(app: &'static App, core: String, request: String) {
    let member = app.read(|view| group::member(view, &core));
    if let Ok(member) = member {
        let _ = ask(app, &member, &Asked::Discard { id: request }).await;
    }
}

/// The folder where the files of one move are put together, or taken apart.
fn scratch(app: &App, name: &str) -> PathBuf {
    app.dir.join("moves").join(token::hash(name))
}

async fn send(app: &'static App, now: Move, to: Target) {
    let folder = scratch(app, &now.request);
    let sent = match now.mochi {
        Some(_) => mochis::hand_over(app, &now, &to).await,
        None => hand_over(app, now.thread, &now.request, to, &folder).await,
    };
    let Move { thread, request, .. } = now;
    let _ = fs::remove_dir_all(&folder).await;
    let told = app.write(|tx| {
        // What began here since then is not over there.
        let event = match sent.and_then(|()| settled(tx, thread)) {
            Ok(()) => Event::Held,
            Err(error) => Event::Failed(error.problem().message),
        };
        tell(tx, thread, &request, event)
    });
    told.unwrap_or_else(|error| log!("{thread}: {error:?}"));
}

/// Those that wait for the word of a machine.
fn confirming(db: &Db, core: &str) -> Result<Vec<Move>> {
    db.rows("WHERE core = ?1 AND state = 'confirming'", [core])
}

pub fn waits(db: &Db, core: &str) -> Result<bool> {
    Ok(!confirming(db, core)?.is_empty())
}

/// Asks a machine to publish what it was given, or whether it has already. Whatever it says is the end of it, and
/// anything else says nothing: it may have done it.
pub async fn confirm(app: &'static App, member: &Member) -> Result<()> {
    let mut silent = None;
    for now in app.read(|view| confirming(view, &member.card.core_id))? {
        if now.mochi.is_some() {
            silent = mochis::ask(app, member, &now).await?.or(silent);
            continue;
        }
        let Move { thread, request, to, .. } = now;
        let answer = ask(app, member, &Asked::Activate { id: request.clone() }).await;
        let event = match answer {
            Ok(Answer::Thread { thread }) if to.is_some_and(|to| to.project_id == thread.project_id) => {
                Event::Published(Link { machine: Some(member.card.name.clone()), ..thread })
            }
            Ok(Answer::Refused { refused }) => Event::Refused(refused),
            Ok(_) => Event::Silent("The destination has not confirmed the move yet".into()),
            Err(error) => Event::Silent(error.problem().message),
        };
        if let Event::Silent(why) = &event {
            silent = Some(why.clone());
        }
        app.write(|tx| tell(tx, thread, &request, event))?;
    }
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
