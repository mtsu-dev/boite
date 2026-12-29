//! How a mochi is, for the line a person reads of it.

use super::{Mochi, allowed, words::line};
use crate::{
    asks,
    error::Result,
    messages,
    providers::models,
    store::{Db, Document, Tx, View},
    turns,
};
use api::{
    AccountId, ThreadId, TurnId,
    accounts::Account,
    messages::Tool,
    mochis::{Standing, State},
    providers::Model,
    threads::{Phase, Thread, ThreadStatus},
    turns::{Operation, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, hash_map::Entry};

pub fn state(view: &View, mochi: &Mochi, thread: Option<&Thread>, paused: bool, has_problem: bool) -> Result<State> {
    let status = thread.map(|thread| thread.status);
    let asks = |thread: &Thread| -> Result<bool> {
        Ok(!asks::questions(view, Some(thread.id))?.is_empty() || !asks::permissions(view, Some(thread.id))?.is_empty())
    };
    Ok(match (mochi.profile.own.status, status) {
        (Standing::Archived, _) => State::Archived,
        (_, Some(ThreadStatus::Running)) => State::Working,
        (_, Some(ThreadStatus::Waiting)) => State::Waiting,
        (_, Some(ThreadStatus::Queued)) => State::Queued,
        // One asked it something and did not wait.
        _ if thread.map_or(Ok(false), asks)? => State::Waiting,
        (Standing::Paused, _) => State::Paused,
        (Standing::Active, _) if paused => State::Paused,
        (Standing::Active, Some(ThreadStatus::Error)) => State::Error,
        (Standing::Active, Some(ThreadStatus::Idle) | None) if has_problem => State::Error,
        (Standing::Active, Some(ThreadStatus::Idle) | None) => State::Idle,
    })
}

/// The step it is on, in a few words, or what it waits for.
pub fn activity(view: &View, thread: &Thread) -> Result<Option<String>> {
    if let Some(asked) = asks::questions(view, Some(thread.id))?.first() {
        return Ok(Some(format!("Waiting for your answer: {}", line(&asked.text))));
    }
    if let Some(asked) = asks::permissions(view, Some(thread.id))?.first() {
        return Ok(Some(format!("Waiting for your permission to use {}", asked.tool_name)));
    }
    let Some(turn) = turns::running(view, thread.id)? else { return Ok(None) };
    if let Some(call) = messages::at_work(view, turn.id)? {
        return Ok(Some(named(&call)));
    }
    let phase = view.live.get(thread.id).and_then(|live| live.progress.as_ref()).map(|progress| progress.phase);
    Ok(match phase {
        Some(Phase::Thinking) => Some("Thinking".into()),
        Some(Phase::Compacting) => Some("Compacting its context".into()),
        Some(Phase::Retrying) => Some("Retrying".into()),
        _ => None,
    })
}

fn named(call: &Tool) -> String {
    let said = |name: &str| call.input[name].as_str().map(str::trim).filter(|said| !said.is_empty());
    let summary = call.summary.as_deref().map(str::trim).filter(|said| !said.is_empty());
    if let Some(title) = summary.or_else(|| said("description")) {
        return line(title);
    }
    match ["command", "file_path", "path", "url", "pattern", "query"].into_iter().find_map(said) {
        Some(about) => format!("{}: {}", call.name, line(about)),
        None => call.name.clone(),
    }
}

/// What each account offers. A list is long to read, and most mochis are on the same account.
pub type Offers = HashMap<AccountId, Option<Vec<Model>>>;

/// Why it cannot run, in a sentence that says what to do.
pub fn problem(view: &View, mochi: &Mochi, thread: Option<&Thread>, offers: &mut Offers) -> Result<Option<String>> {
    let (name, own) = (mochi.name(), &mochi.profile.own.selection);
    let Some(thread) = thread else {
        return Ok(Some("Its conversation was deleted. Open it to begin a new one.".into()));
    };
    let provider = match view.app.providers.get(&thread.provider_id) {
        Ok(provider) => provider,
        Err(error) => return Ok(Some(error.problem().message)),
    };
    if provider.is_off() {
        let what = if provider.allowed().is_err() {
            format!("{} is blocked by your organization's policy;", provider.name)
        } else {
            format!("{} is turned off on this machine; turn it on in Settings > Providers, or", provider.name)
        };
        return Ok(Some(format!("{what} choose another model for {name} in its settings.")));
    }
    if let Err(error) = provider.runnable() {
        return Ok(Some(error.problem().message));
    }
    if view.find::<Account>(own.account_id)?.is_none_or(|account| account.provider_id != own.provider_id) {
        return Ok(Some(format!("Its account is gone; choose another account for {name}.")));
    }
    if !allowed::may_go_on(view, thread)? {
        return Ok(Some(format!(
            "{name} may no longer use its account or its model; give it access again in Engine settings, or choose another model for {name} in its settings."
        )));
    }
    let provider = view.app.providers.get(&own.provider_id)?;
    if let Some(model) = &own.model
        && !provider.models.is_empty()
    {
        let listed = match offers.entry(own.account_id) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => new.insert(models::offered(view, &provider, own.account_id)?),
        };
        let is_it = |one: &Model| one.id == *model || provider.id == "antigravity" && is_level(&one.id, model);
        if listed.as_ref().is_some_and(|listed| !listed.iter().any(is_it)) {
            return Ok(Some(format!(
                "{} no longer lists {model}; choose another model for {name} in its settings.",
                provider.name
            )));
        }
    }
    Ok(None)
}

