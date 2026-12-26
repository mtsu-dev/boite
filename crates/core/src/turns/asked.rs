//! The turn a client asks for: what has to be there first, and why it may be refused.

use super::{check, content, made_saying, refuse_second, request_in, requests::check_request};
use crate::{
    App, accounts,
    attachments::{in_background, refuse_named, settle},
    contacts,
    error::{Result, log, refuse},
    providers,
    router::Ctx,
    store::Tx,
    team, worktrees,
};
use api::{
    threads::Thread,
    turns::{StartParams, Turn},
};
use tokio::runtime::Handle;

pub(super) fn ready(app: &'static App, asked: &mut StartParams) -> Result<()> {
    refuse_named(app, asked.thread_id, &asked.attachments)?;
    Handle::current().block_on(providers::known(app, asked.thread_id))?;
    worktrees::present(app, asked.thread_id)?;
    settle(app, &mut asked.attachments, &asked.attachment_ids)?;
    contacts::check_files(app, asked.thread_id, &asked.attachments)
}

/// The turn of a prompt that came with its conversation. Its client asks for that turn as well, and hears then why there
/// is none.
pub async fn start_first(Ctx { app, caller, client }: Ctx, mut asked: StartParams) {
    let thread = asked.thread_id;
    let started = move || {
        ready(app, &mut asked)?;
        app.write_for(caller, Some(client), |tx| start(tx, asked))
    };
    if let Err(error) = in_background(started).await {
        log!("{thread}: its first prompt did not start: {error:?}");
    }
}

/// The turn a client asks for now. One that runs already is that client's to wait for, or to add to.
pub(super) fn start(tx: &mut Tx, asked: StartParams) -> Result<Turn> {
    let thread_id = asked.thread_id;
    if let Some(request) = &asked.client_request_id {
        check_request(request)?;
        let said = content(&asked.prompt, &asked.attachments, &asked.preview_references);
        if let Some(turn) = made_saying(tx, Some(&request_in(thread_id, request)), &said)? {
            return tx.get(turn);
        }
    }
    if tx.app.ending.borrow().is_some() {
        refuse!("the core is stopping; reconnect before sending another prompt");
    }
    team::back(tx, thread_id)?;
    let thread = tx.get::<Thread>(thread_id)?;
    check(tx, &thread, asked.expected_selection_version)?;
    refuse_second(tx, &thread)?;
    accounts::check_login(tx, thread.account_id)?;
    super::start(tx, asked)
}
