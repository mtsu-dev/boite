//! Moving a long foreground command to the background when a person writes to the turn.
//!
//! A short command is given a moment to finish on its own. Once a single foreground command runs past that grace
//! window and a message waits for the turn, Boite asks Claude Code to move it to the background (`background_tasks`).
//! A refusal may only mean the command is not listed yet, so Boite tries again for up to 15 seconds.

use super::{Claude, request};
use crate::{
    Out,
    read::{string, words},
};
use api::{Time, messages::Tool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// How long a foreground command has to finish on its own before a waiting message may move it.
const GRACE: Duration = Duration::from_secs(3);
/// How long between retries when the program has not listed the command yet.
const RETRY: Duration = Duration::from_secs(1);
/// How many retries after the first refusal: one a second, 15 seconds at most.
const MAX_RETRIES: u8 = 15;
/// Wall-clock cap for retrying `background_tasks`, in milliseconds.
const MAX_RETRY_MS: i64 = 15_000;

/// A single foreground command that may be moved to the background so the turn can read a waiting message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Foreground {
    tool_id: String,
    state: State,
    #[serde(default)]
    tries: u8,
    /// When the first `background_tasks` request was sent for this command, in epoch milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_asked: Option<i64>,
    /// Distinguishes this command's grace and retry deadlines from earlier commands in the turn.
    #[serde(default = "default_seq")]
    seq: u64,
}

fn default_seq() -> u64 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum State {
    /// Started recently; waiting for the grace window to pass.
    Grace,
    /// Past the grace window; ready to move as soon as a message waits.
    Ready,
    /// Asked Claude Code to move it; waiting for its `control_response`.
    Asked(String),
    /// Refused; waiting to ask again.
    Retry,
    /// Moved, or gave up after too many refusals.
    Done,
}

impl Foreground {
    fn within_time(&self, now: i64) -> bool {
        self.first_asked.is_none_or(|at| (now - at).max(0) < MAX_RETRY_MS)
    }

    fn ask(&mut self, out: &mut Out) {
        self.first_asked.get_or_insert_with(|| Time::now().0);
        let id = ask_background(&self.tool_id, out);
        self.state = State::Asked(id);
    }

    fn reset_retries(&mut self) {
        self.tries = 0;
        self.first_asked = None;
        self.state = State::Ready;
    }
}

impl Claude {
    /// Updates foreground tracking whenever calls, prompts or asks change.
    pub(super) fn check_room(&mut self, out: &mut Out) {
        let eligible = self.eligible_foreground().map(str::to_string);
        let Some(turn) = &mut self.turn else { return };
        match (eligible, &turn.foreground) {
            (None, _) => turn.foreground = None,
            (Some(id), Some(current)) if current.tool_id == id => {}
            (Some(tool_id), _) => {
                turn.room_seq = turn.room_seq.saturating_add(1).max(1);
                let seq = turn.room_seq;
                turn.foreground = Some(Foreground { tool_id, state: State::Grace, tries: 0, first_asked: None, seq });
            }
        }
        self.ask_room(out);
    }

    /// Asks Claude Code to move the eligible foreground command to the background when past grace and a message waits.
    pub(super) fn ask_room(&mut self, out: &mut Out) {
        if self.no_background || self.message.is_open || !self.asks.is_empty() || self.gate.is_some() {
            return;
        }
        let Some(turn) = &mut self.turn else { return };
        if turn.interrupted || turn.swaps || turn.held.is_some() || turn.external_ask {
            turn.foreground = None;
            return;
        }
        let wants = turn.wants_room();
        let Some(foreground) = &mut turn.foreground else { return };
        match foreground.state {
            State::Ready if wants => {
                if foreground.within_time(Time::now().0) {
                    foreground.ask(out);
                } else {
                    foreground.state = State::Done;
                }
            }
            State::Retry if !wants => foreground.reset_retries(),
            _ => {}
        }
    }

    /// Whether the composer has a message ready to join this turn, and whether the thread waits on an external ask.
    pub(super) fn set_queued_room(&mut self, waiting: bool, asked: bool, out: &mut Out) {
        let Some(turn) = &mut self.turn else { return };
        let ask_changed = turn.external_ask != asked;
        let queued_changed = turn.queued != waiting;
        turn.external_ask = asked;
        turn.queued = waiting;
        if ask_changed {
            self.check_room(out);
        } else if queued_changed {
            self.ask_room(out);
        }
    }

