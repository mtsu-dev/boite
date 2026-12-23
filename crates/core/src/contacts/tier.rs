//! How capable a model is, as far as somebody else has to put up with it. Read in its name, so that a new one of a
//! known family needs nothing here. It keeps two owners polite and nobody out: a machine says itself what it runs.

use super::{Known, SETTINGS};
use crate::{
    error::{Error, Result, refuse},
    store::Db,
};
use api::{contacts::Settings, threads::Thread};
use serde_json::json;

const SMALL: [&str; 5] = ["haiku", "lite", "oss", "mini", "nano"];
const BEST: [&str; 4] = ["opus", "fable", "sol", "luna"];

/// 1 for the best, 3 for the small ones. `agent` is who answers and on which model, as a letter says it.
fn tier(agent: &str) -> u8 {
    let agent = agent.to_lowercase();
    let words = agent.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>();
    let has = |one: &str| words.contains(&one);
    let is_gpt_6 = has("gpt6") || words.windows(2).any(|two| two == ["gpt", "6"]);
    // The smallest word counts: a mini of a great model is small.
    if words.iter().any(|word| SMALL.contains(word)) {
        3
    } else if words.iter().any(|word| BEST.contains(word)) || is_gpt_6 || has("gemini") && has("pro") {
        1
    } else {
        2
    }
}

/// What the owner set on the machine that is linked to the contact.
pub fn least(db: &Db, contact: Option<&Known>) -> Result<u8> {
    match contact.and_then(|known| known.through.as_ref()) {
        Some(through) => Ok(through.min_tier),
        None => Ok(db.document::<Settings>(SETTINGS)?.min_tier),
    }
}

/// The agent of a conversation writes to somebody else's.
pub fn check_sender(db: &Db, contact: Option<&Known>, thread: &Thread) -> Result<()> {
    let model = thread.model.as_deref();
    let (own, least) = (tier(&format!("{} {}", thread.provider_id, model.unwrap_or_default())), least(db, contact)?);
    if own <= least {
        return Ok(());
    }
    let (provider, model) = (&thread.provider_id, model.unwrap_or("(default model)"));
    Err(Error::Because(
        format!(
            "threadId: this thread runs {provider} {model}, tier {own}; contacts take tier {least} or better, set in \
             Contacts"
        ),
        json!({ "field": "threadId", "expected": format!("a thread on a model of tier {least} or better") }),
    ))
}

/// Somebody else's agent writes to one of this machine.
pub fn check_heard(db: &Db, contact: Option<&Known>, agent: Option<&str>) -> Result<()> {
    let (theirs, least) = (tier(agent.unwrap_or_default()), least(db, contact)?);
    if theirs > least {
        let agent = agent.unwrap_or("an unknown model");
        refuse!("from.agent: {agent} is tier {theirs}; this owner takes tier {least} or better from contacts");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_as_good_as_the_smallest_word_of_its_name() {
        for (agent, expected) in [
            ("claude claude-opus-5-6", 1),
            ("claude claude-haiku-5-5", 3),
            ("claude claude-sonnet-5-6", 2),
            ("codex gpt-6-codex", 1),
            ("codex gpt6", 1),
            ("codex gpt-6-mini", 3),
            ("codex gpt-65", 2),
            ("gemini gemini-3-pro", 1),
            ("gemini gemini-3-flash", 2),
            ("opencode gemini-pro-lite", 3),
            ("somebody", 2),
            ("", 2),
        ] {
            assert_eq!(tier(agent), expected, "{agent}");
        }
    }
}
