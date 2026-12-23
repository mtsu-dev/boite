//! Children that work on another machine of the group.
//!
//! Such a child is a conversation of its machine, with the accounts, the settings and the limits there. Each side keeps
//! one row of it: [`Away`] where its parent is, with what that machine last said of it, and [`Guest`] where it works,
//! with whom it works for. The rest of a team asks [`of`] or [`Parent`](super::Parent), and does not care.
//!
//! What one side asks and the other has to answer now goes [there]. What can wait stays in the rows, and goes on a
//! [visit](crate::group::visit) with the [news]. The other machine is believed only about the children that it has.

pub mod folders;
pub mod former;
pub mod here;
mod machines;
pub mod news;
pub mod steps;
pub mod there;
pub mod threads;
pub mod wire;

pub use machines::{Wish, ask, called, dashed, named, unread};

use crate::{
    error::{Error, Result, refuse},
    goals,
    group::{self, Member},
    projects,
    settings::settings,
    store::{Db, Row, Tx, View},
    threads as conversations,
    timers::{self, Timer},
    workflows,
};
use api::{
    Json, ThreadId, Time, TurnId,
    team::{Child, FolderState, Machine, Need, ResultRef},
    threads::{Asking, Thread, ThreadStatus, Working},
    turns::TurnStatus,
};
use serde::{Deserialize, Serialize};
use wire::State;

/// The heaviest a child can be as its machine says it, in bytes.
const LARGEST: usize = 128 << 10;
/// What a machine answers whose owner does not want any of this.
pub const OFF: &str = "groupThreads is off on this machine";

/// A child that works on another machine, where its parent is.
#[derive(Clone, Serialize, Deserialize)]
pub struct Away {
    /// Its parent, and the request that asked for it.
    id: String,
    pub parent: ThreadId,
    pub request: String,
    /// What was asked in short: the same request again asks for the same.
    print: String,
    /// The core of its machine, and the name of that.
    pub machine: String,
    pub name: String,
    /// Not known before its machine answered, or said it in its news.
    pub child: Option<ThreadId>,
    pub task: String,
    pub title: String,
    pub profile: String,
    pub state: Option<State>,
    /// When its machine saw that, by the clock there.
    at: i64,
    made: Time,
    /// The number of what its parent last asked of it. Its machine never does anything after what came later.
    seq: i64,
    /// A stop that its machine does not know of yet.
    stop: Option<Halt>,
    /// The step of a workflow that it does: its run hears of it, and its parent only what it says by itself.
    #[serde(flatten)]
    pub work: Option<steps::Work>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Halt {
    seq: i64,
    /// Its parent stopped all it had, and needs not hear that it did.
    silent: bool,
    /// Its parent is put away, and so is the child.
    retire: bool,
}

impl Row for Away {
    const TABLE: &'static str = "away";
    const NAME: &'static str = "subagent on another machine";
    type Id = String;

    fn id(&self) -> String {
        self.id.clone()
    }
}

/// A child that works here, for a parent on another machine.
#[derive(Clone, Serialize, Deserialize)]
pub struct Guest {
    pub id: ThreadId,
    pub parent: ThreadId,
    request: String,
    print: String,
    pub machine: String,
    pub name: String,
    pub title: String,
    pub project_id: String,
    pub project: String,
    /// The number of the last stop that was applied, and when the last silent one was.
    stop: i64,
    pub silent: Option<Time>,
    /// When it last changed, and up to when its parent knows.
    at: i64,
    told: i64,
    /// It was deleted, which is the last thing to say.
    gone: bool,
    /// It does a step of a workflow there, and the last stop of that with the turn it ended.
    #[serde(default)]
    workflow: bool,
    #[serde(default)]
    ended: Option<(i64, TurnId)>,
}

impl Row for Guest {
    const TABLE: &'static str = "guests";
    const NAME: &'static str = "subagent of another machine";
    type Id = ThreadId;