    /// Handles the `control_response` to an in-flight `background_tasks` request.
    pub(super) fn room_confirmed(&mut self, response: &Value) {
        let id = words(&response["request_id"]);
        let Some(turn) = &mut self.turn else { return };
        let wants = turn.wants_room();
        let Some(foreground) = &mut turn.foreground else { return };
        let State::Asked(asked) = &foreground.state else { return };
        if asked != id {
            return;
        }
        if is_unsupported(response) {
            self.no_background = true;
            turn.foreground = None;
            return;
        }
        let refused = response["subtype"] == "error" || response["response"]["backgrounded"] == false;
        if !refused {
            foreground.state = State::Done;
        } else if !wants {
            foreground.reset_retries();
        } else if foreground.tries < MAX_RETRIES && foreground.within_time(Time::now().0) {
            foreground.tries += 1;
            foreground.state = State::Retry;
        } else {
            foreground.state = State::Done;
        }
    }

    /// When Claude Code announces the foreground task is listed, retry immediately instead of waiting out the second.
    pub(super) fn room_listed(&mut self, line: &Value, out: &mut Out) {
        if self.gate.is_some() || line["is_backgrounded"] == true {
            return;
        }
        let Some(tool_id) = string(&line["tool_use_id"]) else { return };
        let Some(turn) = &mut self.turn else { return };
        if turn.external_ask {
            return;
        }
        let wants = turn.wants_room();
        let Some(foreground) = &mut turn.foreground else { return };
        if wants && foreground.tool_id == tool_id && foreground.state == State::Retry {
            if foreground.within_time(Time::now().0) {
                foreground.ask(out);
            } else {
                foreground.state = State::Done;
            }
        }
    }

    pub(super) fn room_waits(&self) -> Option<Duration> {
        if self.gate.is_some() {
            return None;
        }
        let turn = self.turn.as_ref()?;
        if turn.interrupted || turn.swaps || turn.held.is_some() || turn.external_ask {
            return None;
        }
        match turn.foreground.as_ref()?.state {
            State::Grace => Some(GRACE),
            State::Retry => Some(RETRY),
            State::Ready | State::Asked(_) | State::Done => None,
        }
    }

    pub(super) fn room_wait_kind(&self) -> u64 {
        if self.gate.is_some() {
            return 0;
        }
        let Some(turn) = self.turn.as_ref() else { return 0 };
        if turn.interrupted || turn.swaps || turn.held.is_some() || turn.external_ask {
            return 0;
        }
        let Some(foreground) = turn.foreground.as_ref() else { return 0 };
        let seq = foreground.seq.max(1);
        match foreground.state {
            State::Grace => seq << 1,
            State::Retry => (seq << 1) | 1,
            State::Ready | State::Asked(_) | State::Done => 0,
        }
    }

    pub(super) fn room_woken(&mut self, out: &mut Out) {
        let gated = self.gate.is_some();
        let Some(turn) = &mut self.turn else { return };
        if gated || turn.interrupted || turn.swaps || turn.held.is_some() || turn.external_ask {
            turn.foreground = None;
            return;
        }
        let wants = turn.wants_room();
        let Some(foreground) = &mut turn.foreground else { return };
        match foreground.state {
            State::Grace => {
                foreground.state = State::Ready;
                self.ask_room(out);
            }
            State::Retry if wants => {
                if foreground.within_time(Time::now().0) {
                    foreground.ask(out);
                } else {
                    foreground.state = State::Done;
                }
            }
            State::Retry => foreground.reset_retries(),
            State::Ready | State::Asked(_) | State::Done => {}
        }
    }

    fn eligible_foreground(&self) -> Option<&str> {
        if self.no_background || self.message.is_open || !self.asks.is_empty() || self.gate.is_some() {
            return None;
        }
        let turn = self.turn.as_ref()?;
        if turn.interrupted || turn.swaps || turn.held.is_some() || turn.external_ask || turn.calls.len() != 1 {
            return None;
        }
        let (id, tool) = turn.calls.iter().next()?;
        is_foreground_command(tool).then_some(id.as_str())
    }
}

fn is_foreground_command(tool: &Tool) -> bool {
    matches!(tool.name.as_str(), "Bash" | "PowerShell")
        && tool.input_text.is_none()
        && tool.input["run_in_background"] != true
}

fn is_unsupported(response: &Value) -> bool {
    response["subtype"] == "error"
        && (response["error_code"] == "unsupported_request"
            || words(&response["error"]).contains("Unsupported control request"))
}

fn ask_background(tool_id: &str, out: &mut Out) -> String {
    request(out, &json!({ "subtype": "background_tasks", "tool_use_id": tool_id }))
}
