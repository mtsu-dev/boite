//! The conversations that a person gave to a mochi. Each goes on by itself as the mochi would, towards a goal, and the
//! mochi hears how that ended. What is given is taken back, and is over once it is reached or put away.

use super::{
    Mochi, desk,
    facts::{self, Fact},
    wakes::remark,
    words::{capped, cut, text},
};
use crate::{
    error::{Result, refuse},
    goals,
    store::{Db, Tx},
    tasks::activity,
};
use api::{
    ThreadId,
    activity::{ActivityKind, Control, ControlParams, NewGoal, SetActivityParams},
    messages::Text,
    mochis::{EntrustParams, Entrusted, Origin, Standing},
    threads::Thread,
};
use serde_json::json;

const OBJECTIVE: &str = "Take over this work where it stands and carry it to a verified result.";
/// The characters of an answer, and of the instructions of a mochi, that another hears.
const ANSWER: usize = 8_000;
const PERSONA: usize = 2_000;

/// How work towards a goal ended.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum End {
    Reached,
    Blocked,
    Stopped,
}

pub fn of(db: &Db, only: Option<ThreadId>) -> Result<Vec<Entrusted>> {
    let sql = "SELECT thread, mochi, objective, since FROM desk
        WHERE objective IS NOT NULL AND (?1 IS NULL OR thread = ?1) ORDER BY since";
    db.all(sql, [only], |row| {
        Ok(Entrusted { thread_id: row.get(0)?, agent_id: row.get(1)?, objective: row.get(2)?, at: row.get(3)? })
    })
}

/// A person gives a conversation to a mochi, or takes it back.
pub fn entrust(tx: &mut Tx, asked: EntrustParams) -> Result<Option<Entrusted>> {
    let thread_id = asked.thread_id;
    let Some(agent_id) = asked.agent_id else { return take_back(tx, thread_id).map(|()| None) };
    let Some(thread) = tx.find::<Thread>(thread_id)?.filter(|thread| !thread.archived) else {
        refuse!("threadId: expected an existing, unarchived thread")
    };
    if thread.parent_thread_id.is_some() {
        refuse!("threadId: expected a top-level thread, not a delegated child");
    }
    if thread.agent_session_id.is_some() {
        refuse!("threadId: expected an ordinary thread, not a mochi's thread");
    }
    if thread.project_id.is_none() {
        refuse!("threadId: expected a thread that belongs to a project");
    }
    let is_active = |mochi: &Mochi| mochi.profile.own.status == Standing::Active;
    if !tx.find::<Mochi>(agent_id)?.as_ref().is_some_and(is_active) {
        refuse!("agentId: expected an active agent");
    }
    let objective = text("objective", asked.objective.as_deref().unwrap_or_default(), 4_000, false)?;
    let objective = if objective.is_empty() { OBJECTIVE.into() } else { objective };
    let goal = Some(Some(NewGoal { objective: objective.clone(), only_if_missing: false }));
    goals::set(tx, SetActivityParams { thread_id, goal, r#loop: None, attachments: vec![] })?;
    for before in of(tx, Some(thread_id))?.iter().filter(|before| before.agent_id != agent_id) {
        desk::release(tx, before.agent_id, thread_id)?;
    }
    desk::follow(tx, agent_id, thread_id, Origin::Entrusted)?;
    tx.execute("UPDATE desk SET objective = ?3 WHERE mochi = ?1 AND thread = ?2", (agent_id, thread_id, &objective))?;
    let line = format!("The user entrusted {} ({thread_id}) to you: {objective}", json!(thread.title));
    say(tx, &tx.get(agent_id)?, line)?;
    Ok(of(tx, Some(thread_id))?.pop())
}

fn say(tx: &mut Tx, mochi: &Mochi, text: String) -> Result<()> {
    remark(tx, mochi.thread(), Text { text, ..Text::default() })
}

fn take_back(tx: &mut Tx, thread_id: ThreadId) -> Result<()> {
    let is_given = put_away(tx, thread_id)?;
    if is_given && activity(tx, thread_id)?.goal.is_some() {
        goals::control(tx, ControlParams { thread_id, kind: ActivityKind::Goal, action: Control::Remove })?;
    }
    Ok(())
}

/// Nobody has what this conversation was given for any more. Says whether somebody had.
pub fn put_away(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    let given = of(tx, Some(thread))?;
    for Entrusted { agent_id, .. } in &given {
        desk::release(tx, *agent_id, thread)?;
    }
    Ok(!given.is_empty())
}

/// The goal of a conversation is reached, or its agent stopped short of it. One that is held up stays given, for it may
/// go on, and what a person or a failure stopped wakes nobody.
pub fn over(tx: &mut Tx, id: ThreadId, end: End, answer: &str) -> Result<()> {
    let Some(Entrusted { agent_id, .. }) = of(tx, Some(id))?.pop() else { return Ok(()) };
    let how = match end {
        End::Reached => "done",
        End::Blocked => "blocked",
        End::Stopped => "stopped",
    };
    let what = format!("Entrusted thread {id}, titled {}: goal {how}.", json!(tx.get::<Thread>(id)?.title));
    if end == End::Stopped {
        return say(tx, &tx.get(agent_id)?, what);
    }
    if end == End::Reached {
        desk::release(tx, agent_id, id)?;
    }
    let text = format!("{what}\nIts final answer: {}", json!(cut(answer, ANSWER)));
    // Its last word comes even if the conversation is no longer on the desk.
    let thread = Some(id).filter(|_| end == End::Blocked);
    let key = format!("goal:{id}:{how}:{}", tx.now.0);
    facts::tell(tx, agent_id, Fact { key, text, thread, needs: true, ..Fact::default() })?;
    tx.mochis_changed();
    Ok(())
}

/// What the agent of a conversation that was given to a mochi is told of it.
pub fn persona(db: &Db, thread: ThreadId) -> Result<String> {
    let Some(Entrusted { agent_id, .. }) = of(db, Some(thread))?.pop() else { return Ok(String::new()) };
    let own = db.get::<Mochi>(agent_id)?.profile.own;
    let name = &own.name;
    let role = if own.domain.is_empty() { String::new() } else { format!(" ({})", own.domain) };
    let said = capped(own.instructions.trim(), PERSONA, "");
    let (below, said) = match said.is_empty() {
        true => ("", said),
        false => (" below", format!("\n{name}'s instructions:\n{said}")),
    };
    Ok(format!(
        "Entrusted thread: the owner entrusted this conversation to their agent {name}{role}. Continue it as {name}, following that agent's instructions{below}, and end with a short summary of the result for the owner.{said}\n\n"
    ))
}
