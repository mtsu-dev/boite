//! The passkeys that pages ask for, which the agent gives and whoever watches can refuse.

use super::{failed, limits, tabs::Held, viewers::admit};
use crate::{
    App,
    error::{Result, refuse},
    router::Ctx,
};
use api::{
    DONE, Done, ThreadId,
    browser::{Passkey, PasskeyCancelParams, PasskeyDecision, PasskeyRequest, Reply},
};
use serde_json::json;

impl Held {
    /// What its page waits for.
    pub fn asks(&self) -> Option<PasskeyRequest> {
        let page = self.tab.page();
        page.asks.as_ref().map(|asks| PasskeyRequest { tab_id: self.name.clone(), ..asks.request.clone() })
    }
}

pub async fn run(
    app: &'static App,
    thread: ThreadId,
    decision: PasskeyDecision,
    request: Option<String>,
    passkeys: Vec<Passkey>,
) -> Result<Reply> {
    let tabs = app.browsers.all_of(thread);
    if decision == PasskeyDecision::Status {
        let requests: Vec<_> = tabs.iter().filter_map(Held::asks).collect();
        return Ok(Reply { value: Some(json!({ "requests": requests })), ..Reply::default() });
    }
    let id = request.unwrap_or_default();
    let asks = |held: &&Held| held.asks().is_some_and(|request| request.id == id);
    let Some(held) = tabs.iter().find(asks) else {
        refuse!("no passkey request {id} waits in this conversation; browser passkey status lists those that do")
    };
    held.tab.wake().await.map_err(failed)?;
    let value = held.tab.answer_passkey(&id, decision, &passkeys).await.map_err(failed)?;
    Ok(Reply { tab_id: Some(held.name.clone()), value: Some(value), ..Reply::default() })
}

/// Refuses one, as a person who closes the dialog of Chrome does.
pub async fn cancel(Ctx { app, client, .. }: Ctx, asked: PasskeyCancelParams) -> Result<Done> {
    let PasskeyCancelParams { thread_id, request_id } = asked;
    admit(app, client, thread_id)?;
    if !limits::is_request(&request_id) {
        refuse!("requestId must come from browser passkey status");
    }
    run(app, thread_id, PasskeyDecision::Cancel, Some(request_id), vec![]).await?;
    Ok(DONE)
}
