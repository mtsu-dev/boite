//! What one of Boite's own tools asks before it does something for an agent. The agent waits for the tool and knows
//! nothing of the question.

use super::{Held, decide, request};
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
};
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashMap;
use tokio::sync::oneshot;

/// What such a request has where another has the agent's name for it.
pub(super) const OURS: &str = "boite";

/// The tools that wait, by their requests.
pub type Waiting = Mutex<HashMap<RequestId, oneshot::Sender<bool>>>;

/// Whether the person lets a tool go on. Nobody is asked where nobody looks.
pub async fn allowed(app: &'static App, thread: ThreadId, tool: &str, input: Value, why: &str) -> Result<bool> {
    let id = RequestId::new();
    let (says, said) = oneshot::channel();
    app.asked.lock().insert(id, says);
    // Also when whoever asked does not wait any more.
    let _over = Over(app, id);
    let asked = app.write(|tx| ask(tx, id, thread, tool, input, why))?;
    Ok(asked && said.await.unwrap_or(false))
}

fn ask(tx: &mut Tx, id: RequestId, thread_id: ThreadId, tool: &str, input: Value, why: &str) -> Result<bool> {
    let Some(turn) = turns::running(tx, thread_id)? else { return Ok(false) };
    let (now, is_refused) = (tx.now, team::is_unattended(tx, thread_id)?);
    let part = Part::Permission {
        request_id: id,
        tool_name: tool.into(),
        decision: is_refused.then_some(Decision::Deny),
        unanswered: is_refused.then_some(true),
        started_at: Some(now),
        finished_at: is_refused.then_some(now),
    };
    let place: Place = messages::card(tx, thread_id, turn.id, part)?;
    if !is_refused {
        let (tool_name, description) = (tool.into(), Some(why.into()));
        let asked = Permission { id, thread_id, turn_id: turn.id, tool_name, input, description, created_at: now };
        request(tx, Held { asked, ask: OURS.into(), place })?;
        threads::count_asks(tx, thread_id)?;
    }
    Ok(!is_refused)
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
