//! The models that refuse the passes over a memory for a reason that lasts: a limit, a login that is over, a budget
//! that is spent.
//!
//! Such a model is let be until it may be back, as a conversation waits for its plan. Meanwhile a pass runs on another
//! one that its mochi may use, or what it was to read waits. Then one pass tries it again for all the mochis of the
//! account. Its person hears of it once, until a pass on it ends well.

use super::{
    Mochi, all, memory,
    pass::{self, Pass},
    tidy,
    words::start,
};
use crate::{
    error::Result,
    logs::story,
    store::{Document, Tx},
    timers::{self, Timer},
};
use api::{AccountId, Time, accounts::Account, turns::Turn};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

/// How long one is let be when nobody says when it is back.
const LET_BE: Duration = Duration::from_secs(60 * 60);
/// A plan is back a little after its provider says so.
const MARGIN: Duration = Duration::from_secs(60);
/// The characters of a reason that a person reads.
const REASON: usize = 200;

/// Those of an account, by their names, each with when it may be tried again. One leaves as it answers.
#[derive(Default, Serialize, Deserialize)]
struct Refused(BTreeMap<String, Time>);

impl Document for Refused {
    const NAME: &'static str = "refused";
    type Id = AccountId;
}

impl Refused {
    fn keep(&self, tx: &mut Tx, account: AccountId) -> Result<()> {
        if self.0.is_empty() {
            Self::forget(tx, account)?;
            return timers::unset(tx, &Timer::Refused(account));
        }
        self.put(tx, account)?;
        // One that is due already waits for a pass that has something to read.
        match self.0.values().filter(|until| **until > tx.now).min() {
            Some(next) => timers::set(tx, &Timer::Refused(account), *next),
            None => timers::unset(tx, &Timer::Refused(account)),
        }
    }
}

fn name(model: Option<&String>) -> String {
    model.cloned().unwrap_or_default()
}

/// Whether a model is let be for now.
pub fn is_let_be(tx: &Tx, account: AccountId, model: Option<&String>) -> Result<bool> {
    let Refused(models) = Refused::of(tx, account)?;
    Ok(models.get(&name(model)).is_some_and(|until| *until > tx.now))
}

/// A pass begins. On one that refused the last, the others wait for how it goes.
pub fn tried(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let account = turn.execution.account_id;
    let mut refused = Refused::of(tx, account)?;
    let until = tx.now + LET_BE;
    let Some(known) = refused.0.get_mut(&name(turn.execution.model.as_ref())) else { return Ok(()) };
    *known = until;
    refused.keep(tx, account)
}

/// One answered: what waited for it can be read.
pub fn answered(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let account = turn.execution.account_id;
    let mut refused = Refused::of(tx, account)?;
    if refused.0.remove(&name(turn.execution.model.as_ref())).is_none() {
        return Ok(());
    }
    refused.keep(tx, account)?;
    let now = tx.now;
    timers::set(tx, &Timer::Refused(account), now)
}

/// The person asks for a pass now, whatever refused the last.
pub fn try_again(tx: &mut Tx, account: AccountId) -> Result<()> {
    let mut refused = Refused::of(tx, account)?;
    if refused.0.is_empty() {
        return Ok(());
    }
    let now = tx.now;
    refused.0.values_mut().for_each(|until| *until = now);
    refused.keep(tx, account)
}

/// A turn failed, as every other on its model will until it is back. Answers whether it is that of a pass over a memory,
/// which then ends and waits here.
pub fn refuse(tx: &mut Tx, turn: &Turn, back: Option<Time>, why: &str) -> Result<bool> {
    let Some(pass) = tx.find::<Pass>(turn.thread_id)?.filter(|pass| pass.purpose.writes()) else { return Ok(false) };
    let (account, model) = (turn.execution.account_id, name(turn.execution.model.as_ref()));
    let mut refused = Refused::of(tx, account)?;
    let until = back.map_or(tx.now + LET_BE, |back| back + MARGIN);
    let is_known = refused.0.insert(model.clone(), until).is_some();
    refused.keep(tx, account)?;
    if is_known {
        return Ok(true);
    }
    let mochi = tx.get::<Mochi>(pass.mochi)?;
    let label = tx.get::<Account>(account)?.label;
    // Nobody named the default one of an agent.
    let model = if model.is_empty() { tx.app.providers.get(&turn.execution.provider_id)?.name.clone() } else { model };
    let said = start(why, REASON);
    let said = match pass::choice(tx, &mochi)? {
        Some(_) => format!(
            "{model} refuses to write the memory of your mochis on the account {label}. Each mochi writes its memory with its own model meanwhile. Look at this account in Settings, Providers. It said: {said}"
        ),
        None => format!(
            "{model} refuses to write the memory of your mochis on the account {label}. Your mochis learn nothing new for now, and what was said waits until it is back. Look at this account in Settings, Providers. It said: {said}"
        ),
    };
    tx.then(move |_| story::refused(said));
    Ok(true)
}

/// One may be back: what waits is read. The first pass tries it, and the others wait for how that goes.
pub fn due(tx: &mut Tx, account: AccountId) -> Result<()> {
    Refused::of(tx, account)?.keep(tx, account)?;
    for mochi in all(tx)? {
        memory::resume(tx, &mochi)?;
    }
    tidy::consider(tx)
}
