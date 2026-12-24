//! The machine that an agent names, and what that agent reads when it does not do what was asked.

use super::OFF;
use crate::{
    App,
    error::{Error, Result, log, refuse},
    group::{
        self, Member,
        ask::{self, Operation},
    },
    store::View,
};

/// A name as an agent writes it: a space is a dash.
pub fn dashed(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Capitals do not matter.
fn folded(name: &str) -> String {
    dashed(name).to_lowercase()
}

/// Whether an agent means this machine: by its name, its core or the start of that.
pub fn is_called(Member { card, .. }: &Member, wanted: &str) -> bool {
    goes_by((&card.name, &card.core_id), wanted)
}

/// The same of the name and the core of any machine, this one included.
pub fn goes_by((name, core): (&str, &str), wanted: &str) -> bool {
    let wanted = wanted.trim();
    let is_start = wanted.len() >= 6 && wanted.chars().all(|letter| matches!(letter, '0'..='9' | 'a'..='f'));
    core == wanted || folded(name) == folded(wanted) || is_start && core.starts_with(wanted)
}

/// Another machine of the group by its name, its core or the start of that. `what` is the method that asks.
pub fn named(view: &View, wanted: &str, what: &str) -> Result<Member> {
    let (wanted, own) = (wanted.trim(), group::own_name());
    let others = group::others(view, view.app)?;
    if group::roster(view)?.is_none() {
        refuse!("{what}.machine: this machine is in no group; --machine names another machine of its group");
    }
    let mut found: Vec<_> = others.iter().filter(|other| is_called(other, wanted)).collect();
    if view.app.keys.id == wanted || found.is_empty() && folded(&own) == folded(wanted) {
        refuse!("{what}.machine: {own} is this machine; leave --machine out");
    }
    match found.len() {
        0 if others.is_empty() => {
            refuse!("{what}.machine: no machine {wanted} in this group; it has no other machine")
        }
        0 => {
            let names = others.iter().map(|other| called(&others, other)).collect::<Vec<_>>().join(", ");
            refuse!("{what}.machine: no machine {wanted} in this group; the others are {names}")
        }
        1 => Ok(found.remove(0).clone()),
        many => {
            let ids = found.iter().map(|it| start(&it.card.core_id)).collect::<Vec<_>>().join(", ");
            refuse!("{what}.machine: {many} machines are named {wanted}; name one by a core id prefix: {ids}")
        }
    }
}

fn start(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// How an agent names a machine: by its name, unless another one has the same.
pub fn called(others: &[Member], one: &Member) -> String {
    let own = folded(&one.card.name);
    let has_it = |name: &str| folded(name) == own;
    let twice = others.iter().any(|other| other.card.core_id != one.card.core_id && has_it(&other.card.name));
    if twice || has_it(&group::own_name()) {
        return start(&one.card.core_id).into();
    }
    dashed(&one.card.name)
}

/// What is asked of a machine, in the words of an agent that hears that it was not done.
pub struct Wish {
    /// "... is too old to `what`", "... does not let the other machines of its group `lets`".
    pub what: &'static str,
    pub lets: &'static str,
    /// What an agent says the setting of that machine is for.
    pub why: &'static str,
    /// What is true if it was only out of reach.
    pub then: String,
}

/// Asks a machine, and says why it does not do it in words that an agent can act on.
pub async fn ask<O: Operation>(app: &'static App, to: &Member, body: &O::Body, wish: Wish) -> Result<O::Answer> {
    let error = match ask::ask::<O>(app, to, body).await {
        Ok(answer) => return Ok(answer),
        Err(error) => error,
    };
    let (name, Wish { what, lets, why, then }) = (&to.card.name, wish);
    Err(match error {
        Error::Refused(reason) if reason == OFF => Error::Refused(format!(
            "{name} does not let the other machines of its group {lets}; propose the switch to the user with boite \
             settings request groupThreads true --machine {} --why \"<{why}>\"",
            app.read(|view| Ok(called(&group::others(view, app)?, to)))?
        )),
        Error::Refused(reason) if is_unknown(&reason) => Error::Refused(format!(
            "Boite on {name} is too old to {what}; the owner updates it in Settings, Machines and updates"
        )),
        Error::Refused(reason) => Error::Refused(format!("{name}: {reason}")),
        Error::Unavailable(reason) => Error::Unavailable(format!("{reason}{then}")),
        error => {
            log!("{} of {name}: {error:?}", O::NAME);
            unread(to)
        }
    })
}

/// Whether a machine refused what it was asked for because its Boite does not know it.
pub fn is_unknown(reason: &str) -> bool {
    reason.starts_with("operation: expected") || reason.starts_with("This machine does not know")
}

/// It answered, but what it said makes no sense.
pub fn unread(from: &Member) -> Error {
    let name = &from.card.name;
    Error::Unavailable(format!("{name} gave an answer this machine does not read; update Boite on both machines"))
}
