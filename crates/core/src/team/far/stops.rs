//! The end of the work of a child elsewhere, which its machine hears as soon as it can.

use super::{Away, next};
use crate::{error::Result, group, store::Tx, team::is_at_work};
use api::ThreadId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Halt {
    pub seq: i64,
    /// Its parent stopped all it had, and needs not hear that it did.
    pub silent: bool,
    /// Its parent is put away, and so is the child.
    pub retire: bool,
}

/// Its children elsewhere go with a parent that is put away. One whose machine did not say yet that it is there goes
/// once it does.
pub fn retire(tx: &mut Tx, root: ThreadId) -> Result<()> {
    for away in tx.rows::<Away>("WHERE parent = ?1", [root])? {
        halt(tx, away, true, true)?;
    }
    Ok(())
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
        let works = away.thread().transpose()?.is_some_and(|thread| is_at_work(&thread));
        stopped += u32::from(works);
        stop(tx, away, true)?;
    }
    Ok(stopped)
}

/// How many of those that are to stop go on until their machine, which does not answer, hears of it.
pub fn unheard(tx: &Tx, root: ThreadId, child: Option<ThreadId>) -> Result<Option<u32>> {
    let stops = "WHERE parent = ?1 AND (?2 IS NULL OR child = ?2) AND data ->> 'stop' IS NOT NULL";
    let mut unheard = 0;
    for away in tx.rows::<Away>(stops, (root, child))?.into_iter().filter(|away| away.work.is_none()) {
        let works = away.thread().transpose()?.is_some_and(|thread| is_at_work(&thread));
        unheard += u32::from(works && group::is_away(tx.app, &away.machine));
    }
    Ok((unheard > 0).then_some(unheard))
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
