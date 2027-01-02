//! A routine whose moment came, by the clock or because its person says so, and how it went.

use super::{arm, forget, has_full_access, is_spent, key, of, of_key};
use crate::{
    App,
    error::{Result, refuse},
    mochis::{
        Mochi, apart, checks,
        facts::{self, Fact},
        pass, schedule, wakes,
    },
    moves,
    store::{Db, Document, Tx},
    team, threads,
    timers::{self, Timer},
    turns,
};
use api::{
    MochiId, RoutineId, TurnId,
    mochis::{Began, Standing},
    routines::{Outcome, Routine, RunParams, Schedule},
    threads::Thread,
    turns::{Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The check of a routine runs. A core that ends first leaves it to the next one.
#[derive(Default, Serialize, Deserialize)]
struct Looks(bool);

impl Document for Looks {
    const NAME: &'static str = "routine-looks";
    type Id = RoutineId;
}

/// The mark of what a mochi had read of a check, while it was not told yet what that one found since.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Read {
    check: Option<String>,
    print: Option<String>,
}

impl Document for Read {
    const NAME: &'static str = "routine-read";
    type Id = RoutineId;
}

/// How long the routines of a mochi that is on its way to another machine wait.
const LEAVING: Duration = Duration::from_secs(60);

/// Now, because its person asks: neither a pause nor a budget holds it.
pub fn run(tx: &mut Tx, asked: RunParams) -> Result<Began> {
    if let Some(turn_id) = turns::made::<TurnId>(tx, Some(&asked.request_id))? {
        return Ok(Began { turn_id });
    }
    let routine = tx.get::<Routine>(asked.routine_id)?;
    let mochi = tx.get::<Mochi>(routine.agent_id)?;
    let name = mochi.name();
    if mochi.profile.own.status == Standing::Archived {
        refuse!({ "says": "mochi-archived", "name": name }, "routine: {name} is archived");
    }
    if moves::leaving(tx, mochi.thread())?.is_some() {
        refuse!(
            { "says": "routine-moving", "name": name, "threadId": mochi.thread(), "field": "routineId", "reason": "moving" },
            "{name} is moving to another machine; run it there once it arrives"
        );
    }
    let turn_id = if routine.apart == Some(true) {
        if still_runs(tx, &routine)? {
            refuse!(
                { "says": "routine-running", "name": routine.name },
                "routine: a pass of {} still runs; run it again once it ends", routine.name
            );
        }
        let ready = pass::ready(tx, &mochi)?;
        apart::begin(tx, &mochi, &routine, None, ready)?.id
    } else {
        if threads::is_busy(tx, mochi.thread())? {
            refuse!({ "says": "routine-busy", "name": name }, "{name} is at work; run the routine once it is free");
        }
        wakes::begin(tx, &mochi, Some(&routine))?
    };
    let now = tx.now;
    tx.edit(routine.id, |routine: &mut Routine| {
        routine.last_outcome = None;
        // The only date of one is still to come: with this one it would be over.
        if !matches!(routine.schedule, Schedule::Once { .. }) || is_spent(routine) {
            routine.last_scheduled_at = Some(now);
        }
    })?;
    turns::remember(tx, Some(&asked.request_id), turn_id)?;
    Ok(Began { turn_id })
}

/// Its moment came: the next one is set first, whatever becomes of this one.
pub fn due(tx: &mut Tx, id: RoutineId) -> Result<()> {
    let Some(before) = tx.find::<Routine>(id)? else { return Ok(()) };
    if is_spent(&before) {
        return forget(tx, &before);
    }
    if !before.enabled || before.next_at.is_none() {
        return Ok(());
    }
    let mochi = tx.get::<Mochi>(before.agent_id)?;
    if moves::leaving(tx, mochi.thread())?.is_some() {
        // It goes with its mochi, or comes here if that one stays.
        return timers::set(tx, &Timer::Routine(id), tx.now + LEAVING);
    }
    let now = tx.now;
    let routine = tx.edit(id, |routine: &mut Routine| {
        // Its card says when it ran, which is later than planned where the machine was asleep.
        routine.last_scheduled_at = Some(now);
        routine.next_at = schedule::next(&routine.schedule, now);
        // How the last one went says nothing of this one, which may have to wait.
        routine.last_outcome = None;
    })?;
    arm(tx, &routine)?;
    if still_runs(tx, &routine)? {
        return Ok(());
    }
    if is_held(tx, &mochi, &routine)? {
        return came_to(tx, id, Outcome::Skipped);
    }
    if routine.check.is_some() {
        Looks(true).put(tx, id)?;
        tx.then(move |app| drop(host::task::spawn(checks::look(app, id))));
        return Ok(());
    }
    if routine.apart == Some(true) {
        return apart::due(tx, &mochi, &routine, None);
    }
    let hint = quiet_run_hint(&mochi, &routine);
    wake(tx, &routine, format!("{}{hint}", routine.prompt), false)
}

/// Whether nothing may run for a mochi now. What was due then is skipped.
fn is_held(tx: &mut Tx, mochi: &Mochi, routine: &Routine) -> Result<bool> {
    let thread = tx.get::<Thread>(mochi.thread())?;
    let is_off = tx.app.providers.get(&thread.provider_id).is_ok_and(|provider| provider.is_off());
    // A pass is one of its team.
    let is_paused = routine.apart == Some(true) && team::paused(tx, thread.id)?.is_some();
    if !wakes::is_awake(tx, mochi)? || is_off || is_paused {
        return Ok(true);
    }
    let is_spent = wakes::is_spent(tx, mochi)?;
    if is_spent {
        wakes::say_spent(tx, mochi, &format!("Routine · {}", routine.name))?;
    }
    Ok(is_spent)
}

/// What was due and waits for its mochi to be free is skipped too, once nothing may run for that one.
pub fn let_go(tx: &mut Tx, mochi: &Mochi) -> Result<()> {
    if tx.find::<Thread>(mochi.thread())?.is_none() {
        return Ok(());
    }
    for fact in facts::of(tx, "mochi = ?1 AND turn IS NULL AND substr(key, 1, 8) = 'routine:'", mochi.profile.id)? {
        let Some(routine) = of_key(&fact.key).map(|id| tx.find::<Routine>(id)).transpose()?.flatten() else { continue };
        if is_held(tx, mochi, &routine)? {
            facts::untell(tx, mochi.profile.id, &fact.key)?;
            missed(tx, routine.id, Outcome::Skipped)?;
        }
    }
    Ok(())
}

/// Nothing was told of what a check found: it is news again the next time, and what its mochi read before is not.
pub fn missed(tx: &mut Tx, id: RoutineId, outcome: Outcome) -> Result<()> {
    let read = Read::of(tx, id)?;
    Read::forget(tx, id)?;
    tx.edit(id, |routine: &mut Routine| {
        routine.check_seen = read.print.filter(|_| read.check == routine.check);
        routine.last_outcome = Some(outcome);
    })
    .map(drop)
}

pub fn forget_read(tx: &mut Tx, id: RoutineId) -> Result<()> {
    Read::forget(tx, id)
}

fn still_runs(db: &Db, routine: &Routine) -> Result<bool> {
    let last = routine.last_turn_id.map(|turn| db.find::<Turn>(turn)).transpose()?.flatten();
    Ok(last.is_some_and(|turn| matches!(turn.status, TurnStatus::Queued | TurnStatus::Running)))
}

fn wake(tx: &mut Tx, routine: &Routine, text: String, needs: bool) -> Result<()> {
    facts::tell(tx, routine.agent_id, Fact { key: key(routine.id), text, needs, ..Fact::default() })
}

fn came_to(tx: &mut Tx, id: RoutineId, outcome: Outcome) -> Result<()> {
    tx.edit(id, |routine: &mut Routine| routine.last_outcome = Some(outcome)).map(drop)
}

/// The core starts: the checks that the last one did not see the end of run again.
pub fn start(app: &'static App) -> Result<()> {
    let cut = app.read(|view| Looks::ids(view))?;
    cut.into_iter().for_each(|id| drop(host::task::spawn(checks::look(app, id))));
    Ok(())
}

/// The check of a routine is over: it printed nothing new, or something to wake for. `None` if it has none any more.
/// What a command printed says nothing of another that took its place meanwhile, which runs in its turn if the routine
/// still may.
pub fn looked(tx: &mut Tx, id: RoutineId, found: Option<(&str, &checks::Found)>) -> Result<()> {
    let routine = tx.find::<Routine>(id)?;
    let now = routine.as_ref().and_then(|routine| routine.check.as_deref());
    if let Some(routine) = routine.as_ref().filter(|_| now.zip(found).is_some_and(|(now, (ran, _))| now != ran)) {
        let mochi = tx.get::<Mochi>(routine.agent_id)?;
        if !routine.enabled || is_held(tx, &mochi, routine)? {
            Looks::forget(tx, id)?;
            return came_to(tx, id, Outcome::Skipped);
        }
        tx.then(move |app| drop(host::task::spawn(checks::look(app, id))));
        return Ok(());
    }
    Looks::forget(tx, id)?;
    let (Some(routine), Some((command, found))) = (routine, found) else { return Ok(()) };
    if routine.check.is_none() {
        return Ok(());
    }
    // What stopped printing is news again the day it prints the same.
    tx.edit(id, |routine: &mut Routine| routine.check_seen = found.print.clone())?;
    if found.print.is_none() {
        Read::forget(tx, id)?;
        return came_to(tx, id, Outcome::Nothing);
    }
    if found.print == routine.check_seen {
        return came_to(tx, id, Outcome::Nothing);
    }
    // What it found before and nobody read yet is not what its mochi read.
    let waits = facts::untold(tx, routine.agent_id, &key(id))?.is_some();
    if !waits || Read::of(tx, id)?.check != routine.check {
        Read { check: routine.check.clone(), print: routine.check_seen.clone() }.put(tx, id)?;
    }
    if routine.apart == Some(true) {
        let mochi = tx.get::<Mochi>(routine.agent_id)?;
        if !found.failed {
            return apart::due(tx, &mochi, &routine, Some(found));
        }
        apart::check_failed(tx, &mochi, &routine, command, found)?;
        return came_to(tx, id, Outcome::Error);
    }
    let text = checks::prompt(&routine.prompt, command, found);
    wake(tx, &routine, text, found.failed)
}

/// Whether a turn was told that the check of a routine, run apart or not, failed.
pub fn is_blind(db: &Db, turn: TurnId) -> Result<bool> {
    let told = "turn = ?1 AND needs AND (key LIKE 'routine:%' OR key LIKE 'apart-check:%')";
    Ok(!facts::of(db, told, turn)?.is_empty())
}

pub fn ended(tx: &mut Tx, mochi: MochiId, turn: TurnId, outcome: Outcome) -> Result<()> {
    let Some(routine) = of(tx, mochi)?.into_iter().find(|routine| routine.last_turn_id == Some(turn)) else {
        return Ok(());
    };
    tx.edit(routine.id, |routine: &mut Routine| {
        routine.last_outcome = Some(outcome);
        match outcome {
            Outcome::Quiet => routine.quiet_run = Some(routine.quiet_run.unwrap_or_default() + 1),
            Outcome::Done => routine.quiet_run = None,
            Outcome::Error => routine.check_seen = None,
            _ => {}
        }
    })
    .map(drop)
}

/// A mochi that wakes for nothing again and again is told of a cheaper way.
fn quiet_run_hint(mochi: &Mochi, routine: &Routine) -> String {
    let Some(times @ 3..) = routine.quiet_run else { return String::new() };
    let how = if has_full_access(mochi.profile.own.selection.permission_mode) {
        let command = format!(r#"boite mochi schedule '{{"id":"{}","check":"<command>"}}'"#, routine.id);
        format!("Add one with {command}; the rest of the routine stays as it is.")
    } else {
        "Your thread asks before commands, so ask the user to add one in the routine's editor.".into()
    };
    format!(
        "\n\nBoite: this routine ended in [quiet] its last {times} times. If it only watches for something, give it a check: a command that prints only what should wake you and nothing when all is as before, so a time with nothing new costs no turn. {how}"
    )
}
