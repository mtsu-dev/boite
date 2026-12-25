//! What can be done to a conversation right now, read from what the core already knows.

use crate::{error::Result, providers::models, store::View, turns};
use agents::Protocol;
use api::{
    accounts::Account,
    capabilities::{Capabilities, Capability, Reason, Ways},
    threads::{Thread, ThreadParams},
};
use serde_json::json;

pub fn of(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<Capabilities> {
    let thread = view.get::<Thread>(thread_id)?;
    let provider = view.app.providers.get(&thread.provider_id).ok();
    let protocol = provider.as_ref().and_then(|provider| provider.protocol);
    let can = |what: &str| provider.as_ref().is_some_and(|provider| provider.can(what));
    let has = |sql: &str| Ok::<_, crate::error::Error>(view.one::<i64>(sql, [thread_id])?.is_some());

    let account = view.find::<Account>(thread.account_id)?;
    let away = match &provider {
        Some(provider) if provider.runnable().is_ok() => account.is_none().then_some(Reason::AccountUnavailable),
        Some(provider) if !provider.enabled => Some(Reason::ProviderDisabled),
        _ => Some(Reason::ProviderUnavailable),
    };
    let archived = thread.archived.then_some(Reason::Archived);
    let busy = super::is_busy(view, thread_id)?.then_some(Reason::Busy);
    let ready = away.or(archived);
    let idle = ready.or(busy);
    let running = turns::has_running(view, thread_id)?;
    let said = has("SELECT 1 FROM messages WHERE thread = ?1 LIMIT 1")?;
    let silent = (!said).then_some(Reason::NoHistory);
    let ended = has("SELECT 1 FROM turns WHERE thread = ?1 AND data ->> 'checkpoint' IS NOT NULL LIMIT 1")?;
    let lost = (!ended).then_some(Reason::NoCheckpoint);
    let request = |table| {
        Ok::<_, crate::error::Error>(
            (!has(&format!("SELECT 1 FROM {table} WHERE thread = ?1"))?).then_some(Reason::NoRequest),
        )
    };

    let empty = thread.session_id.is_none().then_some(Reason::NoSession);
    // As one of the Boite before this one, whose agent did not start here yet: a client sends its prompt as it is.
    let unlisted = turns::needs_list(view.app, view, &thread)?.then_some(Reason::Unsupported);

    let known = protocol.is_some();
    let sees = match (&provider, &account) {
        (Some(provider), Some(account)) => {
            let to = models::To { model: thread.model.as_deref(), cwd: Some(&thread.cwd), thread: Some(&thread) };
            models::blind(view.app, view, provider, account, &to)?.is_none()
        }
        _ => can("images"),
    };
    let goes_back = protocol.is_some_and(Protocol::goes_back);
    // One that is put away can still be copied, not cut. That of a mochi has no other beside it.
    let own = thread.agent_session_id.map(|_| Reason::AgentSession);
    let (fork, rewind) = (own.or(away).or(silent), archived.or(busy).or(silent));
    Ok(Capabilities {
        thread_id,
        provider_id: thread.provider_id,
        protocol: protocol.and_then(|protocol| json!(protocol).as_str().map(Into::into)),
        selection_version: thread.selection_version,
        steering: capability(
            provider.as_ref().is_some_and(|provider| provider.steers()),
            ready.or((!running).then_some(Reason::NotRunning)),
        ),
        compaction: capability(known, idle.or(empty).or(unlisted)),
        images: capability(sees, if running { ready } else { idle }),
        plan: capability(can("planMode"), idle),
        approvals: capability(can("approvals"), request("permissions")?),
        questions: capability(known, request("questions")?),
        btw: capability(protocol.is_some_and(Protocol::answers_bare), ready),
        session_preparation: capability(protocol.is_some_and(Protocol::starts_ahead), idle),
        fork: Ways { native: capability(goes_back, fork.or(lost)), seeded: capability(known, fork) },
        rewind: Ways { native: capability(goes_back, rewind.or(lost)), seeded: capability(known, rewind) },
        background_observations: capability(known, None),
    })
}

fn capability(supported: bool, reason: Option<Reason>) -> Capability {
    let reason = if supported { reason } else { Some(Reason::Unsupported) };
    Capability { supported, available: reason.is_none(), reason }
}
