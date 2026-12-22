//! Why Claude Code gave up, and what to do about it.

use crate::{Failure, Outcome};
use serde_json::Value;

/// `error` is the program's word for what the API answered, `result` the line that ended the turn.
pub fn outcome(error: Option<&str>, result: &Value, resets_at: Option<i64>) -> Outcome {
    let errors = result["errors"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let said = result["result"].as_str().map_or_else(|| errors.collect::<Vec<_>>().join("\n"), str::to_string);
    if said.to_lowercase().contains("autocompact is thrashing") {
        let message = "Claude could not compact this conversation: what every request carries refilled the compaction \
                       limit within three turns, three times in a row, so Boite does not resume it. Shrink the \
                       instruction files the agent loads (AGENTS.md, CLAUDE.md) or what it reads at once, or raise \
                       the token limit in Settings, Advanced, Automatic compaction, then write to the thread.";
        return Outcome::Failed { why: Failure::Other, message: message.into() };
    }
    if result["startup_failure_reason"] == "resume_target_not_found" {
        return Outcome::Failed { why: Failure::Lost, message: said };
    }
    // It says `server_error` for this one, which calls for no more than patience.
    let error = if result["api_error_status"] == 529 { "overloaded" } else { error.unwrap_or("unknown") };
    if error == "authentication_failed" && result["api_error_status"] == 403 {
        let said = said.replace("Failed to authenticate.", "");
        let message = format!("Claude refused this request; the account is still signed in. {}", said.trim());
        return Outcome::Failed { why: Failure::Other, message };
    }
    let why = match error {
        "authentication_failed" => Failure::SignedOut,
        "rate_limit" => Failure::Limit { resets_at },
        "overloaded" | "server_error" => Failure::Busy,
        _ => Failure::Other,
    };
    let reason = match error {
        "authentication_failed" => "Claude could not authenticate this account. Sign in again to reconnect.",
        "oauth_org_not_allowed" => "The organisation of this login does not allow Claude Code.",
        "account_on_hold" => "This Claude account is on hold.",
        "billing_error" => "Claude reported a billing problem on this account.",
        "rate_limit" => "This Claude account has hit its rate limit.",
        "overloaded" => "Claude is overloaded and refused the request.",
        "invalid_request" => "Claude refused the request as invalid.",
        "model_not_found" => "The model this thread asks for does not exist.",
        "max_output_tokens" => "The answer reached the model output limit.",
        "server_error" => "Claude returned a server error.",
        "unknown" if said.is_empty() => "Claude stopped on an API error and gave no reason.",
        "unknown" => "",
        other => &format!("Claude stopped on an API error ({other})."),
    };
    Outcome::Failed { why, message: format!("{reason} {said}").trim().into() }
}
