//! A team as it is read: whole, one child, one result, or what there is to wait for.

use super::{Given, asking::need, child, children, ends::LONGEST, far, is_at_work, native};
use crate::{
    asks, council,
    error::{Result, refuse},
    letters, messages, order,
    router::Ctx,
    store::{Db, Document, View},
    threads,
    timers::{self, Timer},
    turns, words,
};
use api::{
    ThreadId, TurnId,
    team::{
        Child, Config, FolderState, Need, OwnFolder, ResultPage, ResultParams, ResultRef, Settlement, Team, WaitParams,
        Waited,
    },
    threads::{BackgroundWait, Thread, ThreadStatus},
    turns::{Turn, Usage},
};
use rusqlite::Params;
use std::time::Duration;

/// The longest page of a result, in characters.
const PAGE: usize = 16_000;
const LETTERS: u32 = 100;
const HOUR: u64 = 3_600_000;
/// The turns of what a team did, and of what its parent did only because of it.
const DONE: &str = "SELECT turns.rowid FROM threads JOIN turns ON thread = threads.id WHERE parent = ?1
    UNION ALL SELECT rowid FROM turns WHERE thread = ?1 AND data -> 'execution' ->> 'operation' = 'delegation'";

pub fn team(view: &View, thread: ThreadId) -> Result<Team> {
    let root = view.get::<Thread>(thread)?;
    let root = root.parent_thread_id.unwrap_or(root.id);
    let children = members(view, root)?;
    let settlement = if children.iter().any(is_at_work) { Settlement::WaitingForChildren } else { Settlement::Settled };
    // A child reads its own letters, not those of the others.
    let latest = "WHERE seq IN (SELECT seq FROM letters
                                 WHERE (sender = ?1 AND reader <> ?1 OR reader = ?1 AND sender <> ?1)
                                   AND (sender = ?2 OR reader = ?2)
                                 ORDER BY seq DESC LIMIT ?3) ORDER BY seq";
    let used = used(view, "''", &format!("WHERE turns.rowid IN ({DONE})"), [root])?;
    let Used { turns: turns_used, usage, .. } = used.into_iter().next().unwrap_or_default();
    Ok(Team {
        root_thread_id: root,
        settlement,
        config: Config::of(view, root)?,
        agents: children.iter().map(|child| member(view, child)).collect::<Result<_>>()?,
        native_agents: native::all(view, thread)?,
        messages: letters::all(view, latest, (root, thread, LETTERS))?,
        turns_used,
        usage,
    })
}

/// What some turns of children used.
#[derive(Default)]
pub struct Used {
    /// What they were grouped by.
    pub by: String,
    pub turns: u32,
    /// How many of them said what they used.
    pub known: u32,
    pub usage: Usage,
}

/// Adds up the turns that `rest` leaves of all those of children, by an expression if it ends in `GROUP BY 1`.
pub fn used(db: &Db, by: &str, rest: &str, params: impl Params) -> Result<Vec<Used>> {
    let sum = |field: &str| format!("coalesce(sum(turns.data -> 'usage' ->> '{field}'), 0)");
    let sums = ["inputTokens", "outputTokens", "cacheReadTokens", "cacheWriteTokens", "cacheWriteHourTokens"];
    let sums = sums.map(sum).join(", ");
    let sql = format!(
        "SELECT {by}, count(*), count(turns.data ->> 'usage'), {sums}, sum(turns.data -> 'usage' ->> 'costUsdEquivalent')
           FROM turns JOIN threads ON turns.thread = threads.id {rest}"
    );
    db.all(&sql, params, |row| {
        let tokens = |at| Ok::<_, rusqlite::Error>(row.get::<_, i64>(at)? as u64);
        let usage = Usage {
            input_tokens: tokens(3)?,
            output_tokens: tokens(4)?,
            cache_read_tokens: tokens(5)?,
            cache_write_tokens: tokens(6)?,
            cache_write_hour_tokens: Some(tokens(7)?).filter(|tokens| *tokens > 0),
            cost_usd_equivalent: row.get(8)?,
            buckets: None,
        };
        Ok(Used { by: row.get(0)?, turns: row.get(1)?, known: row.get(2)?, usage })
    })
}

/// The subagents of a conversation. The steps of a workflow are seen in its run.
fn members(view: &View, root: ThreadId) -> Result<Vec<Thread>> {
    those(view, root, |_, given| given.is_member())
}

/// Those that it may have to do something for: a run stands still while a step of it waits for an answer.
fn awaited(view: &View, root: ThreadId) -> Result<Vec<Thread>> {
    let is_stuck = |child: &Thread, given: &Given| child.status == ThreadStatus::Waiting && given.step.is_some();
    those(view, root, |child, given| given.is_member() || is_stuck(child, given))
}

