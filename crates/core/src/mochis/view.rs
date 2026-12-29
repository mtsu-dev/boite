//! The mochis as their person sees them.

use super::{
    Household, Mochi, afar, desk, given, household, mail, memory, merge, pass, remote, root, routines, schedule,
    state::{Offers, activity, problem, state, unread},
    triggers, wakes,
    words::{line, start},
};
use crate::{
    error::Result,
    messages, moves,
    store::{Db, View},
    usage,
};
use api::{
    MochiId, ThreadId, Time,
    mochis::{GetParams, NextWake, Said, Snapshot, State, Status, Today, Who},
    routines::Routine,
    threads::Thread,
    turns::Turn,
};
use std::collections::HashMap;

/// What each status is made with, read once for all of them.
struct Shared {
    now: Time,
    all_paused: bool,
    costs: HashMap<ThreadId, f64>,
    offers: Offers,
}

pub fn snapshot(view: &View, asked: GetParams) -> Result<Snapshot> {
    let now = Time::now();
    let mochis = match asked.thread_id {
        Some(thread) => vec![super::called(view, Who { agent_id: None, thread_id: Some(thread) })?],
        None => super::all(view)?,
    };
    let Household { limits, grants, .. } = household(view)?;
    let own = asked.thread_id.map(|_| &mochis[..]);
    let mut entrusted = given::of(view, None)?;
    entrusted.retain(|one| own.is_none_or(|own| own.iter().any(|mochi| mochi.profile.id == one.agent_id)));
    let mut shown = Snapshot {
        remote_accesses: remote::shown(view, own)?,
        revision: now.0 as u64,
        profiles: vec![],
        sessions: vec![],
        routines: vec![],
        status: vec![],
        watches: vec![],
        account_grants: if own.is_some() { vec![] } else { grants },
        limits,
        entrusted,
        brain_root: root(view, view.app)?,
        triggers: vec![],
        mailboxes: vec![],
    };
    let costs = usage::costs_since(view.app, view, schedule::midnight(now))?;
    let mut shared = Shared { now, all_paused: limits.paused, costs, offers: Offers::new() };
    for mochi in mochis {
        let own = routines::of(view, mochi.profile.id)?;
        shown.status.push(status(view, &mochi, &own, &mut shared)?);
        shown.routines.extend(own);
        shown.triggers.extend(triggers::of(view, mochi.profile.id)?);
        shown.mailboxes.extend(mail::of(view, mochi.profile.id)?);
        // One that is asked for only a desk, or none, spares the others.
        if asked.desk.is_none_or(|only: Option<MochiId>| only == Some(mochi.profile.id)) {
            for followed in desk::of(view, &mochi, now)? {
                shown.watches.push(desk::shown(view, mochi.profile.id, followed)?);
            }
            let there = afar::of(view, &mochi, now)?.into_iter();
            shown.watches.extend(there.map(|place| afar::shown(view.app, mochi.profile.id, place)));
        }
        shown.profiles.push(mochi.profile);
        shown.sessions.push(mochi.session);
    }
    Ok(shown)
}

fn status(view: &View, mochi: &Mochi, routines: &[Routine], shared: &mut Shared) -> Result<Status> {
    let thread = view.find::<Thread>(mochi.thread())?;
    let next = routines.iter().filter(|routine| routine.enabled).filter_map(|routine| {
        Some(NextWake { at: routine.next_at?, routine_id: routine.id, label: routine.name.clone() })
    });
    let problem = problem(view, mochi, thread.as_ref(), &mut shared.offers)?;
    let state = state(view, mochi, thread.as_ref(), shared.all_paused, problem.is_some())?;
    Ok(Status {
        agent_id: mochi.profile.id,
        thread_id: thread.as_ref().map(|thread| thread.id),
        state,
        activity: thread.as_ref().filter(|_| state != State::Archived).map_or(Ok(None), |own| activity(view, own))?,
        problem,
        next_wake: next.min_by_key(|next| next.at),
        unread: thread.as_ref().map_or(Ok(0), |thread| unread(view, thread))?,
        last: last(view, mochi)?,
        today: today(view, mochi, shared)?,
        memory: memory::last(view, mochi.profile.id)?,
        passes: pass::shown(&pass::of(view, mochi.profile.id)?),
        leaving: moves::leaving(view, mochi.thread())?,
        merged: merge::origins(view, mochi)?,
    })
}

/// The last thing it said that was not for itself.
fn last(db: &Db, mochi: &Mochi) -> Result<Option<Said>> {
    const LONGEST: usize = 280;
    let sql = "WHERE thread = ?1 AND status = 'done' AND data ->> 'quiet' IS NOT 1
        AND coalesce(data ->> '$.execution.operation', '') NOT IN ('compact', 'keepalive')
        ORDER BY queued DESC, rowid DESC LIMIT 3";
    for turn in db.rows::<Turn>(sql, [mochi.thread()])? {
        if let Some(answer) = messages::answer(db, turn.id)? {
            let text = start(&line(&answer), LONGEST);
            return Ok(Some(Said { text, at: turn.finished_at.or(turn.started_at).unwrap_or(turn.queued_at) }));
        }
    }
    Ok(None)
}

fn today(view: &View, mochi: &Mochi, &Shared { now, ref costs, .. }: &Shared) -> Result<Today> {
    let sql = "WHERE thread = ?1 AND queued >= ?2 AND data ->> 'startedAt' IS NOT NULL";
    let turns = view.rows::<Turn>(sql, (mochi.thread(), schedule::midnight(now)))?;
    Ok(Today {
        turns: turns.len() as u32,
        wakes: wakes::woken_today(view, mochi.thread(), now)?,
        quiet: turns.iter().filter(|turn| turn.quiet == Some(true)).count() as u32,
        cost_usd: costs.get(&mochi.thread()).copied().unwrap_or_default(),
    })
}
