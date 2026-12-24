//! Pictures of a prompt that takes the place of another. Its agent is asked for before anything goes.

use crate::{
    App, checkpoints,
    error::Result,
    providers::{models, pi},
};
use agents::Protocol;
use api::{TurnId, accounts::Account, threads::Thread};

/// Refuses them where the agent would not take them in the conversation as it is `left`, without these turns.
pub async fn check(app: &'static App, left: &Thread, turns: &[TurnId]) -> Result<()> {
    let refused = app.read(|view| models::refuse_pictures(app, view, left));
    let provider = app.providers.get(&left.provider_id)?;
    if refused.is_err() && provider.protocol == Some(Protocol::Pi) {
        let account = app.read(|view| view.get::<Account>(left.account_id))?;
        // Files of its own that come back can have another word on what it runs: then it tells itself.
        if checkpoints::touched(app, turns, &pi::told_in(&provider, &account, &left.cwd)).await? {
            return Ok(());
        }
    }
    refused
}
