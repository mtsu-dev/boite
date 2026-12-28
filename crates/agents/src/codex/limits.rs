//! What is left of the plan of an account, and what a failure of Codex calls for.

use super::Codex;
use crate::{
    Event, Failure, Out, Outcome,
    read::{is_shared_out, list, text},
};
use api::{
    Time,
    accounts::{CreditKind, Credits, Limits, ResetCredits, Window},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    time::{SystemTime, UNIX_EPOCH},
};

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
    // The limits of something else are not those of the plan.
    let plan = if matches!(plan["limitId"].as_str(), None | Some(PLAN)) { plan } else { &Value::Null };
    let windows = |seen: &Value| -> Vec<Window> {
        let short = if matches!(seen["planType"].as_str(), Some("free" | "go")) { 43_200 } else { 300 };
        let both = [("primary", short), ("secondary", 10_080)];
        both.into_iter().filter_map(|(id, usual)| window(id, usual, &seen[id])).collect()
    };
    let spark = each.as_object().into_iter().flatten().find(|(id, seen)| *id != PLAN && is_spark_limit(id, seen));
    let spark = spark.map(|(_, seen)| windows(seen)).filter(|windows| !windows.is_empty());
    let count = said["rateLimitResetCredits"]["availableCount"].as_u64();
    let count: Option<u32> = count.and_then(|count| count.try_into().ok());
    let next = || next_reset(said).filter(|_| count > Some(0))?["expiresAt"].as_i64().map(|at| Time(at * 1000));
    let credits = &plan["credits"];
    Limits {
        windows: windows(plan),
        scoped_windows: spark.map(|windows| [("spark".into(), windows)].into()),
        reset_credits: count.map(|available_count| ResetCredits { available_count, next_expires_at: next() }),
        credits: credits["hasCredits"].is_boolean().then(|| Credits {
            kind: CreditKind::Balance,
            enabled: None,
            // It writes a number of dollars as a text.
            remaining: match credits["hasCredits"] == true {
                true => credits["balance"].as_f64().or_else(|| credits["balance"].as_str()?.parse().ok()),
                false => Some(0.0),
            },
            limit: None,
            unlimited: credits["unlimited"] == true,
        }),
    }
}

/// The resets in reserve that can be used, as far as it tells of them.
fn resets(said: &Value) -> impl Iterator<Item = &Value> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    list(&said["rateLimitResetCredits"]["credits"]).filter(move |reset| {
        reset["status"] == "available"
            && reset["resetType"] == "codexRateLimits"
            && reset["id"].as_str().is_some_and(|id| !id.trim().is_empty())
            // One whose end is not said may be over.
            && (reset.get("expiresAt") == Some(&Value::Null) || reset["expiresAt"].as_i64().is_some_and(|at| at > now))
    })
}

/// Whether it tells of every reset it counts. Without all of them nobody knows which is the first to be lost.
pub fn is_whole(said: &Value) -> bool {
    let count = said["rateLimitResetCredits"]["availableCount"].as_u64();
    let known: BTreeSet<_> = resets(said).map(|reset| text(&reset["id"])).collect();
    count.is_some_and(|count| count == 0 || count == known.len() as u64)
}

/// The reset in reserve that is the first to be lost. One that never ends can wait.
pub fn next_reset(said: &Value) -> Option<&Value> {
    resets(said).min_by_key(|reset| reset["expiresAt"].as_i64().unwrap_or(i64::MAX))
}

fn window(id: &str, usual: u64, seen: &Value) -> Option<Window> {
    let used_percent = seen["usedPercent"].as_f64()?.clamp(0.0, 100.0);
    let minutes = seen["windowDurationMins"].as_u64().unwrap_or(usual);
    let label = match minutes {
        43_200.. => "Monthly".into(),
        10_080.. => "Weekly".into(),
        minutes => format!("{} hours", minutes as f64 / 60.0),
    };
    let resets_at = seen["resetsAt"].as_i64().map(|seconds| Time(seconds * 1000));
    let duration_ms = minutes.checked_mul(60_000).and_then(|length| length.try_into().ok());
    Some(Window { id: id.into(), label, used_percent, resets_at, duration_ms, primary: None, outside_percent: None })
}

