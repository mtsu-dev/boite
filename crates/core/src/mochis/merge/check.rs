//! What keeps some mochis from being merged, now or together.

use super::MOST;
use crate::{
    asks,
    error::{Error, Result},
    mochis::{Mochi, pass, profile, words::text},
    moves, order,
    store::Db,
    threads,
};
use api::{
    MochiId, ThreadId,
    merges::{Block, Excess, MergeParams},
    mochis::Standing,
    threads::{Thread, ThreadStatus},
};
use serde_json::json;
use std::{collections::HashSet, fmt::Display};

/// Why one cannot be merged now.
pub fn blocked(db: &Db, mochi: &Mochi) -> Result<Option<Block>> {
    if mochi.profile.builtin.is_some() {
        return Ok(Some(Block::Builtin));
    }
    let Some(thread) = db.find::<Thread>(mochi.thread())? else { return Ok(None) };
    if moves::is_locked(&thread) || moves::leaving(db, thread.id)?.is_some() {
        return Ok(Some(Block::Moving));
    }
    let family = threads::family(db, thread.id)?;
    let any = |is_it: &dyn Fn(ThreadId) -> Result<bool>| -> Result<bool> {
        family.iter().try_fold(false, |any, id| Ok(any || is_it(*id)?))
    };
    let waits = |id| {
        let is_waiting = db.get::<Thread>(id)?.status == ThreadStatus::Waiting;
        Ok(is_waiting || !asks::questions(db, Some(id))?.is_empty() || !asks::permissions(db, Some(id))?.is_empty())
    };
    Ok(if any(&|id| Ok(threads::is_busy(db, id)? && !waits(id)?))? || !pass::of(db, mochi.profile.id)?.is_empty() {
        Some(Block::Busy)
    } else {
        any(&waits)?.then_some(Block::Waiting)
    })
}

/// One that is not on this machine, whatever its id is. A merge refuses it.
pub fn absent(id: impl Display) -> Error {
    let why =
        format!("agentIds: no mochi {id} on this machine; a mochi of another machine moves here before it merges");
    Error::Because(why, json!({ "field": "agentIds", "agentId": id.to_string() }))
}

/// The ids in order, where all of them can be merged now.
pub fn check(db: &Db, asked: &MergeParams) -> Result<Vec<MochiId>> {
    let refused = |field: &str, why: String| Error::Because(format!("{field}: {why}"), json!({ "field": field }));
    text("name", &asked.name, 100, true)?;
    let mut ids = asked.agent_ids.clone();
    order::by_key(&mut ids, |id| *id != asked.into);
    if !(2..=MOST).contains(&ids.len()) || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Err(refused("agentIds", "expected two or more mochis of this machine, each once".into()));
    }
    if ids[0] != asked.into {
        let why = "expected one of agentIds, the mochi whose face and route the merged one takes";
        return Err(refused("into", why.into()));
    }
    for id in &ids {
        let about = |why: String, reason: Option<Block>| {
            let mut about = json!({ "field": "agentIds", "agentId": id });
            if let Some(reason) = reason {
                about["reason"] = json!(reason);
            }
            Error::Because(format!("agentIds: {why}"), about)
        };
        let Some(mochi) = db.find::<Mochi>(*id)? else { return Err(absent(id)) };
        let name = mochi.name();
        if mochi.profile.own.status == Standing::Archived {
            return Err(about(format!("{name} is archived; restore it first"), None));
        }
        if let Some(block) = blocked(db, &mochi)? {
            let why = match block {
                Block::Builtin => "Boite ships it, and a built-in mochi is never merged",
                Block::Busy => "it is at work; wait until its turn and those below it end",
                Block::Waiting => {
                    "a question, a decision card or a permission waits for the user on it, which archiving would drop; answer it first"
                }
                Block::Moving => "it is moving to another machine",
            };
            return Err(about(format!("{name} cannot be merged now: {why}"), Some(block)));
        }
    }
    profile::refuse_taken(db, &asked.name, &ids)?;
    Ok(ids)
}

pub fn excess(excess: &Excess) -> String {
    let (count, what, max) = match excess {
        Excess::Rights { list, lines, max } => return format!("its {list} list would hold {lines} lines, past {max}"),
        Excess::Rules { characters, max } => {
            return format!("its brain rules (AGENTS.md) would hold {characters} characters, past {max}");
        }
        Excess::Notebooks { count, max } => (count, "notebooks", max),
        Excess::Skills { count, max } => (count, "skills", max),
        Excess::Routines { count, max } => (count, "routines", max),
        Excess::Triggers { count, max } => (count, "triggers", max),
        Excess::Mailboxes { count, max } => (count, "mailboxes", max),
        Excess::Remote { count, max } => (count, "remote", max),
    };
    format!("it would hold {count} {what}, past {max}")
}
