//! A child elsewhere that does a step of a workflow. Its run asks for it, stops it and hears of it, and nobody else
//! counts it among the subagents of the conversation.

use super::{
    Away, Guest, halt, next,
    there::{self, By},
    unread,
    wire::{Before, Ended, Used, Words},
};
use crate::{
    App, Caller,
    error::{Result, refuse},
    group::ask as operations,
    store::{Db, Tx, View},
    team,
    workflows::StepOf,
};
use api::{
    ThreadId, TurnId,
    letters::Origin,
    team::{ResultParams, SpawnParams},
    turns::Turn,
    workflows::Correction,
};
use serde::{Deserialize, Serialize};

/// How much of an answer the result of a step is looked for in, in characters.
const ANSWER: usize = 64_000;
const PAGE: usize = 16_000;

/// What the row of a child has when it does a step.
#[derive(Clone, Serialize, Deserialize)]
pub struct Work {
    pub step: StepOf,
    /// The number of the stop of its run, and the turn that was at work.
    #[serde(default)]
    pub halted: Option<(i64, Option<TurnId>)>,
    /// Why the turn that left work running will say no more, in the words of its machine.
    #[serde(default)]
    pub interruption: Option<(TurnId, String)>,
    /// The turn whose whole answer is asked for, and whether that was for a result it could already have.
    #[serde(default)]
    pub reading: Option<(TurnId, bool)>,
}

/// Has another machine do a step. The same request gets the child that it already started.
pub async fn start(app: &'static App, step: StepOf, asked: SpawnParams, machine: &str) -> Result<Away> {
    there::start(app, By { caller: Caller::Core, client: None, step: Some(step) }, asked, machine).await
}

/// The conversation that a step is to be for, unless its team is held.
pub fn root(db: &Db, root: ThreadId) -> Result<api::threads::Thread> {
    if team::paused(db, root)?.is_some() {
        refuse!("subagents are paused for this thread; the owner resumes them in Subagents > Settings");
    }
    db.get(root)
}

/// The child that does what `request` asked for.
pub fn find(db: &Db, root: ThreadId, request: &str) -> Result<Option<Away>> {
    db.find::<Away>(format!("{root}:{request}"))
}

/// Stops one, as soon as its machine can hear of it and says which it is.
pub fn stop(tx: &mut Tx, root: ThreadId, request: &str) -> Result<()> {
    let Some(mut away) = find(tx, root, request)? else { return Ok(()) };
    let at_work = away.state.as_ref().and_then(|state| state.last_turn.as_ref());
    let at_work = at_work.filter(|turn| turn.finished_at.is_none()).map(|turn| turn.id);
    let seq = next(tx.now, away.seq);
    match &mut away.work {
        Some(work) if work.halted.is_none() => work.halted = Some((seq, at_work)),
        _ => return Ok(()),
    }
    halt(tx, away, false, false)
}

/// The turn that the stop of a step ended here.
pub fn ended(view: &View, guest: &Guest) -> Result<Option<Ended>> {
    let Some((seq, turn)) = guest.ended else { return Ok(None) };
    let turn = view.find::<Turn>(turn)?;
    Ok(turn.map(|Turn { id, finished_at, usage, .. }| Ended { seq, turn: Used { id, finished_at, usage } }))
}

/// All that a turn answered, as far as a result is looked for.
pub async fn answer(app: &'static App, away: &Away, turn_id: TurnId) -> Result<String> {
    let Some(agent_id) = away.child else { return Ok(String::new()) };
    let (mut text, mut at) = (String::new(), 0);
    loop {
        let asked = ResultParams { thread_id: away.parent, agent_id, turn_id, offset: Some(at), limit: Some(PAGE) };
        let page = there::read(app, away.clone(), asked).await?;
        text += &page.text;
        match page.next_offset {
            None => return Ok(text),
            Some(next) if next >= ANSWER => return Ok(text),
            Some(next) if next > at && !page.text.is_empty() => at = next,
            Some(_) => return Err(unread(&app.read(|view| away.member(view))?)),
        }
    }
}

/// Has a step answer again, in the shape that it was to have.
pub async fn correct(app: &'static App, away: &Away, asked: Correction) -> Result<()> {
    let (to, away) = app.write(|tx| {
        root(tx, away.parent)?;
        let now = tx.now;
        let away = tx.edit(away.id.clone(), |away: &mut Away| away.seq = next(now, away.seq))?;
        Ok((away.member(tx)?, away))
    })?;
    let Some(child_id) = away.child else { return Ok(()) };
    let words = Words {
        parent_id: away.parent,
        child_id,
        request_id: asked.request_id,
        text: asked.text,
        origin: Origin::Agent,
        seq: Some(away.seq),
        last: Before::default(),
        earlier_stops: vec![],
    };
    super::ask::<operations::Steer>(app, &to, &words, there::steering()).await.map(drop)
}
