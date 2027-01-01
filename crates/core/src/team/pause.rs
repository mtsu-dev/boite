//! Stopping a team and letting it go on. A pause says who made it, and so who may lift it.

use super::{
    Given, awaits_its_work, changed, child, children, far, is_at_work, is_child, near, paused, put_config, step,
};
use crate::{
    Caller, agent, council,
    error::{Result, refuse},
    letters,
    store::{Db, Document, Tx},
    turns, workflows,
};
use api::{
    ThreadId, Time,
    team::{Config, MemberParams, PauseOrigin, Resumed, StoppedTeam},
    threads::{BackgroundWait, Thread},
    turns::{Operation, Turn, TurnStatus},
};

/// Of two pauses, the one that is harder to lift stays.
fn rank(by: PauseOrigin) -> u8 {
    match by {
        PauseOrigin::Restart => 0,
        PauseOrigin::Agent => 1,
        PauseOrigin::Stop => 2,
        PauseOrigin::Owner => 3,
    }
}

pub(super) fn pause(tx: &mut Tx, root: ThreadId, by: PauseOrigin) -> Result<()> {
    let before = Config::of(tx, root)?;
    if before.paused && rank(before.paused_by.unwrap_or(PauseOrigin::Owner)) >= rank(by) {
        return Ok(());
    }
    // What a closed core cut before its agent stopped the rest goes on with that rest.
    let since = before.paused_at.filter(|_| by == PauseOrigin::Agent).unwrap_or(tx.now);
    put_config(tx, root, &Config { paused: true, paused_by: Some(by), paused_at: Some(since), ..before })
}

/// Why the caller may not lift a pause, in words it can act on.
pub fn hold(db: &Db, caller: Caller, root: ThreadId, config: &Config) -> Result<Option<&'static str>> {
    if !config.paused || !caller.is_agent() {
        return Ok(None);
    }
    Ok(match config.paused_by.unwrap_or(PauseOrigin::Owner) {
        PauseOrigin::Agent | PauseOrigin::Restart => None,
        PauseOrigin::Owner => Some("the owner paused subagents in Subagents > Settings; only they resume them"),
        PauseOrigin::Stop => {
            let hold = "the owner stopped this conversation; once they write to it again, you may resume";
            (!wrote_since(db, root, config.paused_at)?).then_some(hold)
        }
    })
}

/// Whether a person wrote to a conversation after something happened to it. A goal or a loop that goes on says what they
/// once typed, and a script is not them.
pub fn wrote_since(db: &Db, thread: ThreadId, at: Option<Time>) -> Result<bool> {
    let wrote = "SELECT 1 FROM messages JOIN parts ON message = messages.seq AND idx = 0
                  WHERE thread = ?1 AND messages.data ->> 'role' = 'user' AND messages.data ->> 'createdAt' > ?2
                    AND head ->> 'activity' IS NULL AND head ->> '$.sentFrom.client' IS NOT 'script' LIMIT 1";
    Ok(db.one::<i64>(wrote, (thread, at.unwrap_or(Time(0))))?.is_some())
}

/// Whether a person paused the team of a conversation, and with it what goes on there by itself. One that stopped it and
/// wrote again since lets it go on.
pub fn is_let_be(db: &Db, root: ThreadId) -> Result<bool> {
    Ok(match paused(db, root)? {
        Some((PauseOrigin::Owner, _)) => true,
        Some((PauseOrigin::Stop, at)) => !wrote_since(db, root, Some(at))?,
        _ => false,
    })
}

/// Lifts the pause of a team that is switched on, or says why the caller may not.
fn unpause(tx: &mut Tx, root: ThreadId) -> Result<()> {
    let before = Config::of(tx, root)?;
    if !before.enabled || !before.paused {
        return Ok(());
    }
    if let Some(hold) = hold(tx, tx.caller, root, &before)? {
        refuse!("subagents stay paused: {hold}");
    }
    put_config(tx, root, &Config { paused: false, paused_by: None, paused_at: None, ..before })
}

