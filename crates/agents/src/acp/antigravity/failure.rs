//! What a failure of Antigravity calls for, read in the sentence it answers with or in what its server told it.

use crate::{Failure, Outcome};

pub const EXECUTION: &str = "Agent execution error:";
pub const LOST: &str = "Agent connection was lost and could not be re-established:";
pub const NETWORK: &str = "There was a network issue connecting to the server, please try again.";
pub const LIMIT: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period.";
pub const ACCOUNT: &str =
    "the Antigravity account that signed this conversation is temporarily unavailable; retry after Retry-After";

/// What a request that goes through a network ends with when it does not.
const CUTS: [&str; 9] = [
    "EOF",
    "broken pipe",
    "connection reset by peer",
    "i/o timeout",
    "connection refused",
    "context deadline exceeded",
    "TLS handshake timeout",
    "no such host",
    "network is unreachable",
];

/// `body` is all that is known of it, and `said` what the person would read of it. The rest of `body`, which may hold the
/// code of a program, is never shown.
pub fn read(body: &str, said: &str, refused: bool) -> Outcome {
    let (code, message) = api_error(body);
    let has = |sign: &str| body.contains(sign);
    let failed = |why, message: &str| Outcome::Failed { why, message: message.into() };
    let busy = |message: &str| failed(Failure::Busy, message);
    let short = |text: &str| text.chars().take(1000).collect::<String>();
    if refused || said.starts_with(LIMIT) || code == 429 || has("QUOTA_EXHAUSTED") || has("RESOURCE_EXHAUSTED") {
        let why = reset(body).or_else(|| announced(said)).unwrap_or(Failure::Limit { resets_at: None });
        failed(why, "Antigravity has reached its quota or request limit.")
    } else if said.starts_with(LOST) {
        busy("The Antigravity connection was lost.")
    } else if has(ACCOUNT) {
        busy("The Antigravity account for this conversation is temporarily unavailable.")
    } else if (500..600).contains(&code) {
        busy(&message.map(short).filter(|text| !text.is_empty()).unwrap_or("Antigravity is unavailable.".into()))
    } else if has("request failed: stream idle timeout") {
        busy("Antigravity timed out waiting for the server.")
    } else if has(NETWORK) || is_cut(body) {
        busy("Antigravity lost its network connection.")
    } else {
        let text = Some(said).filter(|said| !said.is_empty()).or(message).map(short);
        failed(
            Failure::Other,
            &text.filter(|text| !text.is_empty()).unwrap_or("Antigravity stopped because of an error.".into()),
        )
    }
}

/// The code and the sentence of an error of its server.
pub fn api_error(body: &str) -> (u32, Option<&str>) {
    let is_text = |text: &str| !text.contains(char::is_control);
    let answered = body.match_indices("Error ").find_map(|(at, start)| {
        let (code, rest) = body[at + start.len()..].split_once(", Message: ")?;
        let (message, _) = rest.split_once(", Status:")?;
        (code.len() <= 3 && is_text(message)).then_some((code.parse().ok()?, Some(message.trim())))
    });
    let named = || {
        body.match_indices(" (code ").find_map(|(at, start)| {
            let (code, rest) = body[at + start.len()..].split_once("): ")?;
            let named = body[..at].ends_with(|it: char| it.is_ascii_uppercase() || it == '_');
            let message = rest.split(char::is_control).next()?.trim();
            (named && code.len() == 3 && !message.is_empty()).then_some((code.parse().ok()?, Some(message)))
        })
    };
    answered.or_else(named).unwrap_or((0, None))
}

fn is_cut(body: &str) -> bool {
    let requests = ["request failed: Post \"", "request failed: Get \""];
    let rests = requests.iter().flat_map(|start| {
        body.match_indices(start)
            .filter_map(|(at, start)| body[at + start.len()..].split_once("\":").map(|(_, rest)| rest))
    });
    let streams = body.match_indices("stream reading error:").map(|(at, start)| &body[at + start.len()..]);
    rests.chain(streams).any(|rest| {
        let line: String = rest.chars().take_while(|it| *it != '\n').take(280).collect();
        let ends = |after: &str| !after.starts_with(|it: char| it.is_ascii_alphabetic() || it == '_');
        CUTS.iter().any(|cut| line.match_indices(cut).any(|(at, cut)| ends(&line[at + cut.len()..])))
    })
}

/// When its server says that the quota comes back.
fn reset(body: &str) -> Option<Failure> {
    let value = |name: &str| {
        let after = &body[body.find(name)? + name.len()..];
        let rest = after.trim_start_matches('"').trim_start().strip_prefix(':')?.trim_start().trim_start_matches('"');
        Some(rest)
    };
    let span = |text: &str| {
        let end = text.find(|it: char| !(it.is_ascii_digit() || it.is_ascii_lowercase() || ".µμ".contains(it)));
        text[..end.unwrap_or(text.len())].trim_end_matches(|it: char| !it.is_ascii_lowercase()).to_string()
    };
    let at = value("quotaResetTimeStamp").and_then(|text| {
        let end = text.find(|it: char| !(it.is_ascii_digit() || "TZ:.+-".contains(it)));
        moment(&text[..end.unwrap_or(text.len())])
    });
    let within = || {
        let named = value("quotaResetDelay").or_else(|| value("retryDelay"));
        named.or_else(|| Some(body.split_once("Resets in ")?.1)).and_then(|text| duration(&span(text)))
    };
    at.map(|at| Failure::Limit { resets_at: Some(at) }).or_else(|| Some(Failure::LimitFor { millis: within()? }))
}

