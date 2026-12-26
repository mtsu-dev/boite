//! The tally of the Whip.
//!
//! A crack keeps the name and the model that its conversation had then, so that the tally still tells them once the
//! conversation is gone. One on an incognito conversation names nothing.

use crate::{
    error::Result,
    order,
    router::Routes,
    store::{Tx, View},
    usage::span,
};
use api::{
    Method, ProjectId, ThreadId, Time,
    threads::Thread,
    whips::{OfModel, OfThread, Record, RecordParams, Recorded, Stats, StatsParams, Tally},
};
use std::{cmp::Reverse, collections::HashMap};

/// How many conversations are told by name.
const RANKED: usize = 10;

pub fn routes(routes: &mut Routes) {
    routes.write::<Record>(record);
    routes.read::<Stats>(stats);
}

/// When, and on what: the conversation, its name, its project, its provider and its model.
pub type Crack = (Time, Option<ThreadId>, Option<String>, Option<ProjectId>, Option<String>, Option<String>);

/// Takes over the tally of the core before this one, but for what came in already.
pub fn take_over(tx: &mut Tx, cracks: &[Crack]) -> Result<()> {
    let sql = "INSERT INTO whips (at, thread, title, project, provider, model) SELECT ?1, ?2, ?3, ?4, ?5, ?6
        WHERE NOT EXISTS (SELECT 1 FROM whips WHERE at = ?1 AND thread IS ?2)";
    cracks.iter().try_for_each(|(at, thread, title, project, provider, model)| {
        tx.execute(sql, (at, thread, title, project, provider, model)).map(drop)
    })
}

fn record(tx: &mut Tx, RecordParams { thread_id }: RecordParams) -> Result<Recorded> {
    let thread = thread_id.map(|id| tx.get::<Thread>(id)).transpose()?;
    let Some(thread) = thread.filter(|thread| !thread.is_private()) else {
        tx.execute("INSERT INTO whips (at) VALUES (?1)", [tx.now])?;
        return Ok(Recorded { at: tx.now });
    };
    // What its last turn ran on. The choice of the person may be another by now.
    let ran =
        "SELECT provider, model FROM turns WHERE thread = ?1 AND provider IS NOT NULL ORDER BY queued DESC LIMIT 1";
    let ran = tx.all(ran, [thread.id], |row| Ok((row.get(0)?, row.get(1)?)))?.pop();
    let (provider, model) = ran.unwrap_or((thread.provider_id, thread.model));
    let sql = "INSERT INTO whips (at, thread, title, project, provider, model) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    tx.execute(sql, (tx.now, thread.id, thread.title, thread.project_id, provider, model))?;
    Ok(Recorded { at: tx.now })
}

fn stats(view: &View, StatsParams { edges }: StatsParams) -> Result<Tally> {
    let (from, until) = span(&edges).map_err(|error| error.of_call(Stats::NAME))?;
    let mut buckets = vec![0; edges.len() - 1];
    let mut threads = HashMap::<ThreadId, OfThread>::new();
    let mut models = HashMap::<(String, Option<String>), u64>::new();
    // A device hears of the conversations that it can open.
    let sql = "SELECT at, thread, title, project, provider, model, ?3 OR thread IN (SELECT id FROM threads)
                 FROM whips WHERE at >= ?1 AND at < ?2 ORDER BY at";
    view.all(sql, (from, until, !view.caller.is_guest()), |row| {
        let last_at = row.get(0)?;
        buckets[edges.partition_point(|edge| *edge <= last_at) - 1] += 1;
        let Some(provider_id) = row.get::<_, Option<String>>(4)? else { return Ok(()) };
        let model: Option<String> = row.get(5)?;
        *models.entry((provider_id.clone(), model.clone())).or_default() += 1;
        if row.get(6)? {
            let thread_id = row.get(1)?;
            let count = threads.get(&thread_id).map_or(0, |known| known.count) + 1;
            let (title, project_id) = (row.get(2)?, row.get(3)?);
            threads.insert(thread_id, OfThread { thread_id, title, project_id, provider_id, model, count, last_at });
        }
        Ok(())
    })?;
    let total = buckets.iter().sum();
    let named: u64 = threads.values().map(|thread| thread.count).sum();
    let mut threads: Vec<_> = threads.into_values().collect();
    order::by_key(&mut threads, |thread| Reverse((thread.count, thread.last_at)));
    threads.truncate(RANKED);
    let mut models: Vec<_> =
        models.into_iter().map(|((provider_id, model), count)| OfModel { provider_id, model, count }).collect();
    order::by(&mut models, |one, next| {
        (next.count, &one.provider_id, &one.model).cmp(&(one.count, &next.provider_id, &next.model))
    });
    let all_time = view.one::<i64>("SELECT count(*) FROM whips", [])?.unwrap_or_default().cast_unsigned();
    let last_at = view.one::<Option<Time>>("SELECT max(at) FROM whips", [])?.flatten();
    Ok(Tally { edges, buckets, total, unattributed: total - named, threads, models, all_time, last_at })
}
