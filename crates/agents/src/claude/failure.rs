//! Why Claude Code gave up, and what to do about it.

use crate::{
    Failure, Outcome,
    read::{list, text, words},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// What the API refused, in the program's word for it, and what it said then.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Refused {
    error: String,
    said: String,
}

impl Refused {
    /// From the line that stands for an answer. The end of the turn comes in another one.
    pub fn of(line: &Value) -> Option<Self> {
        let error = line["error"].as_str()?.into();
        let content = &line["message"]["content"];
        let blocks = list(content).filter(|block| block["type"] == "text").map(|block| words(&block["text"]).trim());
        let said = content.as_str().map(|said| said.trim().into());
        let said = said.unwrap_or_else(|| blocks.filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" "));
        Some(Self { error, said })
    }
}

/// The limits of the plan that were reached, by their names, and when each resets.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Limits(BTreeMap<String, Option<i64>>);

impl Limits {
    /// One limit that has room says nothing of the others.
    pub fn note(&mut self, limit: &Value) {
        let name = text(&limit["rateLimitType"]);
        let [plan, extra] = ["status", "overageStatus"].map(|field| words(&limit[field]));
        if plan == "rejected" || extra == "rejected" {
            let fields = ["resetsAt", "overageResetsAt"];
            let [first, second] = if plan == "rejected" { fields } else { [fields[1], fields[0]] };
            self.0.insert(name, when(&limit[first]).or_else(|| when(&limit[second])));
        } else if plan == "allowed" {
            self.0.remove(&name);
        }
    }

    fn last(&self) -> Option<i64> {
        self.0.values().flatten().max().copied()
    }
}

/// In milliseconds. It says it in seconds, and once did in milliseconds.
fn when(at: &Value) -> Option<i64> {
    at.as_i64().map(|at| if at < 1_000_000_000_000 { at * 1000 } else { at })
}

/// How a turn failed. `result` is the line that ended it, or nothing when the program died before that one.
pub fn outcome(refused: Option<&Refused>, result: &Value, limits: &Limits, model: &str) -> Outcome {
    let failed = |why, message: String| Outcome::Failed { why, message };
    let errors = list(&result["errors"]).filter_map(Value::as_str).collect::<Vec<_>>().join("; ");
    let ended = result["result"].as_str().map_or(errors, String::from);
    let (error, said) = refused.map_or(("", &*ended), |refused| (&*refused.error, &*refused.said));
    if [&*ended, said].iter().any(|said| said.to_lowercase().contains("autocompact is thrashing")) {
        let message = "Claude could not compact this conversation: what every request carries refilled the compaction \
                       limit within three turns, three times in a row, so Boite does not resume it. Shrink the \
                       instruction files the agent loads (AGENTS.md, CLAUDE.md) or what it reads at once, or raise \
                       the token limit in Settings, Advanced, Automatic compaction, then write to the thread.";
        return failed(Failure::Full, message.into());
    }
    if result["startup_failure_reason"] == "resume_target_not_found"
        || ended.starts_with("No conversation found with session ID: ")
    {
        return failed(Failure::Lost, ended);
    }
    // It has the same word for an account that is signed out and for one that may not do this.
    let status = result["api_error_status"].as_u64().or_else(|| status(&ended)).or_else(|| status(said));
    if error == "authentication_failed" && status == Some(403) {
        let said = if ended.is_empty() { said } else { &ended };
        let said = said.strip_prefix("Failed to authenticate").map_or(said, |said| said.trim_start_matches('.'));
        let message = format!("Claude refused this request; the account is still signed in. {}", said.trim());
        return failed(Failure::Other, message.trim().into());
    }
    let is_limit = match error {
        "rate_limit" => true,
        "server_error" => is_shared_out(said, Some(503)),
        "" | "unknown" => is_shared_out(said, None) || !limits.0.is_empty() || is_spent(said),
        _ => false,
    };
    let why = match error {
        _ if is_limit => Failure::Limit { resets_at: limits.last() },
        "authentication_failed" => Failure::SignedOut,
        "" if status == Some(401) || is_signed_out(said) => Failure::SignedOut,
        // It says `server_error` for one that has no room, which calls for no more than patience.
        "overloaded" | "server_error" => Failure::Busy,
        _ if status == Some(529) => Failure::Busy,
        _ => Failure::Other,
    };
    let sentence = match error {
        "" if said.is_empty() && result["subtype"] != "success" => text(&result["subtype"]),
        "" if said.is_empty() => "the turn ended on an API error".into(),
        "" => String::new(),
        "server_error" if status == Some(529) => sentence("overloaded", "Claude", ""),
        error => sentence(error, vendor(model), said),
    };
    let is_said = said == sentence;
    failed(why, if is_said { sentence } else { format!("{sentence} {said}").trim().into() })
}