/// The same, as its sentence for people says it.
fn announced(said: &str) -> Option<Failure> {
    let said = said.strip_suffix('.')?;
    if let Some((_, date)) = said.split_once("Your limit will reset on ") {
        return Some(Failure::Limit { resets_at: Some(moment(date.strip_suffix(" UTC")?)?) });
    }
    let (_, delay) = said.split_once("Your limit will reset in ")?;
    let mut millis = 0;
    for part in delay.split(", ") {
        let (count, unit) = part.split_once(' ')?;
        let unit = match unit.trim_end_matches('s') {
            "day" => 86_400_000,
            "hour" => 3_600_000,
            "minute" => 60_000,
            "second" => 1000,
            _ => return None,
        };
        millis += count.parse::<i64>().ok()?.checked_mul(unit)?;
    }
    (millis > 0).then_some(Failure::LimitFor { millis })
}

/// `1h2m3.5s` in milliseconds.
fn duration(text: &str) -> Option<i64> {
    let (mut rest, mut millis) = (text, 0.0);
    while !rest.is_empty() {
        let end = rest.find(|it: char| !(it.is_ascii_digit() || it == '.'))?;
        let count: f64 = rest[..end].parse().ok()?;
        rest = &rest[end..];
        let end = rest.find(|it: char| it.is_ascii_digit()).unwrap_or(rest.len());
        millis += count
            * match &rest[..end] {
                "h" => 3_600_000.0,
                "m" => 60_000.0,
                "s" => 1000.0,
                "ms" => 1.0,
                "us" | "µs" | "μs" => 0.001,
                "ns" => 0.000_001,
                _ => return None,
            };
        rest = &rest[end..];
    }
    (millis > 0.0 && millis < 1e15).then_some(millis.ceil() as i64)
}

/// `2026-12-23T16:00:00Z`, or `December 23, 2026 at 4:00 PM`, in milliseconds.
pub fn moment(text: &str) -> Option<i64> {
    let is_iso =
        text.as_bytes().get(..5).is_some_and(|start| start[..4].iter().all(u8::is_ascii_digit) && start[4] == b'-');
    if is_iso {
        let (date, time) = text.split_once(['T', ' ']).unwrap_or((text, "00:00"));
        let mut date = date.split('-').map(|part| part.parse::<i64>().ok());
        let days = days(date.next()??, date.next()??, date.next()??)?;
        let zone = time.rfind(['+', '-']).map(|at| (&time[at..at + 1], &time[at + 1..]));
        let clock_ends = time.find(['Z', '+', '-']).unwrap_or(time.len());
        let shift = match zone {
            Some((sign, zone)) => clock(zone)? * if sign == "+" { 1 } else { -1 },
            None => 0,
        };
        return Some(days * 86_400_000 + clock(&time[..clock_ends])? - shift);
    }
    let (mut month, mut numbers, mut time, mut half) = (None, vec![], 0, None);
    for word in text.split([' ', ',']).filter(|word| !word.is_empty()) {
        let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
        let lower = word.to_lowercase();
        if word.contains(':') {
            time = clock(word)?;
        } else if let Ok(number) = word.parse::<i64>() {
            numbers.push(number);
        } else if let "am" | "pm" = &*lower {
            half = Some(lower == "pm");
        } else if let Some(at) = months.iter().position(|month| lower.starts_with(month)) {
            month = Some(at as i64 + 1);
        }
    }
    let year = numbers.iter().copied().find(|number| *number > 31)?;
    let day = numbers.into_iter().find(|number| *number <= 31)?;
    let hours = time / 3_600_000;
    let turned = match half {
        Some(true) if hours < 12 => 12,
        Some(false) if hours == 12 => -12,
        _ => 0,
    };
    Some(days(year, month?, day)? * 86_400_000 + time + turned * 3_600_000)
}

/// `16:00:00.5` in milliseconds.
fn clock(text: &str) -> Option<i64> {
    let mut parts = text.split(':');
    let (hours, minutes) = (parts.next()?.parse::<i64>().ok()?, parts.next().unwrap_or("0").parse::<i64>().ok()?);
    let seconds: f64 = parts.next().unwrap_or("0").parse().ok()?;
    (hours < 25 && minutes < 60 && seconds < 61.0)
        .then_some((hours * 60 + minutes) * 60_000 + (seconds * 1000.0) as i64)
}

/// The days since 1970, by the usual count of eras of 400 years.
fn days(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1970..10_000).contains(&year) {
        return None;
    }
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let of_year = (153 * month + 2) / 5 + day - 1;
    let of_era = year % 400 * 365 + year % 400 / 4 - year % 400 / 100 + of_year;
    Some(year / 400 * 146_097 + of_era - 719_468)
}