/// What a failure calls for: its code says, or else the sentence Codex writes for that code.
fn failure(error: &Value, resets_at: Option<i64>) -> Outcome {
    let message = error["message"].as_str().unwrap_or("the codex agent failed the turn").to_string();
    let info = &error["codexErrorInfo"];
    let code = info.as_str().unwrap_or_default();
    let status = info.as_object().and_then(|info| info.values().next()?["httpStatusCode"].as_u64());
    let says = |sign: &str| message.contains(sign);
    let is_limit = code == "usageLimitExceeded" || says("hit your usage limit") || is_shared_out(&message, status);
    // Of a key, a project, an organization or a gateway, whose own words are in the message.
    let why = if code.ends_with("SpendLimitExceeded") {
        Failure::Cap { resets_at }
    } else if is_limit {
        Failure::Limit { resets_at }
    } else if code == "unauthorized" || status == Some(401) || says("401 Unauthorized") {
        Failure::SignedOut
    } else if status == Some(402) {
        Failure::Unpaid
    } else if ["serverOverloaded", "rateLimitExceeded", "internalServerError"].contains(&code)
        || status.is_some_and(|status| status == 429 || status >= 500)
        || says("Selected model is at capacity")
    {
        Failure::Busy
    } else if ["no rollout found", "thread not found", "lastTurnId"].into_iter().any(says) {
        Failure::Lost
    } else {
        Failure::Other
    };
    Outcome::Failed { why, message }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_plan_is_what_codex_says_of_it_and_no_more() {
        let used = |said: Value| -> Vec<_> {
            let windows = limits(&said).windows.into_iter();
            windows.map(|window| (window.label, window.used_percent, window.resets_at.map(|at| at.0))).collect()
        };
        let other = json!({ "limitId": "spark", "primary": { "usedPercent": 99 } });
        let free = json!({ "planType": "free", "primary": { "usedPercent": 31, "resetsAt": 1_900_000_000 }, "secondary": null });
        let both = json!({ "rateLimits": other, "rateLimitsByLimitId": { "codex": free } });
        assert_eq!(limits(&both).windows[0].duration_ms, Some(30 * 86_400_000), "as long as its name says");
        assert_eq!(used(both), [("Monthly".into(), 31.0, Some(1_900_000_000_000))]);
        assert!(used(json!({ "rateLimits": other })).is_empty(), "the limits of something else");

        let said = |count: u32, credits: Value| json!({ "rateLimitResetCredits": { "availableCount": count, "credits": credits } });
        let kept = |said: &Value| {
            let kept = limits(said).reset_credits.unwrap();
            (kept.available_count, kept.next_expires_at.map(|at| at.0))
        };
        let credit = |id: &str, ends: Value| json!({ "id": id, "status": "available", "resetType": "codexRateLimits", "expiresAt": ends });
        let ends = json!([credit("b", Value::Null), credit("a", json!(1_900_000_000)), { "status": "consumed", "expiresAt": 1_800_000_000 }]);
        // It counts more than it tells of: the first to be lost may be one of the others.
        let part = said(5, ends.clone());
        assert_eq!((kept(&part), is_whole(&part)), ((5, Some(1_900_000_000_000)), false));
        let whole = said(2, ends.clone());
        assert_eq!((is_whole(&whole), next_reset(&whole).map(|reset| text(&reset["id"]))), (true, Some("a".into())));
        assert_eq!((kept(&said(2, Value::Null)), kept(&said(0, ends))), ((2, None), (0, None)));

        let left = |credits: Value| limits(&json!({ "rateLimits": { "credits": credits } })).credits.unwrap().remaining;
        assert_eq!(left(json!({ "hasCredits": true, "balance": "42.5" })), Some(42.5));
        assert_eq!(left(json!({ "hasCredits": true, "balance": "bad" })), None, "not a number that nobody said");
    }
}