/// What a word of the program means. One that nobody knows says nothing once it comes with a text.
fn sentence(error: &str, vendor: &str, said: &str) -> String {
    let known = match error {
        "authentication_failed" => "Claude could not authenticate this account. Sign in again to reconnect.",
        "oauth_org_not_allowed" => "The organisation of this login does not allow Claude Code.",
        "account_on_hold" => "This Claude account is on hold.",
        "billing_error" => "Claude reported a billing problem on this account.",
        "rate_limit" => return format!("This {vendor} account has hit its rate limit."),
        "overloaded" => "Claude is overloaded and refused the request.",
        "invalid_request" => "Claude refused the request as invalid.",
        "model_not_found" => "The model this thread asks for does not exist.",
        "max_output_tokens" => "The answer reached the model output limit.",
        "server_error" => "Claude returned a server error.",
        _ if !said.is_empty() => "",
        "unknown" => "Claude stopped on an API error and gave no reason.",
        other => return format!("Claude stopped on an API error ({other})."),
    };
    known.into()
}

/// Whose account it is: a gateway puts the name of a provider before the one of the model.
fn vendor(model: &str) -> &str {
    let vendor = model.split_once('/').map_or("", |(vendor, _)| vendor);
    if matches!(vendor, "" | "anthropic" | "claude") { "Claude" } else { vendor }
}

/// The status of the API's answer, where the program only wrote it in its text.
fn status(said: &str) -> Option<u64> {
    said.split_once("API Error: ")?.1.get(..3)?.parse().ok()
}

/// The plan's limit, in the words of a program that has no better one for it.
fn is_spent(said: &str) -> bool {
    let said = said.to_lowercase().replace('\u{2019}', "'");
    let hit = ["you've hit your ", "you have hit your "].iter().find_map(|hit| said.split_once(hit));
    let hit = hit.is_some_and(|(_, rest)| {
        let rest = rest.split(['.', '\n']).next().unwrap_or_default();
        rest.find("limit").is_some_and(|at| at <= 41)
    });
    let limit = ["usage limit", "hour limit", "weekly limit", "session limit", "subscription limit"];
    hit || limit.iter().any(|limit| ["reached", "exceeded"].iter().any(|end| said.contains(&format!("{limit} {end}"))))
}

/// The same in the words of a gateway that shares several plans out.
fn is_shared_out(said: &str, status: Option<u64>) -> bool {
    let said = said.to_lowercase().replace('\u{2019}', "'");
    let is_too_many = status == Some(429) || said.contains("429") || said.contains("too many requests");
    said.contains("no available subscription for this model")
        || said.contains("client's share is used up")
        || is_too_many && said.contains("all accounts for this provider are unavailable")
}

fn is_signed_out(said: &str) -> bool {
    let said = said.to_lowercase();
    let is_over = ["expired", "revoked"].iter().any(|end| {
        ["session", "token", "access token"]
            .iter()
            .any(|what| ["", "has ", "is "].iter().any(|word| said.contains(&format!("oauth {what} {word}{end}"))))
    });
    is_over || said.contains("signed out of claude") || said.contains("invalid api key")
}