    fn id(&self) -> ThreadId {
        self.id
    }
}

/// A number after all those before it, close to the time.
fn next(now: Time, last: i64) -> i64 {
    now.0.max(last + 1)
}

/// The child of `root` that has this name and works elsewhere.
pub fn of(db: &Db, root: ThreadId, child: ThreadId) -> Result<Option<Away>> {
    Ok(db.rows::<Away>("WHERE parent = ?1 AND child = ?2", (root, child))?.pop())
}

/// All those of `root` that their machines said something of, as conversations like the others. The steps of a workflow
/// are seen in its run.
pub fn children(db: &Db, root: ThreadId) -> Result<Vec<Thread>> {
    let known = db.rows::<Away>("WHERE parent = ?1 AND child IS NOT NULL ORDER BY rowid", [root])?;
    let known = known.iter().filter(|away| away.work.is_none());
    let threads = known.filter_map(Away::thread).collect::<Result<Vec<_>>>()?;
    Ok(threads.into_iter().filter(|thread| !thread.archived).collect())
}

/// The parent of a child here that is on another machine.
pub fn guest(db: &Db, child: ThreadId) -> Result<Option<Guest>> {
    Ok(db.find::<Guest>(child)?.filter(|guest| !guest.gone))
}

impl Away {
    pub fn thread(&self) -> Option<Result<Thread>> {
        self.state.as_ref().map(|state| Ok(state.thread.read()?))
    }

    /// What its parent sees of it, as of any other.
    pub fn shown(&self) -> Result<Child> {
        let (Some(state), Some(Ok(thread))) = (self.state.clone(), self.thread()) else {
            return Err(Error::Unavailable(format!("{} did not say yet how this subagent stands.", self.name)));
        };
        let over = state.last_turn.as_ref().filter(|_| !super::is_at_work(&thread));
        let result_ref = over.map(|turn| ResultRef { agent_id: thread.id, turn_id: turn.id });
        Ok(Child {
            thread: state.thread,
            profile_id: self.profile.clone(),
            task: self.task.clone(),
            result: state.result.filter(|_| over.is_some()),
            settlement: super::settlement(state.last_turn.is_some(), over.is_some()),
            result_ref,
            needs_input: state.needs_input,
            worktree: state.worktree,
            last_turn: state.last_turn,
            machine: Some(self.at()),
        })
    }

    fn at(&self) -> Machine {
        Machine { core_id: self.machine.clone(), name: self.name.clone() }
    }