/// Stops every child that has something to do, and the round of a council. Says how many had.
pub fn stop_children(tx: &mut Tx, root: ThreadId) -> Result<u32> {
    let mut stopped = u32::from(stop_round(tx, root)?) + far::stop_all(tx, root)?;
    for child in near(tx, root)? {
        agent::stays(tx, child.id)?;
        if is_at_work(&child) {
            turns::stop_all(tx, child.id)?;
            stopped += 1;
        }
    }
    Ok(stopped)
}

/// What its parent wrote to a child before somebody stopped it is not read any more, or the child would start again for
/// it. Where the whole team is paused it waits for the end of that.
pub fn unread(tx: &mut Tx, child: ThreadId) -> Result<()> {
    if !is_child(tx, &tx.get(child)?)? {
        return Ok(());
    }
    let waiting = "WHERE reader = ?1 AND (status = 'received' OR status = 'uncertain' AND message IN
                     (SELECT seq FROM messages JOIN turns ON turns.id = turn
                       WHERE turns.thread = ?1 AND turns.status = 'queued')) ORDER BY seq";
    let waiting = letters::all(tx, waiting, [child])?;
    waiting
        .iter()
        .filter(|letter| letters::is_family(letter))
        .try_for_each(|letter| letters::reject(tx, letter, "Agent stopped"))
}

fn stop_round(tx: &mut Tx, root: ThreadId) -> Result<bool> {
    council::stop_round(tx, root, "Stopped with the subagents of the thread that started it.")
}

/// What waited for the end of a pause goes on: letters are read, and a child whose work ended meanwhile is asked for its
/// result.
pub fn let_read(tx: &mut Tx, root: ThreadId) -> Result<()> {
    turns::read_letters(tx, root)?;
    for child in near(tx, root)? {
        turns::read_letters(tx, child.id)?;
        if matches!(child.background_wait, Some(BackgroundWait::Waiting { until: Some(at), .. }) if at <= tx.now) {
            turns::not_woken(tx, child.id)?;
        }
    }
    Ok(())
}

/// A conversation is stopped, and by whom: a person who stops a parent wants its team to stop too. Says whether it
/// had something to do.
pub fn stopped(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    unread(tx, thread)?;
    let is_live = is_live(tx, thread)?;
    let had_runs = workflows::stop(tx, thread, "Stopped with its thread")?;
    let had_round = stop_round(tx, thread)?;
    if tx.caller.is_agent() || !is_live {
        return Ok(had_runs || had_round);
    }
    pause(tx, thread, PauseOrigin::Stop)?;
    stop_children(tx, thread)?;
    Ok(true)
}

/// A parent goes away with children at work, or with news of them: what they left does not go on by itself once it is
/// back.
pub fn left(tx: &mut Tx, parent: ThreadId) -> Result<()> {
    unread(tx, parent)?;
    if is_live(tx, parent)? { pause(tx, parent, PauseOrigin::Stop) } else { Ok(()) }
}

/// A core that somebody closed, or that was away for long, left a child at work. Its parent is not woken for that: it
/// hears of it once somebody has it work, and the team goes on when a person or that parent says so. Steps are of a run,
/// which waits by itself.
pub fn cut(tx: &mut Tx, child: ThreadId) -> Result<()> {
    let Some(child) = tx.find::<Thread>(child)? else { return Ok(()) };
    let Some(root) = child.parent_thread_id else { return Ok(()) };
    let Given { step, job, pass, .. } = Given::of(tx, child.id)?;
    let works = awaits_its_work(&child) || !turns::active(tx, child.id)?.is_empty();
    if works && step.is_none() && !job && !pass { pause(tx, root, PauseOrigin::Restart) } else { Ok(()) }
}

/// Whether a parent has children or runs at work, or news of them that it did not read. Those that are done are history,
/// and no pause that somebody has to lift is worth it.
fn is_live(db: &Db, parent: ThreadId) -> Result<bool> {
    let children = children(db, parent)?;
    Ok(children.iter().any(is_at_work)
        || workflows::has_open(db, parent)?
        || !children.is_empty() && (letters::waits(db, parent)? || !on_news(db, parent)?.is_empty()))
}

