//! What Codex counts and offers: tokens, the plan's limits, models and skills. And what its failures call for.

use super::{Asked, Codex};
use crate::{
    Event, Failure, Out, Outcome, cache,
    read::{list, string, text},
};
use api::{
    Time,
    accounts::{CreditKind, Credits, Limits, ResetCredits, Window},
    providers::{Choice, Efforts, Model},
    threads,
    turns::Usage,
};
use serde_json::{Value, json};
use std::{
    array::from_fn,
    collections::BTreeSet,
    time::{SystemTime, UNIX_EPOCH},
};

/// Tokens as Codex counts them: the input, what of it the cache had, what of it the cache took, and the output.
pub(super) type Counts = [u64; 4];

fn counts(usage: &Value) -> Counts {
    ["inputTokens", "cachedInputTokens", "cacheWriteInputTokens", "outputTokens"]
        .map(|key| usage[key].as_u64().unwrap_or_default())
}

impl Codex {
    /// Codex tells what the conversation used and what its last request did, sometimes twice.
    pub(super) fn usage(&mut self, usage: &Value, is_current: bool, out: &mut Out) {
        let (total, last) = (counts(&usage["total"]), counts(&usage["last"]));
        let before = self.total.replace(total).filter(|before| before.iter().zip(&total).all(|(old, new)| old <= new));
        let grown = before.map_or(last, |before| from_fn(|kind| total[kind] - before[kind]));
        if is_current {
            self.turn.used = from_fn(|kind| self.turn.used[kind] + grown[kind]);
            let [input, read, written, output_tokens] = self.turn.used;
            out.event(Event::Usage(Usage {
                input_tokens: input.saturating_sub(read + written),
                output_tokens,
                cache_read_tokens: read,
                cache_write_tokens: written,
                ..Usage::default()
            }));
            // A turn can name another model than the one the conversation was opened with.
            let model = self.served.as_ref().map(|served| self.session.asked_model().unwrap_or(served));
            if let Some(cached) = model.and_then(cache::openai) {
                out.event(Event::Cached(Some(cached)));
            }
        }
        // The requests that write a summary do not show what the window will hold. The recount after them, which counts
        // no request, does.
        let tokens = usage["last"]["totalTokens"].as_u64().unwrap_or_default();
        if tokens > 0 && (self.turn.compacting.is_none() || last == Counts::default()) {
            self.context = tokens;
            out.event(Event::Context { tokens, window: usage["modelContextWindow"].as_u64() });
        }
    }

    /// Codex leaves out the windows that did not change.
    pub(super) fn limits(&mut self, seen: &Value, out: &mut Out) {
        // Some models have a limit of their own, which is not the plan's.
        if seen["limitId"].as_str().is_some_and(|id| id != "codex") {
            return;
        }
        let known = |id: &str| self.limits.iter().find(|window| window.id == id).cloned();
        let windows = [("primary", 300), ("secondary", 10_080)]
            .into_iter()
            .filter_map(|(id, usual)| window(id, usual, &seen[id]).or_else(|| known(id)))
            .collect::<Vec<_>>();
        if windows != self.limits {
            self.limits.clone_from(&windows);
            out.event(Event::Limits(Limits { windows, ..Limits::default() }));
        }
    }

    pub(super) fn list_skills(&mut self, again: bool, out: &mut Out) {
        let which = json!({ "cwds": [self.session.cwd], "forceReload": again });
        self.rpc.ask(out, "skills/list", which, Asked::Skills);
    }

    /// The person's skills are the commands of the conversation.
    pub(super) fn skills_listed(&mut self, listed: &Value, out: &mut Out) {
        let folders = list(&listed["data"]);
        let skills = folders.flat_map(|folder| list(&folder["skills"]));
        let mut commands = Vec::<threads::Command>::new();
        for skill in skills.filter(|skill| skill["enabled"] == true) {
            let name = text(&skill["name"]);
            if !commands.iter().any(|command| command.name == name) {
                let short =
                    [&skill["interface"]["shortDescription"], &skill["shortDescription"], &skill["description"]];
                let description = short.into_iter().find_map(Value::as_str).map(String::from);
                commands.push(threads::Command { name, description, hint: None });
            }
        }
        self.skills = Some(commands.iter().map(|command| command.name.clone()).collect());
        out.event(Event::Commands(commands));
    }
}

