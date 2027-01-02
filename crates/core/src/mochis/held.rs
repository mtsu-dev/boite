//! What would begin a turn in the conversation of a mochi with nobody asking, while that one may begin none: something
//! its agent left running ended, a letter came, its goal goes on.
//!
//! It stays where it is and the conversation says so, once. It goes on as soon as the mochi [may](release) begin turns.

use super::{
    Mochi,
    allowed::may_go_on,
    household, of_thread, schedule,
    wakes::{is_spent, remark, spent_today},
};
use crate::{
    error::Result,
    store::{Document, Tx},
    threads,
    timers::{self, Timer},
    turns,
};
use api::{ThreadId, Time, messages::Text, mochis::Standing, threads::Thread};
use serde::{Deserialize, Serialize};

/// Where such a turn comes from.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Background,
    Resume,
    Letters,
    Team,
    Pulls,
    Goal,
}

impl Source {
    fn named(self) -> &'static str {
        match self {
            Self::Background => "the turn its background work asked for",
            Self::Resume => "the automatic resume",
            Self::Letters => "a message from another thread",
            Self::Team => "the results of its subagents or a workflow",
            Self::Pulls => "news of a pull request",
            Self::Goal => "the next turn of its goal",
        }
    }
}

/// What a mochi was already said to hold.
#[derive(Default, Serialize, Deserialize)]
struct Held(Vec<Source>);

impl Document for Held {
    const NAME: &'static str = "held";
    type Id = ThreadId;
}

/// Why a mochi begins no turn, what sets it free, and when that comes by itself.
fn why(tx: &Tx, mochi: &Mochi) -> Result<Option<(String, String, Option<Time>)>> {
    let (name, thread) = (mochi.name(), mochi.thread());
    let row = tx.get::<Thread>(thread)?;
    let provider = tx.app.providers.get(&row.provider_id)?;
    let (why, after) = match mochi.profile.own.status {
        Standing::Archived => (format!("{name} is archived"), "It will not run.".into()),
        Standing::Paused => (format!("{name} is paused"), format!("It runs once {name} resumes.")),
        Standing::Active if household(tx)?.limits.paused => {
            ("mochis are paused".into(), "It runs once mochis resume.".into())
        }
        Standing::Active if provider.is_off() => (
            format!("{} is turned off on this machine", provider.name),
            format!(
                "It runs once {} is turned on in Settings > Providers, or {name} moves to another model.",
                provider.name
            ),
        ),
        Standing::Active if !may_go_on(tx, &row)? => (
            format!("{name} may no longer use its account or its model"),
            format!("It runs once {name} may again, or moves to another model."),
        ),
        Standing::Active if is_spent(tx, mochi)? => {
            let (spent, budget) = (spent_today(tx.app, tx, thread, tx.now)?, mochi.config().daily_budget_usd);
            let budget = budget.unwrap_or_default();
            let why = format!("today's turns cost ${spent:.2}, past the daily budget of ${budget:.2}");
            let after = "It runs tomorrow, or once the budget is raised.".into();
            return Ok(Some((why, after, Some(schedule::tomorrow(tx.now)))));
        }
        Standing::Active => return Ok(None),
    };
    Ok(Some((why, after, None)))
}

/// Whether it is the conversation of a mochi that may begin no turn now. Nothing is said of it.
pub fn is_held(tx: &Tx, thread: ThreadId) -> Result<bool> {
    of_thread(tx, thread)?.map_or(Ok(false), |mochi| Ok(why(tx, &mochi)?.is_some()))
}

/// Whether a turn from there has to wait. It is asked only for one that would begin now.
pub fn holds(tx: &mut Tx, thread: ThreadId, from: Source) -> Result<bool> {
    let Some(mochi) = of_thread(tx, thread)? else { return Ok(false) };
    let Some((why, after, until)) = why(tx, &mochi)? else { return Ok(false) };
    let Held(mut held) = Held::of(tx, thread)?;
    if held.contains(&from) {
        return Ok(true);
    }
    held.push(from);
    Held(held).put(tx, thread)?;
    if let Some(until) = until {
        timers::set(tx, &Timer::Facts(mochi.profile.id), until)?;
    }
    let after = if from == Source::Resume { "It was dropped." } else { &after };
    remark(tx, thread, Text { text: format!("Held {}: {why}. {after}", from.named()), ..Text::default() })?;
    Ok(true)
}

/// Has what was held begin, if the mochi may again. Whether something still waits.
pub fn release(tx: &mut Tx, mochi: &Mochi) -> Result<bool> {
    let thread = mochi.thread();
    if Held::of(tx, thread)?.0.is_empty() {
        return Ok(false);
    }
    if threads::is_busy(tx, thread)? {
        return Ok(true);
    }
    if let Some((.., until)) = why(tx, mochi)? {
        // What holds it now may be another thing than what held it first.
        if let Some(until) = until {
            timers::set(tx, &Timer::Facts(mochi.profile.id), until)?;
        }
        return Ok(true);
    }
    Held::forget(tx, thread)?;
    turns::take_up_rest(tx, thread)?;
    Ok(false)
}
