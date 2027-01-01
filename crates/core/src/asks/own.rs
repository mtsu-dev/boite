//! What Boite itself asks a person to allow, for something that it does for an agent. The mode of the conversation says
//! nothing about it: a person answers, or nobody does.

use super::{Held, always, decide, request};
use crate::{
    App,
    error::{Result, log},
    messages,
    store::Tx,
    team, threads, turns,
};
use api::{
    RequestId, ThreadId,
    messages::{Decision, Part},
    permissions::Permission,
    threads::Thread,
};
use serde_json::Value;
use std::time::Duration;
use tokio::{
    sync::oneshot,
    time::{Instant, timeout_at},
};

/// How Boite calls its own, which no agent does.
const MARK: &str = "boite:";
/// How long one of our tools waits for a person's word: as long as an agent waits for the tool.
const PATIENCE: Duration = Duration::from_secs(24 * 60 * 60);

/// A card that stands for as long as this does.
pub struct Own {
    app: &'static App,
    id: RequestId,
    until: Instant,
    answer: oneshot::Receiver<Decision>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Allowed,
    Declined,
    /// Nobody did in time, or its turn is over.
    Nothing,
}

impl Own {
    /// Shows a card in the turn that runs, unless the person allowed the very same for good. There is none where no turn
    /// does, or where nobody would see it.
    pub fn ask(
        app: &'static App,
        thread_id: ThreadId,
        tool: &str,
        input: Value,
        about: &str,
        patience: Duration,
    ) -> Result<Option<Self>> {
        let (tell, answer) = oneshot::channel();
        let id = RequestId::new();
        let is_shown = app.write(|tx| {
            let Some(turn) = turns::running(tx, thread_id)? else { return Ok(false) };
            if team::is_unattended(tx, thread_id)? {
                return Ok(false);
            }
            let (tool_name, now, turn_id) = (tool.to_string(), tx.now, turn.id);
            let description = Some(about.into());
            let asked =
                Permission { id, thread_id, turn_id, tool_name, input, description, created_at: now, folder: None };
            if always::covers(tx, &tx.get::<Thread>(thread_id)?, &asked, None)? {
                let _ = tell.send(Decision::Allow);
                return Ok(true);
            }
            let part = Part::Permission {
                request_id: id,
                tool_name: asked.tool_name.clone(),
                decision: None,
                unanswered: None,
                by_script: None,
                started_at: Some(now),
                finished_at: None,
            };
            let place = messages::card(tx, thread_id, turn_id, part)?;
            request(tx, Held { asked, ask: format!("{MARK}{id}"), place, path: None, is_root: false })?;
            threads::count_asks(tx, thread_id)?;
            app.approvals.lock().insert(id, tell);
            Ok(true)
        })?;
        Ok(is_shown.then(|| Self { app, id, until: Instant::now() + patience, answer }))
    }

    /// What the person said. It may be waited for again when a wait was given up.
    pub async fn answer(&mut self) -> Said {
        match timeout_at(self.until, &mut self.answer).await {
            Ok(Ok(Decision::Allow)) => Said::Allowed,
            Ok(Ok(Decision::Deny)) => Said::Declined,
            Ok(Err(_)) | Err(_) => Said::Nothing,
        }
    }
}

impl Drop for Own {
    /// Nobody waits for it any more.
    fn drop(&mut self) {
        if self.app.approvals.lock().remove(&self.id).is_none() {
            return;
        }
        let closed = self.app.write(|tx| {
            let Some(held) = tx.find::<Held<Permission>>(self.id)? else { return Ok(()) };
            close(tx, &held)
        });
        if let Err(error) = closed {
            log!("a card of Boite stays open: {error:?}");
        }
    }
}

/// Whether a person lets one of Boite's own tools go on. The agent waits for the tool and knows nothing of the question.
pub async fn allowed(app: &'static App, thread: ThreadId, tool: &str, input: Value, why: &str) -> Result<bool> {
    let Some(mut own) = Own::ask(app, thread, tool, input, why, PATIENCE)? else { return Ok(false) };
    Ok(own.answer().await == Said::Allowed)
}

fn close(tx: &mut Tx, held: &Held<Permission>) -> Result<()> {
    decide(tx, held, Decision::Deny, true)?;
    threads::count_asks(tx, held.asked.thread_id)
}

/// Those that the last core asked, for something that it no longer does.
pub fn close_all(tx: &mut Tx) -> Result<()> {
    tx.rows::<Held<Permission>>("", [])?.iter().filter(|held| is_own(held)).try_for_each(|held| close(tx, held))
}

pub(super) fn is_own(held: &Held<Permission>) -> bool {
    held.ask.starts_with(MARK)
}

/// Whoever waits hears what a person said, or that nobody did.
pub(super) fn tell(tx: &mut Tx, id: RequestId, said: Option<Decision>) {
    tx.then(move |app| {
        let waiting = app.approvals.lock().remove(&id);
        if let (Some(waiting), Some(said)) = (waiting, said) {
            let _ = waiting.send(said);
        }
    });
}
