//! Another model or effort for the turn that goes on after a used up plan. It is for this turn: the conversation keeps
//! its own.

use crate::{
    error::{Result, refuse},
    providers::models,
    store::Tx,
    threads::selection,
};
use api::{
    agent::Pick,
    providers::{Model, resolve},
    threads::Thread,
    turns::{ResumeParams, Turn},
};

type Choice = (Option<String>, Option<String>);

/// What a model and an effort are by the model's own name: another name of it may say an effort too.
fn plain(listed: &[Model], (model, effort): Choice) -> Choice {
    match model.as_deref().and_then(|model| resolve(listed, model)) {
        Some((model, alias)) => (Some(model.id.clone()), effort.or_else(|| alias?.effort.clone())),
        None => (model, effort),
    }
}

fn listed(tx: &Tx, thread: &Thread) -> Result<Vec<Model>> {
    let provider = tx.app.providers.get(&thread.provider_id)?;
    models::known(tx, &provider, thread.account_id)
}

/// The conversation as this turn runs it, when that is not how it is.
pub fn choose(tx: &Tx, thread: &Thread, asked: &ResumeParams, limited: bool) -> Result<Option<Thread>> {
    let listed = listed(tx, thread)?;
    let own = plain(&listed, (thread.model.clone(), thread.effort.clone()));
    let named = asked.model.clone().unwrap_or_else(|| own.0.clone());
    let (model, mut effort) = plain(&listed, (named, asked.effort.clone().flatten()));
    let is_same = model == own.0;
    // An effort is one of its model.
    if is_same && asked.effort.is_none() && effort.is_none() {
        effort.clone_from(&own.1);
    }
    if is_same && effort == own.1 {
        return Ok(None);
    }
    if !limited || thread.agent_session_id.is_some() {
        refuse!(
            "the model or reasoning effort can only change when resuming an ordinary conversation after a usage limit"
        );
    }
    let provider = tx.app.providers.get(&thread.provider_id)?;
    let pick = selection::check(tx, &provider, thread.account_id, Pick { model, effort, speed: None }, Some(thread))?;
    let speed = thread.speed.clone().filter(|_| is_same);
    Ok(Some(Thread { model: pick.model, effort: pick.effort, speed, ..thread.clone() }))
}

/// Refuses to say again that a turn goes on, with another choice than the one it went on with.
pub fn check_again(tx: &Tx, thread: &Thread, turn: &Turn, asked: &ResumeParams) -> Result<()> {
    let listed = listed(tx, thread)?;
    let ran = plain(&listed, (turn.execution.model.clone(), turn.execution.effort.clone()));
    let named = asked.model.clone().unwrap_or_else(|| ran.0.clone());
    let (model, effort) = plain(&listed, (named, asked.effort.clone().flatten()));
    if model != ran.0 {
        refuse!({ "says": "resumed-model" }, "this turn already resumed on another model");
    }
    if effort != ran.1 && (asked.effort.is_some() || effort.is_some()) {
        refuse!({ "says": "resumed-effort" }, "this turn already resumed with another reasoning effort");
    }
    Ok(())
}
