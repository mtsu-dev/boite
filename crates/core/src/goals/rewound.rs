//! What a rewind takes off a goal and a loop, and puts back.

use super::KINDS;
use crate::{
    error::Result,
    store::{Db, Tx},
    tasks::{activity, save},
};
use api::{
    ThreadId,
    activity::{Activity, ActivityKind, CourseStatus},
};

/// A rewind takes back the turns that are now of the conversation `gone`. Gives what was there before and after.
pub fn cut(tx: &mut Tx, id: ThreadId, gone: ThreadId) -> Result<[Activity; 2]> {
    let before = activity(tx, id)?;
    let mut after = before.clone();
    for kind in KINDS {
        let Some(first) = first(tx, gone, kind)? else { continue };
        if let Some(course) = after.course(kind).filter(|course| course.iterations >= first) {
            course.iterations = first - 1;
            if course.status == CourseStatus::Complete {
                course.status = CourseStatus::Paused;
            }
        }
        if let Some(it) = after.r#loop.as_mut().filter(|_| kind == ActivityKind::Loop) {
            it.history.retain(|run| run.iteration < first);
        }
    }
    Ok([before, save(tx, id, after)?])
}

/// The first iteration that a conversation holds.
fn first(db: &Db, thread: ThreadId, kind: ActivityKind) -> Result<Option<u32>> {
    let sql = "SELECT min(head ->> '$.activity.iteration') FROM parts JOIN messages ON message = messages.seq
               WHERE thread = ?1 AND head ->> '$.activity.kind' = ?2";
    let kind = match kind {
        ActivityKind::Goal => "goal",
        ActivityKind::Loop => "loop",
    };
    Ok(db.one::<Option<u32>>(sql, (thread, kind))?.flatten())
}

/// The turns are back. What a person changed since stays.
pub fn give_back(tx: &mut Tx, id: ThreadId, [before, after]: [Activity; 2]) -> Result<()> {
    let mut now = activity(tx, id)?;
    if now.goal == after.goal {
        now.goal = before.goal;
    }
    if now.r#loop == after.r#loop {
        now.r#loop = before.r#loop;
    }
    save(tx, id, now).map(drop)
}
