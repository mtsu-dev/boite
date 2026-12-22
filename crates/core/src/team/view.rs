//! A team as it is read: whole, one child, one result, or what there is to wait for.

use super::{Left, asking::need, child, children, config, ends::LONGEST, far, given, is_at_work};
use crate::{
    asks, council,
    error::{Result, refuse},
    letters, messages,
    router::Ctx,
    store::{Db, View},
    threads, turns,
};
use api::{
    ThreadId, TurnId,
    team::{
        Child, FolderState, Need, OwnFolder, ResultPage, ResultParams, ResultRef, Settlement, Team, WaitParams, Waited,
    },
    threads::Thread,
    turns::{Turn, Usage},
};
use rusqlite::Params;
use std::{pin::pin, time::Duration};
use tokio::time::{Instant, timeout_at};

/// The longest page of a result, in characters.
const PAGE: usize = 16_000;
const LETTERS: u32 = 100;
const HOUR: u64 = 3_600_000;

pub fn team(view: &View, thread: ThreadId) -> Result<Team> {
    let root = view.get::<Thread>(thread)?;
    let root = root.parent_thread_id.unwrap_or(root.id);
    let mut children = vec![];
    for child in self::children(view, root)? {
        // The steps of a workflow are seen in its run.
        if given(view, child.id)?.step.is_none() {
            children.push(child);
        }
    }
    let settlement = if children.iter().any(is_at_work) { Settlement::WaitingForChildren } else { Settlement::Settled };
    let latest = "WHERE seq IN (SELECT seq FROM letters WHERE (sender = ?1 OR reader = ?1) AND sender <> reader
                                 ORDER BY seq DESC LIMIT ?2) ORDER BY seq";
    let Used { turns: turns_used, usage, .. } =
        used(view, "''", "WHERE parent = ?1", [root])?.into_iter().next().unwrap_or_default();
    Ok(Team {
        root_thread_id: root,
        settlement,
        config: config(view, root)?,
        agents: children.iter().map(|child| member(view, child)).collect::<Result<_>>()?,
        native_agents: vec![],
        messages: letters::all(view, latest, (root, LETTERS))?,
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

/// A child, as its parent sees it.
pub fn member(view: &View, thread: &Thread) -> Result<Child> {
    if let Some(parent) = thread.parent_thread_id
        && let Some(away) = far::of(view, parent, thread.id)?
    {
        return away.shown();
    }
    let given = given(view, thread.id)?;
    let last_turn = turns::last(view, thread.id)?;
    let over = last_turn.as_ref().filter(|_| !is_at_work(thread));
    let result = over.map(|turn| result_of(view, turn)).transpose()?.flatten();
    let questions = asks::questions(view, Some(thread.id))?;
    let permissions = asks::permissions(view, Some(thread.id))?;
    let permissions = permissions.into_iter().map(|asked| {
        let (id, tool_name, description) = (asked.id.to_string(), asked.tool_name, asked.description);
        (asked.created_at, Need::Permission { id, tool_name, description })
    });
    let mut needs: Vec<_> = questions.iter().map(|asked| (asked.created_at, need(asked))).chain(permissions).collect();
    needs.sort_by_key(|(at, _)| *at);
    Ok(Child {
        thread: threads::one(view, thread.id)?,
        profile_id: given.profile_id,
        task: given.task,
        result: result.zip(over).map(|(result, turn)| start(&result, turn, LONGEST)),
        result_ref: over.map(|turn| ResultRef { agent_id: thread.id, turn_id: turn.id }),
        settlement: match (&last_turn, over) {
            (None, _) => Some(Settlement::Settled),
            (_, Some(_)) => Some(Settlement::ResultAvailable),
            _ => None,
        },
        needs_input: needs.into_iter().map(|(_, need)| need).collect(),
        worktree: folder(thread, given.left),
        last_turn,
        machine: None,
    })
}

/// The worktree of a child, if it has its own: one that shares the folder of its parent has the name of no branch.
pub fn folder(child: &Thread, left: Option<Left>) -> Option<OwnFolder> {
    let (thread, branch) = (child, child.branch.clone()?);
    let state = match &thread.worktree_start {
        _ if thread.worktree_removed.is_some() => FolderState::Removed,
        None => FolderState::Pending,
        Some(_) if is_at_work(thread) => FolderState::Active,
        Some(_) => FolderState::Kept,
    };
    let left = left.unwrap_or_default();
    Some(OwnFolder {
        branch,
        path: thread.cwd.clone(),
        base: thread.worktree_start.as_ref().map(|start| start.commit.clone()),
        state,
        commits: Some(left.commits),
        dirty: left.dirty.then_some(true),
        error: left.error,
    })
}

/// What a turn answered, or why it did not.
fn result_of(db: &Db, turn: &Turn) -> Result<Option<String>> {
    Ok(messages::answer(db, turn.id)?.or_else(|| turn.error.clone()))
}

/// As much of a result as fits, and how to read the rest.
pub fn start(result: &str, turn: &Turn, most: usize) -> String {
    let total = result.chars().count();
    if total <= most {
        return result.into();
    }
    let note = |at: usize| {
        let (thread, turn) = (turn.thread_id, turn.id);
        format!("\n[Cut at character {at} of {total}. The rest: boite delegate result {thread} {turn} {at}]")
    };
    let at = most.saturating_sub(note(total).chars().count());
    result.chars().take(at).collect::<String>() + &note(at)
}

/// The start of a text that a person or an agent only has to recognise.
pub fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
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
    let result = result_of(view, &turn)?.unwrap_or_else(|| "No text result was returned.".into());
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
    let end = Instant::now() + Duration::from_millis(patience);
    loop {
        // Before looking, or what happens in between would be missed.
        let mut stirred = pin!(ctx.app.stirred.notified());
        stirred.as_mut().enable();
        let (state, agents) = ctx.app.read(|view| look(view, &asked))?;
        if state != Settlement::WaitingForChildren || !ctx.app.hub.lock().knows(ctx.client) {
            return Ok(Waited { state, timed_out: false, agents });
        }
        if timeout_at(end, stirred).await.is_err() {
            return Ok(Waited { state, timed_out: true, agents });
        }
    }
}

fn look(view: &View, asked: &WaitParams) -> Result<(Settlement, Vec<Child>)> {
    if view.get::<Thread>(asked.thread_id)?.parent_thread_id.is_some() {
        refuse!("threadId: expected the parent of direct delegated children");
    }
    let members = match asked.agent_id {
        Some(id) => vec![child(view, asked.thread_id, id)?],
        None => children(view, asked.thread_id)?,
    };
    let agents = members.iter().map(|child| member(view, child)).collect::<Result<Vec<_>>>()?;
    let state = if agents.iter().any(|agent| !agent.needs_input.is_empty()) {
        Settlement::NeedsInput
    } else if members.iter().any(is_at_work) || asked.agent_id.is_none() && council::has_round(view, asked.thread_id)? {
        Settlement::WaitingForChildren
    } else if asked.agent_id.is_some() && agents.iter().any(|agent| agent.result_ref.is_some()) {
        Settlement::ResultAvailable
    } else {
        Settlement::Settled
    };
    Ok((state, agents))
}
