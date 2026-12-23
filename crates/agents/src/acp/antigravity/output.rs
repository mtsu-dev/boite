//! The text of Antigravity. The last of it may be a failure, so each piece waits for what follows it.

use super::failure::{self, ACCOUNT, EXECUTION, LIMIT, LOST, NETWORK};
use crate::{Event, Out, Outcome, Step};
use api::{logs::Level, threads::Phase};
use serde::{Deserialize, Serialize};

const STARTS: [&str; 5] = [EXECUTION, LOST, NETWORK, LIMIT, ACCOUNT];

/// More than this is no failure.
const LONGEST: usize = 16_384;

/// What it says of a stop that Boite asked for.
const CANCELLED: &str = "The request was cancelled by the client.";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    pending: String,
    /// The answer began: what looks like a notice from here on is part of it.
    began: bool,
    /// Its own files say how a prompt ends, so any last piece may turn out to be a failure.
    checks: bool,
    /// What came since it was asked to stop, which may be what it says of that.
    held: String,
    pub stopping: bool,
}

impl Output {
    pub fn begin(&mut self, checks: bool) {
        *self = Self { checks, ..Self::default() };
    }

    /// Whether what waits is a failure, if nothing follows it.
    pub fn is_suspect(&self) -> bool {
        is_failure(self.pending.trim())
    }

    pub fn say(&mut self, text: &str, out: &mut Out) {
        if !self.began && is_notice(text) {
            let detail = text.trim().chars().take(500).collect::<String>();
            out.event(Event::Log(Level::Warn, detail.clone()));
            return out.event(Event::Progress { phase: Phase::Working, detail: Some(detail) });
        }
        self.began = true;
        let mut text = text.to_string();
        if self.is_cut(&text) && self.pending.len() + text.len() <= LONGEST {
            text.insert_str(0, &std::mem::take(&mut self.pending));
        }
        self.flush(out);
        let start = text.trim_start();
        let may_fail =
            self.checks || is_failure(text.trim()) || STARTS.iter().any(|failure| failure.starts_with(start));
        if may_fail && text.len() <= LONGEST {
            self.pending = text;
        } else {
            self.write(&text, out);
        }
    }

    /// Whether what waits is the start of a failure that `more` goes on with. A new line ends a failure that was quoted.
    fn is_cut(&self, more: &str) -> bool {
        let start = self.pending.trim_start();
        let in_status = || {
            let letters =
                |text: &str, others: &str| text.chars().all(|it| it.is_ascii_uppercase() || others.contains(it));
            let status = start.rsplit_once(", Status:").map(|(_, status)| status.trim_start_matches(' '));
            status.is_none() || status.is_some_and(|status| letters(status, "_")) && letters(more, "_ ")
        };
        !start.is_empty()
            && (STARTS.iter().any(|failure| failure.starts_with(start))
                || start.starts_with(EXECUTION) && !more.starts_with('\n') && in_status())
    }

    fn write(&mut self, text: &str, out: &mut Out) {
        if self.stopping {
            self.held += text;
        } else if !text.is_empty() {
            out.event(Event::Text(text.into()));
        }
    }

    /// Something follows the text: it is no failure.
    pub fn flush(&mut self, out: &mut Out) {
        let text = std::mem::take(&mut self.pending);
        self.write(&text, out);
    }

    /// The same for what may be about a stop.
    pub fn release(&mut self, out: &mut Out) {
        self.flush(out);
        let held = std::mem::take(&mut self.held);
        let held = held.trim_end().strip_suffix(CANCELLED).map_or(&*held, str::trim_end);
        if !held.is_empty() {
            out.event(Event::Text(held.into()));
        }
    }

    /// The prompt is over. `step` is the last thing its files say of it.
    pub fn finish(&mut self, refused: bool, step: &Step, out: &mut Out) -> Option<Outcome> {
        let text = self.pending.trim().to_string();
        let native = step.error.as_deref();
        let suspect = is_failure(&text) && !step.answered;
        if !refused && native.is_none() && !suspect {
            self.release(out);
            return None;
        }
        let message = native.and_then(|native| failure::api_error(native).1);
        // The server can add what to do about the account to the message.
        let echoes = !text.is_empty()
            && (native == Some(&text)
                || message == Some(&text)
                || message.is_some_and(|it| text.strip_prefix(it).is_some_and(|more| more.starts_with("\n\n")))
                    && text.contains("https://"));
        let said = if suspect || echoes { std::mem::take(&mut self.pending).trim().to_string() } else { String::new() };
        self.release(out);
        Some(failure::read(native.unwrap_or(&said), &said, refused))
    }
}

fn is_failure(text: &str) -> bool {
    let server = || {
        let name = text.strip_prefix("The MCP server '")?;
        let rest = name.trim_start_matches(|it: char| it.is_ascii_alphanumeric() || "_-".contains(it));
        let how = rest.strip_prefix("' failed to initialize")?;
        Some(rest.len() < name.len() && how.starts_with(['.', ':']))
    };
    let browser = "Browser automation could not start (the chrome-devtools-mcp tool provider failed to launch), so this \
                   request could not be completed.";
    STARTS.iter().any(|start| text.starts_with(start)) || server() == Some(true) || text.starts_with(browser)
}

/// What it says of itself before it answers.
fn is_notice(text: &str) -> bool {
    let Some(line) = text.strip_suffix("\n\n").filter(|line| !line.contains('\n')) else { return false };
    let browser = line.strip_prefix("Note: browser automation ").is_some_and(|why| {
        let starts = ["is unavailable this session", "could not start this session"];
        starts.iter().any(|start| why.starts_with(start)) && why.contains("chrome-devtools-mcp")
    });
    let model = |name: &str| {
        let name = name.to_lowercase();
        let family = ["gemini-", "claude-", "gpt-"].iter().find_map(|family| name.strip_prefix(family));
        family.is_some_and(|rest| !rest.is_empty() && !rest.contains(' '))
    };
    let moved = line.strip_suffix('.').and_then(|line| line.split_once(" is no longer available. Using "));
    browser || moved.is_some_and(|(from, to)| model(from) && model(to))
}
