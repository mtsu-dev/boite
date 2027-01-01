//! A child that works for long at one task: its parent looks at where it stands, and the child goes on meanwhile.

use super::{Given, Parent, is_held, post};
use crate::{
    error::Result,
    letters, messages,
    store::{Document, Tx},
    turns, words, workflows,
};
use api::{
    ThreadId, TurnId,
    letters::Origin,
    threads::Thread,
    turns::{Turn, TurnStatus},
};

/// What the letters that tell of it are called, before the turn.
pub const PROGRESS: &str = "progress:";
/// How often its context is summed up in one turn before its parent hears of it, and again after as many more.
const OFTEN: u32 = 2;
/// How much of what it said last is told, in characters.
const SAID: usize = 1200;

/// The context of a conversation was summed up in a turn, which goes on.
pub fn summed_up(tx: &mut Tx, id: ThreadId, turn: TurnId) -> Result<()> {
    let child = tx.get::<Thread>(id)?;
    let Some(parent) = Parent::of(tx, &child)? else { return Ok(()) };
    let turn = tx.get::<Turn>(turn)?;
    let times = messages::compactions(tx, turn.id)?;
    // A copy can take the place of a conversation between two turns.
    let is_at_work = turn.status == TurnStatus::Running && !turns::is_upkeep(&turn);
    if !is_at_work || times == 0 || !times.is_multiple_of(OFTEN) {
        return Ok(());
    }
    let Given { step, council, pass, job, .. } = Given::of(tx, id)?;
    // A person who started a run by hand follows it in the panel.
    let is_followed = step.map_or(Ok(true), |step| workflows::is_of_agent(tx, &step))?;
    let hears = match &parent {
        Parent::Here(parent) => !parent.archived && !is_held(tx, parent)?,
        Parent::Elsewhere(guest) => guest.silent.is_none_or(|at| turn.queued_at > at),
    };
    if council.is_some() || pass || job || !is_followed || !hears {
        return Ok(());
    }
    let minutes = (tx.now - turn.started_at.unwrap_or(turn.queued_at)).as_secs() / 60;
    let said = messages::answer(tx, turn.id)?.map_or_else(|| "Nothing yet.".into(), |said| words::end(&said, SAID));
    let text = format!(
        "{}: still at work after {minutes} min, its context summed up {times} times\nProgress, not its result: it goes \
         on, and its final result follows. What it said last:\n{said}\n\nCompare that with its task. If it advances, \
         end your turn: nothing is needed. If it repeats itself or drifts, boite send {id} \"<instruction>\" steers \
         it. If what it has serves already, tell it to deliver that now and what to leave out.",
        child.title
    );
    outdated(tx, id, None)?;
    let mut letter = parent.letter(tx, format!("{PROGRESS}{}:{times}", turn.id), Origin::Result, &child, text)?;
    letter.checkpoint = Some(true);
    post(tx, &letter)
}

/// A turn of a child is over, or more is told of the child: what nobody read yet of that turn, or of any, is no news
/// any more.
pub fn outdated(tx: &mut Tx, child: ThreadId, turn: Option<TurnId>) -> Result<()> {
    let unread = "WHERE sender = ?1 AND status IN ('queued', 'received') AND (id LIKE 'progress:%' OR id LIKE 'far:%')";
    let name = turn.map_or_else(|| PROGRESS.into(), |turn| format!("{PROGRESS}{turn}:"));
    for letter in letters::all(tx, unread, [child])?.iter().filter(|letter| letter.id.contains(&name)) {
        letters::withdraw(tx, &letter.id, "It went on before this was read")?;
    }
    Ok(())
}
