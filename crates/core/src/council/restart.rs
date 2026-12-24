//! The councils of the Boite before this one.

use super::{advance, ask, blank, post, stop, through};
use crate::{
    error::Result,
    store::Tx,
    team,
    timers::{self, Timer},
    turns,
};
use api::{
    CouncilId, ThreadId, Time,
    council::{Council, Post, SYSTEM, Status},
    threads::Thread,
    turns::TurnStatus,
};

/// What a debate that was under way says of its end.
const REPLACED: &str =
    "Debates were replaced by the council, so this one stopped. boite delegate council starts a review.";

/// Takes over a council of the core before this one, with its own among `said`. If there is a reason `why`, no round of it
/// goes on here. Whoever has not heard of one that ended before `old` never will.
pub fn take_over(tx: &mut Tx, mut council: Council, said: &[Post], why: Option<&str>, old: Time) -> Result<()> {
    tx.execute("DELETE FROM posts WHERE council = ?1", [council.id])?;
    for one in said.iter().filter(|one| one.council_id == council.id) {
        post(tx, one.clone())?;
    }
    let is_open = council.status == Status::Running;
    let why = why.or(council.legacy.then_some(REPLACED));
    match (why, council.round_deadline) {
        _ if !is_open => {}
        (Some(why), _) => {
            advance::stop(&mut council, why, tx.now);
            post(tx, blank(tx, &council, SYSTEM, why.into()))?;
        }
        (None, Some(at)) => timers::set(tx, &Timer::Round(council.id), at)?,
        (None, None) => {}
    }
    council.delivered |= why.is_some() || !is_open && council.updated_at < old;
    tx.put(&council)
}

/// The rounds that a conversation had under way go on, once it is here with the members. One that was left long ago is
/// over.
pub fn came_in(tx: &mut Tx, root: ThreadId, goes_on: bool) -> Result<()> {
    for council in tx.rows::<Council>("WHERE thread = ?1 AND state = 'running'", [root])? {
        if !goes_on {
            stop(tx, council, "Boite restarted during the round, so it stopped.")?;
            continue;
        }
        let members = council.members.iter().filter(|member| member.pending).filter_map(|member| member.thread_id);
        members.collect::<Vec<_>>().into_iter().try_for_each(|member| go_on(tx, council.id, member))?;
    }
    Ok(())
}

/// A member whose turn went with that Boite is asked again, and one that had said all is through.
fn go_on(tx: &mut Tx, id: CouncilId, member: ThreadId) -> Result<()> {
    let (Some(thread), Some(council)) = (tx.find::<Thread>(member)?, tx.find::<Council>(id)?) else { return Ok(()) };
    if thread.retry.is_some() || team::awaits_its_work(&thread) || !turns::is_free(tx, member)? {
        return Ok(());
    }
    let last = turns::last_work(tx, member)?;
    if last.is_some_and(|it| it.status == TurnStatus::Done && advance::since(&council) <= Some(it.queued_at)) {
        return through(tx, id, member, None);
    }
    let seat = council.members.iter().find(|one| one.pending && one.thread_id == Some(member));
    seat.map_or(Ok(()), |seat| ask(tx, &council, seat, None))
}
