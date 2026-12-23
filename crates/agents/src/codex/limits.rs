//! What is left of the plan of an account, and what a failure of Codex calls for.

use super::Codex;
use crate::{
    Event, Failure, Out, Outcome,
    read::{list, text},
};
use api::{
    Time,
    accounts::{CreditKind, Credits, Limits, ResetCredits, Window},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The limit that all models share but those that have their own.
const PLAN: &str = "codex";

/// One of the limits of an account.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Limit {
    /// It is the one of the model called Spark.
    is_spark: bool,
    windows: Vec<Window>,
}

impl Codex {
    /// Codex leaves out the windows that did not change.
    pub(super) fn limits(&mut self, seen: &Value, out: &mut Out) {
        let id = seen["limitId"].as_str().unwrap_or(PLAN);
        let limit = self.limits.entry(id.into()).or_default();
        limit.is_spark |= id != PLAN && is_spark_limit(id, seen);
        let known = |id: &str| limit.windows.iter().find(|window| window.id == id).cloned();
        let windows = [("primary", 300), ("secondary", 10_080)]
            .into_iter()
            .filter_map(|(id, usual)| window(id, usual, &seen[id]).or_else(|| known(id)))
            .collect::<Vec<_>>();
        if windows != limit.windows {
            limit.windows.clone_from(&windows);
            if id == PLAN {
                out.event(Event::Limits(Limits { windows, ..Limits::default() }));
            }
        }
    }

    /// What a failure calls for. Of the windows that are spent, the one that comes back last is the one that blocks,
    /// among those of the model that answers when it is known.
    pub(super) fn failed(&self, error: &Value) -> Outcome {
        let spark = self.model().map(is_spark);
        let limits = self.limits.values().filter(|limit| spark.is_none_or(|spark| spark == limit.is_spark));
        let spent = limits.flat_map(|limit| &limit.windows).filter(|window| window.used_percent >= 100.0);
        failure(error, spent.filter_map(|window| window.resets_at).max().map(|time| time.0))
    }
}

fn is_spark(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("spark") || name.contains("bengalfox")
}

fn is_spark_limit(id: &str, seen: &Value) -> bool {
    is_spark(id) || is_spark(&text(&seen["limitName"]))
}

/// What Codex answers when it is asked for the limits of its account.
pub fn limits(said: &Value) -> Limits {
    let each = &said["rateLimitsByLimitId"];
    let plan = if each[PLAN].is_object() { &each[PLAN] } else { &said["rateLimits"] };
    let windows = |seen: &Value| -> Vec<Window> {
        let short = if matches!(seen["planType"].as_str(), Some("free" | "go")) { 43_200 } else { 300 };
        let both = [("primary", short), ("secondary", 10_080)];
        both.into_iter().filter_map(|(id, usual)| window(id, usual, &seen[id])).collect()
    };
    let spark = each.as_object().into_iter().flatten().find(|(id, seen)| *id != PLAN && is_spark_limit(id, seen));
    let spark = spark.map(|(_, seen)| windows(seen)).filter(|windows| !windows.is_empty());
    let count = said["rateLimitResetCredits"]["availableCount"].as_u64().and_then(|count| count.try_into().ok());
    let next = || next_reset(said).and_then(|reset| reset["expiresAt"].as_i64()).map(|at| Time(at * 1000));
    let credits = &plan["credits"];
    Limits {
        windows: windows(plan),
        scoped_windows: spark.map(|windows| [("spark".into(), windows)].into()),
        reset_credits: count.map(|available_count| ResetCredits { available_count, next_expires_at: next() }),
        credits: credits.is_object().then(|| Credits {
            kind: CreditKind::Balance,
            enabled: None,
            // It writes a number of dollars as a text.
            remaining: credits["balance"].as_f64().or_else(|| credits["balance"].as_str()?.parse().ok()),
            limit: None,
            unlimited: credits["unlimited"] == true,
        }),
    }
}

/// The reset in reserve that is the first to be lost.
pub fn next_reset(said: &Value) -> Option<&Value> {
    let resets = list(&said["rateLimitResetCredits"]["credits"]);
    let ready = resets.filter(|reset| reset["status"] == "available" && reset["resetType"] == "codexRateLimits");
    ready.min_by_key(|reset| reset["expiresAt"].as_i64().unwrap_or(i64::MAX))
}

fn window(id: &str, usual: u64, seen: &Value) -> Option<Window> {
    let used_percent = seen["usedPercent"].as_f64()?.clamp(0.0, 100.0);
    let label = match seen["windowDurationMins"].as_u64().unwrap_or(usual) {
        43_200.. => "Monthly".into(),
        10_080.. => "Weekly".into(),
        minutes => format!("{} hours", minutes / 60),
    };
    let resets_at = seen["resetsAt"].as_i64().map(|seconds| Time(seconds * 1000));
    Some(Window { id: id.into(), label, used_percent, resets_at, primary: None, outside_percent: None })
}

/// What a failure calls for: its code says, or else the sentence Codex writes for that code.
fn failure(error: &Value, resets_at: Option<i64>) -> Outcome {
    let message = error["message"].as_str().unwrap_or("the codex agent failed the turn").to_string();
    let info = &error["codexErrorInfo"];
    let code = info.as_str().unwrap_or_default();
    let status = info.as_object().and_then(|info| info.values().next()?["httpStatusCode"].as_u64());
    let says = |sign: &str| message.contains(sign);
    // Of a key, a project, an organization or a gateway. Its message is not read for when that ends: whoever runs the
    // gateway writes it, and the others name no time.
    let is_limit = code == "usageLimitExceeded" || code.ends_with("SpendLimitExceeded");
    let why = if is_limit || says("hit your usage limit") {
        Failure::Limit { resets_at }
    } else if code == "unauthorized" || status == Some(401) || says("401 Unauthorized") {
        Failure::SignedOut
    } else if ["serverOverloaded", "rateLimitExceeded", "internalServerError"].contains(&code)
        || status.is_some_and(|status| status == 429 || status >= 500)
        || says("Selected model is at capacity")
    {
        Failure::Busy
    } else if says("no rollout found") || says("thread not found") {
        Failure::Lost
    } else {
        Failure::Other
    };
    Outcome::Failed { why, message }
}