/// Whether a name is that of a family with its level. Antigravity lists the family once, and still runs these.
fn is_level(family: &str, name: &str) -> bool {
    let level = name.strip_prefix(family).and_then(|rest| rest.strip_prefix('-'));
    level.is_some_and(|level| ["extra-low", "minimal", "low", "medium", "high", "xhigh", "max"].contains(&level))
}

/// How many turns of a mochi its person has yet to read.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Unread {
    times: u32,
    /// The last one counted: what was planned for it can be given up later, and then it rests again.
    last: Option<TurnId>,
}

impl Document for Unread {
    const NAME: &'static str = "unseen";
    type Id = ThreadId;
}

pub fn unread(db: &Db, thread: &Thread) -> Result<u32> {
    if thread.unread { Ok(Unread::of(db, thread.id)?.times.max(1)) } else { Ok(0) }
}

/// A turn is over.
pub fn count(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let is_aside = matches!(turn.execution.operation, Some(Operation::Compact | Operation::Keepalive));
    let is_news = matches!(turn.status, TurnStatus::Done | TurnStatus::Error) && turn.quiet != Some(true);
    if !thread.unread || is_aside || !is_news {
        return Ok(());
    }
    let Unread { times, last } = Unread::of(tx, thread.id)?;
    if last == Some(turn.id) {
        return Ok(());
    }
    Unread { times: times + 1, last: Some(turn.id) }.put(tx, thread.id)
}

/// The Boite before this one counted these.
pub fn take_over(tx: &mut Tx, thread: ThreadId, times: u32) -> Result<()> {
    if times > 0 { Unread { times, last: None }.put(tx, thread) } else { Ok(()) }
}

/// Its person read the conversation.
pub fn read(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    Unread::forget(tx, thread)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_step_says_what_it_is_about() {
        for (summary, input, expected) in [
            (Some("Read the tray"), json!({ "command": "ls" }), "Read the tray"),
            (None, json!({ "description": "Look at\nthe tray", "command": "ls" }), "Look at the tray"),
            (None, json!({ "command": "ls", "path": "/tray" }), "Bash: ls"),
            (None, json!({}), "Bash"),
        ] {
            let call = Tool { name: "Bash".into(), summary: summary.map(Into::into), input, ..Tool::default() };
            assert_eq!(named(&call), expected);
        }
    }

    #[test]
    fn a_family_runs_at_each_of_its_levels() {
        assert!(is_level("gemini-3.8-flash", "gemini-3.8-flash-extra-low"));
        assert!(
            !is_level("gemini-3.8-flash", "gemini-3.8-flash-lite") && !is_level("gemini-3.8-flash", "gemini-3.7-low")
        );
    }
}
