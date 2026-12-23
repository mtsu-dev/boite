//! The card on which the owner says whether an agent gets the model it asked for.

use super::{change::Change, model::picked};
use crate::{
    asks::{self, Draw},
    error::Result,
    providers::{AuthKind, models},
    store::Tx,
    turns,
};
use api::{QuestionId, accounts::Account, agent::Pick, providers::Model, questions::QuestionOption, threads::Thread};
use std::time::Duration;

/// A context of this many tokens is dear to read again.
const DEAR: u64 = 100_000;

/// How long a provider keeps what it read.
const WARM: Duration = Duration::from_secs(60 * 60);

/// Whether another choice has the agent read a long conversation again, and pay for it.
pub fn is_warm(tx: &Tx, thread: &Thread) -> bool {
    thread.context.as_ref().is_some_and(|context| context.tokens > DEAR && tx.now - context.at < WARM)
}

/// Whether the model wanted has no speed like the one a conversation runs at.
pub fn slows(thread: &Thread, pick: &Pick) -> bool {
    thread.speed.is_some() && pick.speed.is_none()
}

/// The level at which the model of a conversation starts when nobody chose one.
fn usual(db: &Tx, thread: &Thread) -> Result<Option<String>> {
    let provider = db.app.providers.get(&thread.provider_id)?;
    let listed = models::offered(db, &provider, thread.account_id)?.unwrap_or_default();
    let is_own = |model: &&Model| thread.model.as_ref().map_or(model.default, |own| *own == model.id);
    Ok(listed.iter().find(is_own).and_then(|model| model.effort.as_ref()?.default.clone()))
}

/// The owner says whether a change is made, in the conversation whose agent wants it.
pub fn draw(
    tx: &mut Tx,
    (from, to): (&Thread, &Thread),
    account: &Account,
    change: &Change,
    runs: bool,
) -> Result<QuestionId> {
    let (pick, before, moves) = (&change.pick, picked(to), account.id != to.account_id);
    let slower = slows(to, pick);
    let named = |name: &str, id: String| if name.is_empty() { id } else { format!("“{name}” ({id})") };
    let (place, when) = (
        if from.id == to.id { "this conversation".into() } else { named(&to.title, to.id.to_string()) },
        match (change.now, runs) {
            (true, true) if turns::is_stopping(tx, to.id)? => "once its stopping turn ends",
            (true, true) => "now, stopping its running turn and continuing it on the new model",
            (true, false) => "now",
            _ => "from the next turn",
        },
    );
    let effort = |pick: &Pick| pick.effort.clone().unwrap_or_else(|| "default".into());
    let label = |provider: &str, pick: &Pick| {
        let speed = pick.speed.as_ref().map(|speed| format!(", {speed}")).unwrap_or_default();
        format!("{provider}/{} ({} effort{speed})", pick.model.as_deref().unwrap_or("default"), effort(pick))
    };
    let mut text = if before.model == pick.model && !moves {
        match usual(tx, to)? {
            Some(usual) if before.effort.is_none() && pick.effort.as_ref() == Some(&usual) => {
                format!("Set effort to {usual} instead of following the model default in {place} {when}?")
            }
            usual => {
                let old = before.effort.clone().or(usual).unwrap_or_else(|| "default".into());
                format!("Change effort from {old} to {} in {place} {when}?", effort(pick))
            }
        }
    } else {
        let on =
            if moves { format!(" on account {}", named(&account.label, account.id.to_string())) } else { "".into() };
        let (old, new) = (label(&to.provider_id, &before), label(&account.provider_id, pick));
        format!("Switch {place} from {old} to {new}{on} {when}?")
    };
    if change.stopped.is_some() {
        text.push_str(" Its turn already stopped for this switch and goes on once you answer.");
    }
    if moves {
        text.push_str(
            " A new session starts on that account with context from this conversation, and its usage counts there.",
        );
        if tx.app.providers.get(&account.provider_id)?.auth.kind == AuthKind::ApiKey {
            text.push_str(" That account is billed per token.");
        }
    }
    if change.warned {
        text.push_str(" The next turn may resend the entire conversation without its prompt cache.");
    }
    if slower {
        text.push_str(" This model cannot keep the current speed.");
    }
    let option = |id: &str, label: &str, about: Option<&str>| QuestionOption {
        id: id.into(),
        label: label.into(),
        description: about.map(Into::into),
    };
    let mut options = vec![option("refuse", "Keep current settings", None), option("once", "Approve once", None)];
    if (from.id == to.id || to.parent_thread_id == Some(from.id)) && !change.warned && !slower && !moves {
        let about = "Only for this agent and target, until you pick again or Boite restarts.";
        options.push(option("allow", "Allow future model and effort changes", Some(about)));
    }
    asks::draw(tx, from.id, Draw { text, options, model_switch: Some(true), ..Draw::default() })
}
