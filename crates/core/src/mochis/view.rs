//! The mochis as their person sees them.

use super::{
    Household, Mochi, desk, household, mail, memory, pass, remote, root, routines, triggers, wakes,
    words::{line, start},
};
use crate::{
    error::Result,
    messages, moves,
    store::{Db, View},
};
use api::{
    MochiId, Time,
    mochis::{GetParams, NextWake, Said, Snapshot, Standing, State, Status, Today},
    routines::Routine,
    threads::{Thread, ThreadStatus},
    turns::Turn,
};

pub fn snapshot(view: &View, asked: GetParams) -> Result<Snapshot> {
    let now = Time::now();
    let mochis = match asked.thread_id {
        Some(thread) => super::of_thread(view, pass::reader(view, thread)?)?.into_iter().collect(),
        None => super::all(view)?,
    };
    let Household { limits, grants, .. } = household(view)?;
    let own = asked.thread_id.map(|_| &mochis[..]);
    let mut shown = Snapshot {
        remote_accesses: remote::shown(view, own)?,
        revision: now.0 as u64,
        profiles: vec![],
        sessions: vec![],
        routines: vec![],
        status: vec![],
        watches: vec![],
        account_grants: grants,
        limits,
        entrusted: desk::entrusted(view, None)?,
        brain_root: root(view, view.app)?,
        triggers: vec![],
        mailboxes: vec![],
    };
    for mochi in mochis {
        let own = routines::of(view, mochi.profile.id)?;
        shown.status.push(status(view, &mochi, &own, limits.paused, now)?);
        shown.routines.extend(own);
        shown.triggers.extend(triggers::of(view, mochi.profile.id)?);
        shown.mailboxes.extend(mail::of(view, mochi.profile.id)?);
        // One that is asked for only a desk, or none, spares the others.
        if asked.desk.is_none_or(|only: Option<MochiId>| only == Some(mochi.profile.id)) {
            for followed in desk::of(view, &mochi, now)? {
                shown.watches.push(desk::shown(view, mochi.profile.id, followed)?);
            }
        }
        shown.profiles.push(mochi.profile);
        shown.sessions.push(mochi.session);
    }
    Ok(shown)
}

fn status(view: &View, mochi: &Mochi, routines: &[Routine], all_paused: bool, now: Time) -> Result<Status> {
    let thread = view.find::<Thread>(mochi.thread())?;
    let next = routines.iter().filter(|routine| routine.enabled).filter_map(|routine| {
        Some(NextWake { at: routine.next_at?, routine_id: routine.id, label: routine.name.clone() })
    });
    Ok(Status {
        agent_id: mochi.profile.id,
        thread_id: thread.as_ref().map(|thread| thread.id),
        state: state(mochi, thread.as_ref(), all_paused),
        activity: thread.as_ref().and_then(activity),
        problem: problem(view, mochi, thread.as_ref())?,
        next_wake: next.min_by_key(|next| next.at),
        unread: thread.as_ref().is_some_and(|thread| thread.unread).into(),
        last: last(view, mochi)?,
        today: today(view, mochi, now)?,
        memory: memory::last(view, mochi.profile.id)?,
        passes: pass::shown(&pass::of(view, mochi.profile.id)?),
        leaving: moves::leaving(view, mochi.thread())?,
    })
}

fn state(mochi: &Mochi, thread: Option<&Thread>, all_paused: bool) -> State {
    let status = thread.map(|thread| thread.status);
    match (mochi.profile.own.status, status) {
        (Standing::Archived, _) => State::Archived,
        (_, Some(ThreadStatus::Running)) => State::Working,
        (_, Some(ThreadStatus::Waiting)) => State::Waiting,
        (_, Some(ThreadStatus::Queued)) => State::Queued,
        (Standing::Paused, _) => State::Paused,
        (Standing::Active, _) if all_paused => State::Paused,
        (Standing::Active, Some(ThreadStatus::Error)) => State::Error,
        (Standing::Active, Some(ThreadStatus::Idle) | None) => State::Idle,
    }
}

fn activity(thread: &Thread) -> Option<String> {
    match thread.status {
        ThreadStatus::Running => Some("Working".into()),
        ThreadStatus::Waiting => Some("Waits for an answer".into()),
        ThreadStatus::Queued => Some("Waits for its turn".into()),
        ThreadStatus::Error | ThreadStatus::Idle => None,
    }
}

fn problem(view: &View, mochi: &Mochi, thread: Option<&Thread>) -> Result<Option<String>> {
    let Some(thread) = thread else {
        return Ok(Some("Its conversation was deleted. Open it to begin a new one.".into()));
    };
    if let Err(error) = view.app.providers.get(&thread.provider_id).and_then(|provider| provider.runnable().map(drop)) {
        return Ok(Some(error.problem().message));
    }
    let is_spent = wakes::is_spent(view, mochi, Time::now())?;
    Ok(is_spent.then(|| "Its daily budget is spent: it wakes by itself again tomorrow.".into()))
}

/// The last thing it said that was not for itself.
fn last(db: &Db, mochi: &Mochi) -> Result<Option<Said>> {
    const LONGEST: usize = 280;
    let sql = "WHERE thread = ?1 AND status <> 'queued' AND data ->> 'quiet' IS NULL ORDER BY queued DESC, rowid DESC LIMIT 3";
    for turn in db.rows::<Turn>(sql, [mochi.thread()])? {
        if let Some(answer) = messages::answer(db, turn.id)? {
            let text = start(&line(&answer), LONGEST);
            return Ok(Some(Said { text, at: turn.finished_at.or(turn.started_at).unwrap_or(turn.queued_at) }));
        }
    }
    Ok(None)
}

fn today(db: &Db, mochi: &Mochi, now: Time) -> Result<Today> {
    let sql = "WHERE thread = ?1 AND queued >= ?2 AND data ->> 'startedAt' IS NOT NULL";
    let turns = db.rows::<Turn>(sql, (mochi.thread(), super::schedule::midnight(now)))?;
    Ok(Today {
        turns: turns.len() as u32,
        wakes: wakes::woken_today(db, mochi.thread(), now)?,
        quiet: turns.iter().filter(|turn| turn.quiet == Some(true)).count() as u32,
        cost_usd: wakes::spent_today(db, mochi.thread(), now)?,
    })
}