    fn member(&self, db: &Db) -> Result<Member> {
        group::member(db, &self.machine).map_err(|_| {
            Error::Refused(format!("{} is no longer in this group; this subagent is out of reach", self.name))
        })
    }
}

/// What the row of a parent says of its children elsewhere, which no client can see for itself: those that work, and
/// those that ask something.
pub fn summed(db: &Db, root: ThreadId) -> Result<(Option<Working>, Vec<Asking>)> {
    let mut sum = Working::default();
    let mut asking = vec![];
    for away in db.rows::<Away>("WHERE parent = ?1 AND child IS NOT NULL ORDER BY rowid", [root])? {
        let Some(thread) = away.thread().transpose()?.filter(|thread| !thread.archived) else { continue };
        let needs = away.state.as_ref().map(|state| &*state.needs_input).unwrap_or_default();
        if needs.iter().any(|need| matches!(need, Need::Question { .. })) {
            asking.push(Asking { thread_id: thread.id, title: thread.title.clone(), machine: Some(away.at()) });
        }
        if away.work.is_some() {
            continue;
        }
        let works = super::is_at_work(&thread);
        let since = if works { thread.running_since } else { None };
        sum.count += u32::from(works);
        sum.asking += u32::from(!needs.is_empty());
        sum.since = sum.since.into_iter().chain(since).min();
    }
    Ok(((sum.count + sum.asking > 0).then_some(sum), asking))
}

/// What a child here and those who look at it have to know changed: its parent elsewhere will hear of it.
pub fn stir(tx: &mut Tx, child: ThreadId) -> Result<()> {
    let Some(guest) = tx.find::<Guest>(child)? else { return Ok(()) };
    let at = next(tx.now, guest.at);
    group::call(tx, &guest.machine)?;
    tx.put(&Guest { at, ..guest })
}

/// A conversation leaves this machine for good, or comes back from being deleted without its parent.
pub fn removed(tx: &mut Tx, id: ThreadId) -> Result<()> {
    if let Some(guest) = tx.find::<Guest>(id)? {
        tx.put(&Guest { gone: true, ..guest })?;
        stir(tx, id)?;
    }
    retire(tx, id)
}

/// Its children elsewhere go with a parent that is put away. One whose machine did not say yet that it is there goes
/// once it does.
pub fn retire(tx: &mut Tx, root: ThreadId) -> Result<()> {
    for away in tx.rows::<Away>("WHERE parent = ?1", [root])? {
        halt(tx, away, true, true)?;
    }
    Ok(())
}

/// Nothing of a parent stays but the names of the children that have yet to hear of it.
pub fn forget(tx: &mut Tx, root: ThreadId) -> Result<()> {
    tx.execute("DELETE FROM away WHERE parent = ?1 AND data ->> 'stop' IS NULL", [root])?;
    let empty = "UPDATE away SET data = json_set(data, '$.task', '', '$.title', '', '$.state', NULL) WHERE parent = ?1";
    tx.execute(empty, [root]).map(drop)
}

/// Stops a child elsewhere, as soon as its machine hears of it.
pub fn stop(tx: &mut Tx, away: Away, silent: bool) -> Result<()> {
    halt(tx, away, silent, false)
}

/// Stops all those of a parent, and says how many were at work as far as anybody knows here. The steps of a workflow go
/// with its run.
pub fn stop_all(tx: &mut Tx, root: ThreadId) -> Result<u32> {
    let mut stopped = 0;
    for away in tx.rows::<Away>("WHERE parent = ?1", [root])?.into_iter().filter(|away| away.work.is_none()) {
        let works = away.thread().transpose()?.is_some_and(|thread| super::is_at_work(&thread));
        stopped += u32::from(works);
        stop(tx, away, true)?;
    }
    Ok(stopped)
}

fn halt(tx: &mut Tx, away: Away, silent: bool, retire: bool) -> Result<()> {
    let seq = next(tx.now, away.seq);
    let stop = match away.stop {
        Some(before) => Halt { seq, silent: silent && before.silent, retire: retire || before.retire },
        None => Halt { seq, silent, retire },
    };
    group::call(tx, &away.machine)?;
    tx.put(&Away { seq, stop: Some(stop), ..away })
}

/// What a machine says of a child that it has, in its answer to a start or in its news.
fn hear(tx: &mut Tx, from: &Member, away: Away, child: ThreadId, at: i64, state: Option<State>) -> Result<Away> {
    let name = &from.card.name;
    if away.child.is_none() {
        let is_known = "SELECT 1 FROM threads WHERE id = ?1 UNION ALL SELECT 1 FROM away WHERE child = ?1";
        if tx.one::<i64>(is_known, [child])?.is_some() {
            refuse!("{name} says that {child} is new, which is another conversation");
        }
        // It was stopped before anybody knew it was there.
        away.stop.map_or(Ok(()), |_| group::call(tx, &away.machine))?;
    }
    let (state, at) = match state.filter(|_| at >= away.at) {
        Some(state) => (Some(checked(name, away.parent, child, state)?), at),
        None => (away.state.clone(), away.at),
    };
    let away = Away { child: Some(child), name: name.clone(), state, at, ..away };
    tx.put(&away)?;
    if away.work.is_some() {
        workflows::there::heard(tx, &away)?;
    }
    Ok(away)
}

/// A child as its row would be here, if what its machine says of it makes sense.
fn checked(machine: &str, parent: ThreadId, child: ThreadId, state: State) -> Result<State> {
    let thread = Thread { parent_thread_id: Some(parent), load: None, progress: None, ..state.thread.read()? };
    let is_its_own = state.last_turn.as_ref().is_none_or(|turn| turn.thread_id == child);
    if thread.id != child || !is_its_own || serde_json::to_string(&state)?.len() > LARGEST {
        refuse!("{machine} says of {child} what cannot be");
    }
    Ok(State { thread: conversations::updated(&serde_json::to_string(&thread)?, None).0, ..state })
}

/// Something of a child elsewhere changed: its parent shows it, and may go on.
fn moved(tx: &mut Tx, root: ThreadId) -> Result<()> {
    if tx.find::<Thread>(root)?.is_none() {
        return Ok(());
    }
    super::count(tx, root)?;
    super::changed(tx, root);
    goals::look(tx, root)
}

/// A machine left the group. What its children were at is lost to their parents here, and nobody there waits for those
/// that work here.
pub fn settle(tx: &mut Tx) -> Result<()> {
    for away in tx.rows::<Away>("", [])? {
        let works = away.thread().transpose()?.is_some_and(|thread| super::is_at_work(&thread));
        if (works || away.stop.is_some()) && group::member(tx, &away.machine).is_err() {
            let root = away.parent;
            let why = format!("{} left the group while it worked.", away.name);
            let state = away.state.clone().map(|state| cut(tx.now, state, &why)).transpose()?;
            let away = Away { state, stop: None, ..away };
            tx.put(&away)?;
            workflows::there::lost(tx, &away, &why)?;
            moved(tx, root)?;
        }
    }
    for guest in tx.rows::<Guest>("WHERE waits", [])? {
        if group::member(tx, &guest.machine).is_err() {
            tx.put(&Guest { told: guest.at, ..guest })?;
        }
    }
    Ok(())
}

/// A child that nobody hears of any more, at the last that was heard.
fn cut(now: Time, state: State, why: &str) -> Result<State> {
    let mut thread = state.thread.read()?;
    (thread.status, thread.running_since) = (ThreadStatus::Idle, None);
    (thread.retry, thread.background_wait, thread.open_questions) = (None, None, 0);
    let last_turn = state.last_turn.map(|mut turn| {
        if turn.finished_at.is_none() {
            (turn.status, turn.finished_at) = (TurnStatus::Stopped, Some(now));
            turn.error = Some(why.into());
        }
        turn
    });
    Ok(State { thread: Json::new(&thread), last_turn, needs_input: vec![], ..state })
}

/// Refuses a machine that may not have anything done here, by the word of the owner of this one.
fn admit(db: &Db, from: &Member) -> Result<()> {
    if !settings(db)?.group_threads {
        refuse!("{OFF}");
    }
    group::member(db, &from.card.core_id).map(drop)
}

/// How a child here stands, as its parent elsewhere is to see it.
fn state(view: &View, guest: &Guest) -> Result<State> {
    let thread = view.get::<Thread>(guest.id)?;
    let Child { thread: row, last_turn, result, needs_input, mut worktree, .. } = super::view::member(view, &thread)?;
    let project = projects::of(view, &thread)?.map(|project| project.name);
    if let (Some(own), Some(turn)) = (&mut worktree, &last_turn)
        && own.state == FolderState::Kept
        && timers::waits(view, &Timer::Result(turn.id))?
    {
        // Nobody looked yet at what the turn left there.
        own.state = FolderState::Active;
    }
    let restarting = thread.retry.is_some() && last_turn.as_ref().is_some_and(|turn| turn.finished_at.is_some());
    let workflow_stop = steps::ended(view, guest)?;
    let reports_watch_changes = true;
    Ok(State {
        thread: row,
        last_turn,
        result,
        needs_input,
        worktree,
        project,
        reports_watch_changes,
        restarting,
        workflow_stop,
    })
}