/// The turns that a parent has over news of its children: those that are not over, and one that is to go on after what
/// cut it. One that took up such a turn is one too.
fn on_news(db: &Db, parent: ThreadId) -> Result<Vec<Turn>> {
    let mut found = turns::active(db, parent)?;
    if let Some(retry) = db.get::<Thread>(parent)?.retry
        && found.iter().all(|turn| turn.id != retry.turn_id)
    {
        found.push(db.get(retry.turn_id)?);
    }
    let mut on_news = vec![];
    for turn in found {
        let is_review = turn.execution.background_recovery == Some(true);
        if !is_review && db.get::<Turn>(turns::stated(db, &turn)?)?.execution.operation == Some(Operation::Delegation) {
            on_news.push(turn);
        }
    }
    Ok(on_news)
}

/// Whoever stops a team wants nothing more of it, so its parent does not go on with what it said. An agent that stops
/// its own goes on.
fn stop_news(tx: &mut Tx, parent: ThreadId) -> Result<u32> {
    if tx.caller.is_agent() || children(tx, parent)?.is_empty() {
        return Ok(0);
    }
    let on_news = on_news(tx, parent)?;
    for turn in on_news.iter().rev() {
        let is_open = matches!(turn.status, TurnStatus::Queued | TurnStatus::Running);
        if is_open { turns::stop(tx, turn)? } else { turns::stay(tx, turn.id)? }
    }
    Ok(on_news.len() as u32)
}

pub fn stop(tx: &mut Tx, MemberParams { thread_id, agent_id }: MemberParams) -> Result<StoppedTeam> {
    let thread = tx.get::<Thread>(thread_id)?;
    let one = match (agent_id, is_child(tx, &thread)?) {
        (Some(id), false) if id != thread_id => Some(child(tx, thread_id, id)?),
        (Some(id), true) if id != thread_id => refuse!("an agent may stop only itself or its direct children"),
        (None, false) => None,
        _ => Some(thread),
    };
    let elsewhere = one.as_ref().map(|one| far::of(tx, thread_id, one.id)).transpose()?.flatten();
    let stopped = match one {
        Some(one) if let Some(away) = elsewhere => {
            far::stop(tx, away, false)?;
            u32::from(is_at_work(&one))
        }
        Some(one) => {
            let works = is_at_work(&one) || !turns::active(tx, one.id)?.is_empty();
            agent::stays(tx, one.id)?;
            unread(tx, one.id)?;
            turns::stop_all(tx, one.id)?;
            u32::from(works)
        }
        None => {
            // First, or the end of the first child would wake the parent. A round of a council is no reason for a pause.
            if is_live(tx, thread_id)? {
                pause(tx, thread_id, if tx.caller.is_agent() { PauseOrigin::Agent } else { PauseOrigin::Stop })?;
            }
            stop_children(tx, thread_id)? + stop_news(tx, thread_id)?
        }
    };
    changed(tx, thread_id);
    let pending = far::unheard(tx, thread_id, agent_id)?;
    Ok(StoppedTeam { stopped: stopped - pending.unwrap_or(0), pending })
}

pub fn resume(tx: &mut Tx, MemberParams { thread_id: root, agent_id }: MemberParams) -> Result<Resumed> {
    let parent = tx.get::<Thread>(root)?;
    if is_child(tx, &parent)? {
        refuse!("a subagent cannot resume its team; tell its parent what blocks you with boite send <parent> <text>");
    }
    if parent.archived {
        refuse!({ "says": "archived-team", "threadId": root }, "subagents of an archived thread stay stopped");
    }
    let before = Config::of(tx, root)?;
    if !before.enabled {
        refuse!("{}", super::spawn::OFF);
    }
    unpause(tx, root)?;
    if let Some(id) = agent_id
        && let Some(away) = far::of(tx, root, id)?
    {
        refuse!("agentId: {id} works on {}; boite send {id} \"<instruction>\" has it go on", away.name);
    }
    let members = match agent_id {
        Some(id) => vec![child(tx, root, id)?],
        None => near(tx, root)?,
    };
    let mut agents = vec![];
    for member in members {
        if goes_on(tx, &member, &before, agent_id.is_some())? {
            agents.push(member.id);
        }
    }
    let runs = if agent_id.is_none() { workflows::resume(tx, root)? } else { vec![] };
    let_read(tx, root)?;
    changed(tx, root);
    Ok(Resumed { unpaused: before.paused, agents, runs })
}