fn those(view: &View, root: ThreadId, is_one: impl Fn(&Thread, &Given) -> bool) -> Result<Vec<Thread>> {
    let mut found = vec![];
    for child in children(view, root)? {
        if is_one(&child, &Given::of(view, child.id)?) {
            found.push(child);
        }
    }
    Ok(found)
}

/// A child, as its parent sees it.
pub fn member(view: &View, thread: &Thread) -> Result<Child> {
    if let Some(parent) = thread.parent_thread_id
        && let Some(away) = far::of(view, parent, thread.id)?
    {
        return away.shown();
    }
    let given = Given::of(view, thread.id)?;
    let last_turn = turns::last_work(view, thread.id)?;
    let mut worktree = folder(thread, &given);
    if let (Some(own), Some(turn)) = (&mut worktree, &last_turn)
        && own.state == FolderState::Kept
        && timers::is_set(view, &Timer::Result(turn.id))?
    {
        // Nobody looked yet at what the turn left there.
        own.state = FolderState::Active;
    }
    let ended = last_turn.as_ref().filter(|turn| turn.finished_at.is_some());
    // The attempt that comes has the result.
    let result = ended.filter(|_| thread.archived || thread.retry.is_none());
    let result = result.map(|turn| result_of(view, turn)).transpose()?.flatten();
    let questions = asks::questions(view, Some(thread.id))?;
    let permissions = asks::permissions(view, Some(thread.id))?;
    let permissions = permissions.into_iter().map(|asked| {
        let (id, tool_name, description) = (asked.id.to_string(), asked.tool_name, asked.description);
        (asked.created_at, Need::Permission { id, tool_name, description })
    });
    let mut needs: Vec<_> = questions.iter().map(|asked| (asked.created_at, need(asked))).chain(permissions).collect();
    order::by_key(&mut needs, |(at, _)| *at);
    Ok(Child {
        thread: threads::one(view, thread.id)?,
        profile_id: given.profile_id,
        task: given.task,
        result: result.zip(ended).map(|(result, turn)| start(view, &result, turn, LONGEST)).transpose()?,
        result_ref: result_ref(thread, last_turn.as_ref()),
        settlement: settlement(thread, last_turn.as_ref()),
        needs_input: needs.into_iter().map(|(_, need)| need).collect(),
        worktree,
        last_turn,
        machine: None,
    })
}

/// The turn that holds what became of the task of a child. What it says while something it left running goes on only
/// tells how far it is.
pub fn result_ref(child: &Thread, last: Option<&Turn>) -> Option<ResultRef> {
    let last = last.filter(|turn| turn.finished_at.is_some() && !is_at_work(child));
    last.map(|turn| ResultRef { agent_id: child.id, turn_id: turn.id })
}

/// Whether there is more to wait for from a child.
pub fn settlement(child: &Thread, last: Option<&Turn>) -> Option<Settlement> {
    match (last, &child.background_wait) {
        (None, _) => Some(Settlement::Settled),
        _ if result_ref(child, last).is_none() => None,
        // Nothing wakes it any more, and it did not say what came of its work.
        (_, Some(BackgroundWait::Interrupted { .. })) => Some(Settlement::Settled),
        _ => Some(Settlement::ResultAvailable),
    }
}

/// The worktree of a child, if it has its own.
pub fn folder(child: &Thread, given: &Given) -> Option<OwnFolder> {
    let (thread, branch) = (child, child.branch.clone().filter(|_| given.apart)?);
    let left = given.left.as_ref();
    let state = match &thread.worktree_start {
        _ if thread.worktree_removed.is_some() => FolderState::Removed,
        None => FolderState::Pending,
        Some(_) if is_at_work(thread) => FolderState::Active,
        Some(_) => FolderState::Kept,
    };
    Some(OwnFolder {
        branch,
        path: thread.cwd.clone(),
        base: thread.worktree_start.as_ref().map(|start| start.commit.clone()),
        state,
        commits: left.map(|left| left.commits),
        dirty: left.map(|left| left.dirty),
        error: left.and_then(|left| left.error.clone()),
    })
}

/// What a turn answered, or why it did not.
fn result_of(db: &Db, turn: &Turn) -> Result<Option<String>> {
    Ok(messages::answer(db, turn.id)?.or_else(|| turn.error.clone()))
}

/// The same for an agent, that has to read something.
pub fn answer(db: &Db, turn: &Turn) -> Result<String> {
    Ok(result_of(db, turn)?.unwrap_or_else(|| "No text result was returned.".into()))
}

