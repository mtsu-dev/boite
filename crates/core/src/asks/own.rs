//! What one of Boite's own tools asks before it does something for an agent. The agent waits for the tool and knows
//! nothing of the question.

use super::{Held, always, decide, request};
use crate::{
    App,
    error::{Result, log},
    messages::{self, Place},
    store::Tx,
    team, threads, turns,
};
use api::{
    RequestId, ThreadId,
    messages::{Decision, Part},
    permissions::Permission,
    threads::Thread,
};
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashMap;
use tokio::sync::oneshot;

/// What such a request has where another has the agent's name for it.
pub(super) const OURS: &str = "boite";

/// The tools that wait, by their requests.
pub type Waiting = Mutex<HashMap<RequestId, oneshot::Sender<bool>>>;

/// Whether the person lets a tool go on, now or [for good](always). Nobody is asked where nobody looks.
pub async fn allowed(app: &'static App, thread: ThreadId, tool: &str, input: Value, why: &str) -> Result<bool> {
    let id = RequestId::new();
    let (says, said) = oneshot::channel();
    app.asked.lock().insert(id, says);
    // Also when whoever asked does not wait any more.
    let _over = Over(app, id);
    match app.write(|tx| ask(tx, id, thread, tool, input, why))? {
        Some(decision) => Ok(decision == Decision::Allow),
        None => Ok(said.await.unwrap_or(false)),
    }
}

/// Shows the question. Gives the answer, if nobody has to be asked.
fn ask(
    tx: &mut Tx,
    id: RequestId,
    thread_id: ThreadId,
    tool: &str,
    input: Value,
    why: &str,
) -> Result<Option<Decision>> {
    let Some(turn) = turns::running(tx, thread_id)? else { return Ok(Some(Decision::Deny)) };
    let (now, thread, is_refused) = (tx.now, tx.get::<Thread>(thread_id)?, team::is_unattended(tx, thread_id)?);
    let (tool_name, description) = (tool.to_string(), Some(why.into()));
    let asked =
        Permission { id, thread_id, turn_id: turn.id, tool_name, input, description, created_at: now, folder: None };
    let is_allowed = !is_refused && always::covers(tx, &thread, &asked, None)?;
    let decision = if is_allowed { Some(Decision::Allow) } else { is_refused.then_some(Decision::Deny) };
    let part = Part::Permission {
        request_id: id,
        tool_name: tool.into(),
        decision,
        unanswered: is_refused.then_some(true),
        started_at: Some(now),
        finished_at: decision.map(|_| now),
    };
    let place: Place = messages::card(tx, thread_id, turn.id, part)?;
    if decision.is_none() {
        request(tx, Held { asked, ask: OURS.into(), place, path: None, is_root: false })?;
        threads::count_asks(tx, thread_id)?;
    }
    Ok(decision)
}

/// Tells the tool what was decided, if one waits.
pub(super) fn tell(tx: &mut Tx, id: RequestId, given: Decision) {
    tx.then(move |app| {
        if let Some(says) = app.asked.lock().remove(&id) {
            let _ = says.send(given == Decision::Allow);
        }
    });
}

struct Over(&'static App, RequestId);

impl Drop for Over {
    fn drop(&mut self) {
        let Self(app, id) = *self;
        // It was answered, or is only just asked.
        if app.asked.lock().remove(&id).is_none() {
            return;
        }
        let gone = app.write(|tx| {
            let Some(held) = tx.find::<Held<Permission>>(id)? else { return Ok(()) };
            decide(tx, &held, Decision::Deny, true)?;
            threads::count_asks(tx, held.asked.thread_id)
        });
        if let Err(error) = gone {
            log!("the request {id} stays: {error:?}");
        }
    }
}

/// The tools that asked are gone with the last core.
pub fn recover(tx: &mut Tx) -> Result<()> {
    for held in tx.rows::<Held<Permission>>("WHERE data ->> 'ask' = ?1", [OURS])? {
        decide(tx, &held, Decision::Deny, true)?;
        threads::count_asks(tx, held.asked.thread_id)?;
    }
    Ok(())
}