/// What Codex answers when it is asked for the limits of its account.
pub fn limits(said: &Value) -> Limits {
    let each = &said["rateLimitsByLimitId"];
    let plan = if each["codex"].is_object() { &each["codex"] } else { &said["rateLimits"] };
    // The limits of something else are not those of the plan.
    let plan = if matches!(plan["limitId"].as_str(), None | Some("codex")) { plan } else { &Value::Null };
    let windows = |seen: &Value| -> Vec<Window> {
        let short = if matches!(seen["planType"].as_str(), Some("free" | "go")) { 43_200 } else { 300 };
        let both = [("primary", short), ("secondary", 10_080)];
        both.into_iter().filter_map(|(id, usual)| window(id, usual, &seen[id])).collect()
    };
    let is_spark = |id: &str, seen: &Value| {
        let name = format!("{id} {}", text(&seen["limitName"])).to_lowercase();
        id != "codex" && (name.contains("spark") || name.contains("bengalfox"))
    };
    let spark = each.as_object().into_iter().flatten().find(|(id, seen)| is_spark(id, seen));
    let spark = spark.map(|(_, seen)| windows(seen)).filter(|windows| !windows.is_empty());
    let count: Option<u32> =
        said["rateLimitResetCredits"]["availableCount"].as_u64().and_then(|count| count.try_into().ok());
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
    let count: Option<u32> = said["rateLimitResetCredits"]["availableCount"].as_u64();
    let known: BTreeSet<_> = resets(said).map(|reset| text(&reset["id"])).collect();
    count.is_some_and(|count| count == 0 || count == known.len() as u64)
}

/// The reset in reserve that is the first to be lost. One that never ends can wait.
pub fn next_reset(said: &Value) -> Option<&Value> {
    resets(said).min_by_key(|reset| reset["expiresAt"].as_i64().unwrap_or(i64::MAX))
}

fn window(id: &str, usual: u64, seen: &Value) -> Option<Window> {
    let used_percent = seen["usedPercent"].as_f64()?.clamp(0.0, 100.0);
    let label = match seen["windowDurationMins"].as_u64().unwrap_or(usual) {
        43_200.. => "Monthly".into(),
        10_080.. => "Weekly".into(),
        minutes => format!("{} hours", minutes as f64 / 60.0),
    };
    let resets_at = seen["resetsAt"].as_i64().map(|seconds| Time(seconds * 1000));
    Some(Window { id: id.into(), label, used_percent, resets_at, primary: None, outside_percent: None })
}

pub(super) fn models(listed: &Value) -> Vec<Model> {
    list(&listed["data"]).map(model).collect()
}

fn model(model: &Value) -> Model {
    let choices = |key: &str, id: &str| {
        let choice = |choice: &Value| {
            let named = Choice::named(choice[id].as_str().unwrap_or_default());
            let label = choice["name"].as_str().map_or(named.label, String::from);
            Choice { id: named.id, label, description: string(&choice["description"]) }
        };
        list(&model[key]).map(choice).collect::<Vec<_>>()
    };
    let levels = choices("supportedReasoningEfforts", "reasoningEffort");
    let default = string(&model["defaultReasoningEffort"]);
    Model {
        id: text(&model["id"]),
        name: text(&model["displayName"]),
        default: model["isDefault"] == true,
        legacy: false,
        effort: (!levels.is_empty()).then_some(Efforts { levels, default }),
        speeds: choices("serviceTiers", "id"),
        images: model["inputModalities"].as_array().filter(|takes| !takes.contains(&"image".into())).map(|_| false),
    }
}

/// What a failure calls for: its code says, or else the sentence Codex writes for that code.
pub(super) fn failed(error: &Value, limits: &[Window]) -> Outcome {
    let message = error["message"].as_str().unwrap_or("the codex agent failed the turn").to_string();
    let info = &error["codexErrorInfo"];
    let code = info.as_str().unwrap_or_default();
    let status = info.as_object().and_then(|info| info.values().next()?["httpStatusCode"].as_u64());
    let says = |sign: &str| message.contains(sign);
    // Of a key, a project, an organization or a gateway. Its message is not read for when that ends: whoever runs the
    // gateway writes it, and the others name no time.
    let is_limit = code == "usageLimitExceeded" || code.ends_with("SpendLimitExceeded");
    let why = if is_limit || says("hit your usage limit") {
        // Of two windows that are spent, the one that comes back last is the one that blocks.
        let spent = limits.iter().filter(|window| window.used_percent >= 100.0);
        Failure::Limit { resets_at: spent.filter_map(|window| window.resets_at).max().map(|time| time.0) }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_what_codex_says_of_it_and_no_more() {
        let used = |said: Value| -> Vec<_> {
            let windows = limits(&said).windows.into_iter();
            windows.map(|window| (window.label, window.used_percent, window.resets_at.map(|at| at.0))).collect()
        };
        let other = json!({ "limitId": "spark", "primary": { "usedPercent": 99 } });
        let free = json!({ "planType": "free", "primary": { "usedPercent": 31, "resetsAt": 1_900_000_000 }, "secondary": null });
        let both = json!({ "rateLimits": other, "rateLimitsByLimitId": { "codex": free } });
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