/// All that it said, also ahead of what somebody told it meanwhile.
fn whole(db: &Db, turn: &Turn) -> Result<String> {
    let said = messages::whole_answer(db, turn.id)?;
    if said.trim().is_empty() { answer(db, turn) } else { Ok(said) }
}

/// As much of a result as fits, and how to read on in [all of it](page).
pub fn start(db: &Db, result: &str, turn: &Turn, most: usize) -> Result<String> {
    if result.chars().count() <= most {
        return Ok(result.into());
    }
    let whole = whole(db, turn)?;
    let before = whole.rfind(result).map_or(0, |at| whole[..at].chars().count());
    let total = whole.chars().count();
    let note = |at: usize| {
        let (thread, turn) = (turn.thread_id, turn.id);
        format!("\n[Cut at character {at} of {total}. The rest: boite delegate result {thread} {turn} {at}]")
    };
    let at = most.saturating_sub(note(total).chars().count());
    Ok(words::start(result, at) + &note(before + at))
}

pub fn result(view: &View, asked: ResultParams) -> Result<ResultPage> {
    let ResultParams { thread_id, agent_id, turn_id, offset, limit } = asked;
    child(view, thread_id, agent_id)?;
    page(view, agent_id, turn_id, offset, limit)
}

/// A part of what a turn of a child here answered.
pub fn page(
    view: &View,
    agent_id: ThreadId,
    turn_id: TurnId,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<ResultPage> {
    let turn = view.find::<Turn>(turn_id)?.filter(|turn| turn.thread_id == agent_id && turn.finished_at.is_some());
    let Some(turn) = turn else { refuse!("turnId: expected a terminal turn of the named direct child") };
    let result = whole(view, &turn)?;
    let (total, offset, limit) = (result.chars().count(), offset.unwrap_or(0), limit.unwrap_or(PAGE));
    if offset > total {
        refuse!("offset: expected an integer from 0 to {total}");
    }
    if !(1..=PAGE).contains(&limit) {
        refuse!("limit: expected an integer from 1 to {PAGE}");
    }
    let end = (offset + limit).min(total);
    Ok(ResultPage {
        result_ref: ResultRef { agent_id, turn_id },
        text: result.chars().skip(offset).take(limit).collect(),
        offset,
        next_offset: (end < total).then_some(end),
        total,
    })
}

/// Answers once a child has something to say, or once none is at work.
pub async fn wait(ctx: Ctx, asked: WaitParams) -> Result<Waited> {
    let patience = asked.timeout_ms.unwrap_or(HOUR / 6);
    if patience > HOUR {
        refuse!("timeoutMs: expected an integer from 0 to {HOUR}");
    }
    let seen = ctx.app.stirred.watch(Duration::from_millis(patience), || {
        let (state, agents) = ctx.app.read(|view| look(view, &asked))?;
        let is_over = state != Settlement::WaitingForChildren || !ctx.app.hub.lock().knows(ctx.client);
        Ok(((state, agents), is_over))
    });
    let ((state, agents), is_over) = seen.await?;
    Ok(Waited { state, timed_out: !is_over, agents })
}

/// Whether it is still to be told what the last turn of a child here left in its worktree.
fn is_looked_at(child: &Child) -> bool {
    child.machine.is_none() && child.worktree.as_ref().is_some_and(|own| own.state == FolderState::Active)
}

fn look(view: &View, asked: &WaitParams) -> Result<(Settlement, Vec<Child>)> {
    if view.get::<Thread>(asked.thread_id)?.parent_thread_id.is_some() {
        refuse!("threadId: expected the parent of direct delegated children");
    }
    let members = match asked.agent_id {
        Some(id) => vec![child(view, asked.thread_id, id)?],
        None => awaited(view, asked.thread_id)?,
    };
    let agents = members.iter().map(|child| member(view, child)).collect::<Result<Vec<_>>>()?;
    // A question that its child does not wait for keeps nobody.
    let is_stuck = |need: &Need| !matches!(need, Need::Question { blocking: false, .. });
    let state = if agents.iter().any(|agent| agent.needs_input.iter().any(is_stuck)) {
        Settlement::NeedsInput
    } else if members.iter().any(is_at_work)
        || agents.iter().any(is_looked_at)
        || asked.agent_id.is_none() && council::has_round(view, asked.thread_id)?
    {
        Settlement::WaitingForChildren
    } else if asked.agent_id.is_some()
        && agents.iter().any(|agent| agent.settlement == Some(Settlement::ResultAvailable))
    {
        Settlement::ResultAvailable
    } else {
        Settlement::Settled
    };
    Ok((state, agents))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_turns_of_a_team_are_opened_to_count_them() {
        assert!(!Db::empty().opens(DONE, "turns"));
    }
}
