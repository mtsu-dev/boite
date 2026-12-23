//! Whether an error of a provider says that a quota is spent, and for how long.

use crate::read::words;
use serde_json::{Value, json};

/// What to tell of it: when it is back, as a moment or as milliseconds from now, when it says that.
pub fn spent(error: &Value) -> Option<Value> {
    let said = words(&error["message"]).to_lowercase();
    // A server that is down has no account either.
    let is_busy = error["status"] == 429 || said.contains("429") || said.contains("too many requests");
    let is_spent = said.contains("no available subscription for this model")
        || ["client's share is used up", "client\u{2019}s share is used up"].iter().any(|words| said.contains(words))
        || is_busy && said.contains("all accounts for this provider are unavailable")
        || ["usage limit reached", "usage limit exceeded"].iter().any(|words| said.contains(words));
    let after = error["retryAfterMs"].as_i64().filter(|after| *after > 0);
    let at = said.split_whitespace().find_map(|word| moment(word.trim_matches(|it: char| !it.is_ascii_alphanumeric())));
    is_spent.then(|| match at {
        Some(at) => json!({ "resetsAt": at }),
        None => json!({ "resetsIn": within(&said).or(after) }),
    })
}

fn moment(text: &str) -> Option<i64> {
    let is_one = text.len() > 16 && text.as_bytes()[10] == b't';
    crate::acp::moment(&text.to_uppercase()).filter(|_| is_one)
}

/// `resets in 2d 18h`, `try again in 2 hours 15 minutes`.
fn within(said: &str) -> Option<i64> {
    let ways = ["resets in ", "reset in ", "again in ", "retry in ", "available in ", "back in ", "wait "];
    let rest = ways.iter().find_map(|way| Some(said.split_once(way)?.1))?;
    let (mut rest, mut millis) = (rest.trim_start(), 0_i64);
    loop {
        let digits = rest.find(|it: char| !it.is_ascii_digit()).unwrap_or(rest.len());
        let Ok(count) = rest[..digits].parse::<i64>() else { break };
        let unit = rest[digits..].trim_start();
        let end = unit.find(|it: char| !it.is_ascii_alphabetic()).unwrap_or(unit.len());
        let size = match &unit[..end] {
            "d" | "day" | "days" => 86_400_000,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000,
            "m" | "min" | "mins" | "minute" | "minutes" => 60_000,
            "s" | "sec" | "secs" | "second" | "seconds" => 1000,
            _ => break,
        };
        millis = millis.checked_add(count.checked_mul(size)?)?;
        rest = unit[end..].trim_start_matches([' ', ',']);
        rest = rest.strip_prefix("and ").unwrap_or(rest);
    }
    // Further away than any plan counts, it was not that.
    (millis > 0 && millis <= 31 * 86_400_000).then_some(millis)
}