/// The same for one of its runs. Of the children, only these `steps` go on, where the pause stopped them.
pub fn resume_steps(tx: &mut Tx, root: ThreadId, steps: &[ThreadId]) -> Result<()> {
    let before = Config::of(tx, root)?;
    unpause(tx, root)?;
    for step in near(tx, root)?.iter().filter(|child| steps.contains(&child.id)) {
        goes_on(tx, step, &before, false)?;
    }
    Ok(())
}

/// Has a child go on that the pause `before` this stopped, or that something else cut. One by its name does whatever
/// became of it. Says whether it goes on.
fn goes_on(tx: &mut Tx, member: &Thread, before: &Config, is_named: bool) -> Result<bool> {
    let Some(turn) = turns::last_work(tx, member.id)? else { return Ok(false) };
    // One that was just stopped may still be on its way to its end.
    let stops = turn.status == TurnStatus::Running && turns::is_stopping(tx, member.id)?;
    let was_paused = stops && before.paused
        || turn.status == TurnStatus::Stopped && before.paused_at.is_some_and(|at| turn.finished_at >= Some(at));
    let has_failed = turn.status == TurnStatus::Error && !member.archived && !is_at_work(member);
    let is_cut = matches!(member.background_wait, Some(BackgroundWait::Interrupted { .. }));
    let goes_on = match step(tx, member.id)? {
        _ if is_named => true,
        // One that failed is for its run to try again.
        Some(step) => was_paused && !workflows::is_stopped(tx, &step)?,
        None => was_paused || has_failed || is_cut,
    };
    let turn = if stops { Turn { status: TurnStatus::Stopped, ..turn } } else { turn };
    let Some(why) = cut_short(member, &turn).filter(|_| goes_on) else { return Ok(false) };
    unsay(tx, &turn)?;
    if !agent::holds(tx, member.id, &why)? {
        take_up(tx, member, &why)?;
    }
    Ok(true)
}

/// A child goes on after all: its parent is not woken any more to hear how this turn was cut.
fn unsay(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let why = "The subagent goes on";
    if turn.status != TurnStatus::Done {
        letters::withdraw(tx, &format!("result:{}", turn.id), why)?;
    }
    letters::withdraw(tx, &format!("interrupted:{}", turn.id), why)
}

/// A child whose background work ended under it goes on with its task, unless its team stands still.
pub fn go_on(tx: &mut Tx, child: &Thread) -> Result<()> {
    let (Some(root), Some(turn)) = (child.parent_thread_id, turns::last_work(tx, child.id)?) else { return Ok(()) };
    let is_cut = matches!(child.background_wait, Some(BackgroundWait::Interrupted { .. }));
    if !is_cut || paused(tx, root)?.is_some() {
        return Ok(());
    }
    if let Some(why) = cut_short(child, &turn) {
        take_up(tx, child, &why)?;
    }
    changed(tx, root);
    Ok(())
}

/// A child goes on with the task of its last turn, which something cut.
pub fn take_up(tx: &mut Tx, child: &Thread, why: &str) -> Result<()> {
    let Some(turn) = turns::last_work(tx, child.id)? else { return Ok(()) };
    let lead = format!(
        "Continue your task from where your last turn stopped ({why}). Check what is already done before redoing \
         anything, then finish and end with your result."
    );
    let next = turns::take_up(tx, child, &turn, &lead, "Continues its task")?;
    // The run of a step may go on right after this, and would end if that were still stopped.
    workflows::taken_up(tx, &next)
}

/// What kept a child at rest from its result, if something did.
fn cut_short(child: &Thread, turn: &Turn) -> Option<String> {
    if matches!(child.background_wait, Some(BackgroundWait::Interrupted { .. })) {
        return Some("its background work ended without waking it".into());
    }
    let error = turn.error.as_ref().map(|error| format!(": {error}")).unwrap_or_default();
    match turn.status {
        TurnStatus::Stopped => Some("it ended stopped".into()),
        TurnStatus::Error => Some(format!("it ended error{error}")),
        TurnStatus::Queued | TurnStatus::Running | TurnStatus::Done => None,
    }
}
