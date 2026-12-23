//! The limit at which it sums up its conversation, and what else it has to confirm before a prompt goes to it.
//!
//! It goes by no limit but its own: the window it believes in, without the part that it keeps free for the summary. How
//! large that part is depends on its version. The window is made for the part known so far, and the program says as it
//! starts where it would sum up. When that is not the limit, another one starts with what this one taught.

use super::{Claude, choices::name};
use crate::{
    Session,
    read::{string, words},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// What it keeps free, whichever the model (2.1.355).
const FREE: u64 = 33_000;
/// The windows that its setting takes.
const LEAST: u64 = 100_000;
const MOST: u64 = 1_000_000;

/// What the log says of a limit that the running program cannot have yet.
pub const WAITS: &str = "claude: native compaction settings wait for active and background work to finish; keeping the \
                         between-turn fallback";

/// What each version of the program taught, with each model.
static KNOWN: Mutex<BTreeMap<String, Known>> = Mutex::new(BTreeMap::new());

struct Known {
    /// What it kept free the last time that a limit held.
    free: u64,
    /// For a limit that did not hold, what to count as free the next time, or why there is no next time.
    limits: BTreeMap<u64, Result<u64, String>>,
}

impl Default for Known {
    fn default() -> Self {
        Self { free: FREE, limits: BTreeMap::new() }
    }
}

/// What it was asked, and answers before its next prompt.
#[derive(Debug, Serialize, Deserialize)]
pub enum Awaited {
    Limit,
    Fast,
}

/// The limit that a process was started with.
#[derive(Debug, Serialize, Deserialize)]
pub struct Limit {
    tokens: u64,
    pub window: u64,
    which: String,
}

impl Limit {
    /// How to have it sum up at the limit of the person, or what the log says when it cannot. `None` without a limit.
    pub fn of(session: &Session) -> Option<Result<Self, String>> {
        let tokens = session.limit()?;
        let which = which(session);
        let free = known().get(&which).map_or(Ok(FREE), |known| match known.limits.get(&tokens) {
            Some(next) => next.clone(),
            None => Ok(known.free),
        });
        let limit = free.and_then(|free| {
            let window = tokens + free;
            let why = || format!("the required native window {window} is outside {LEAST}..{MOST}");
            (LEAST..=MOST).contains(&window).then_some(Self { tokens, window, which }).ok_or_else(why)
        });
        Some(limit.map_err(|why| {
            format!(
                "claude: native compaction cannot use the exact {tokens}-token threshold ({why}); keeping the native \
                 policy and between-turn fallback"
            )
        }))
    }

    /// The same process goes on with another model.
    pub fn moves(&mut self, session: &Session) {
        self.which = which(session);
    }

    /// Whether it does sum up there, by its own answer.
    fn holds(&self, response: &Value) -> bool {
        let said = &response["response"];
        let threshold = said["autoCompactThreshold"].as_u64().filter(|_| said["isAutoCompactEnabled"] == true);
        let free = self.window - self.tokens;
        let mut all = known();
        let known = all.entry(self.which.clone()).or_default();
        if threshold == Some(self.tokens) {
            known.free = free;
            return true;
        }
        let next = match known.limits.get(&self.tokens) {
            None => threshold.and_then(|threshold| self.window.checked_sub(threshold)),
            // It was not started with what is known by now.
            Some(Ok(next)) if *next != free => return false,
            Some(Err(_)) => return false,
            Some(Ok(_)) => None,
        };
        let why = || match (string(&response["error"]), threshold) {
            (Some(error), _) => error,
            (None, Some(threshold)) => format!("the CLI reports {threshold} tokens instead of {}", self.tokens),
            (None, None) => "the CLI did not report a usable native threshold and window".into(),
        };
        known.limits.insert(self.tokens, next.ok_or_else(why));
        false
    }
}

/// Where it would sum up, among the rest. It counts nothing for that, and asks nobody.
pub fn question() -> Value {
    json!({ "subtype": "get_context_usage", "detail": "summary" })
}

impl Claude {
    /// It answers something, which its next prompt may have waited for.
    pub(super) fn confirms(&mut self, response: &Value) {
        let holds = match self.awaited.remove(words(&response["request_id"])) {
            None => return,
            Some(Awaited::Fast) => response["subtype"] != "error",
            Some(Awaited::Limit) => self.limit.as_ref().is_none_or(|limit| limit.holds(response)),
        };
        // What it left running is worth more than either.
        self.is_unfit = self.is_unfit || !holds && self.background.is_empty();
    }
}

fn known() -> MutexGuard<'static, BTreeMap<String, Known>> {
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// This version of the program, for this account, with this model. An update is another file.
fn which(session: &Session) -> String {
    let file = fs::metadata(&session.program).ok();
    let edition = file.map(|file| (file.len(), file.modified().ok()));
    format!("{} {edition:?} {:?} {:?}", session.program, session.home, session.asked_model().map(name))
}
