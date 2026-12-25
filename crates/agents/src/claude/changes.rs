//! How a process goes on with something else than it was started with.
//!
//! It answers each thing it is asked to change. Between two turns the next prompt waits for that, and another process
//! has it when one is refused. In a turn it works on meanwhile: what it runs on is what it said that it took.

use super::{
    Claude, ULTRATHINK,
    choices::{fast, level, mode, name},
    limit::{self, Limit},
    request,
};
use crate::{
    Event, Out, Session,
    read::{string, words},
};
use api::threads::PermissionMode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// How long it has to say that it may do more or less. Its person changed that because of what it does now.
pub const PATIENCE: Duration = Duration::from_secs(3);

/// What it was asked, and answers before its next prompt.
#[derive(Debug, Serialize, Deserialize)]
pub enum Awaited {
    Limit,
    /// Its model, or what it may do.
    Setting,
    /// How long it thinks, and how fast it goes.
    Pace,
}

/// What it was asked while it worked.
#[derive(Debug, Serialize, Deserialize)]
pub enum Change {
    Effort(Option<String>),
    Speed(Option<String>),
    /// In its own words, which are fewer than ours.
    Mode(String),
}

impl Claude {
    /// Between two turns: whether the same process can have the next one.
    pub(super) fn moves(&mut self, from: &Session, to: &Session, out: &mut Out) -> bool {
        // What it left running is worth more than a new limit, which is for the process after that.
        let is_free = self.background.is_empty();
        let limit = |session: &Session| session.limit().filter(|_| is_free);
        let fixed = |session: &Session| Session {
            compaction: None,
            model: None,
            effort: None,
            speed: None,
            permission_mode: PermissionMode::Default,
            ..session.clone()
        };
        let moves = from.model != to.model;
        // This model may have the limit that the last one could not.
        let may_have_it = is_free && self.limit.is_none() && matches!(Limit::of(to), Some(Ok(_)));
        if fixed(from) != fixed(to) || limit(from) != limit(to) || moves && (to.model.is_none() || may_have_it) {
            return false;
        }
        // One that runs takes the flag, says so, and on some accounts goes on at the usual speed. Only one that
        // started with it is fast for certain.
        if is_free && fast(to) && (moves || !fast(from)) {
            return false;
        }
        if from.limit() != to.limit() {
            self.is_unfit = true;
            out.event(Event::Warning(limit::WAITS.into()));
        }
        if let Some(model) = to.model.as_ref().filter(|_| moves) {
            self.window = None;
            let asked = request(out, &json!({ "subtype": "set_model", "model": name(model) }));
            self.awaited.insert(asked, Awaited::Setting);
            if let Some(limit) = self.limit.as_mut().filter(|_| is_free) {
                limit.moves(to);
                self.awaited.insert(request(out, &limit::question()), Awaited::Limit);
            }
        }
        // A model that is new to the fast mode has to be told of it again.
        if moves && fast(to) || (level(from), fast(from)) != (level(to), fast(to)) {
            // `null` gives the choice back to the program.
            let asked = set(out, &json!({ "effortLevel": level(to), "fastMode": fast(to) }));
            self.awaited.insert(asked, Awaited::Pace);
        }
        self.ultrathink = to.effort.as_deref() == Some(ULTRATHINK);
        self.asked = to.asked_model().map(String::from);
        self.focus = to.focus().map(String::from);
        self.has_copies = to.has_copies();
        self.mode = to.permission_mode;
        if let Some(asked) = self.ask_mode(out) {
            self.awaited.insert(asked, Awaited::Setting);
        }
        true
    }

    /// In a turn. It takes its flags at once, and which request first has them is for it to say: 2.1.355 keeps a new
    /// effort for the next turn. A word of the prompt cannot be taken back, and nothing but a new turn makes it fast.
    pub(super) fn turns_to(&mut self, from: &Session, to: &Session, out: &mut Out) {
        if from.effort != to.effort && to.effort.as_deref() != Some(ULTRATHINK) {
            let asked = set(out, &json!({ "effortLevel": level(to) }));
            self.changes.insert(asked, Change::Effort(to.effort.clone()));
        }
        if from.speed != to.speed && !fast(to) {
            let asked = set(out, &json!({ "fastMode": false }));
            self.changes.insert(asked, Change::Speed(to.speed.clone()));
        }
    }

    /// Has it be in the mode of its person, as a turn begins or in the middle of one.
    pub(super) fn settle_mode(&mut self, out: &mut Out) {
        if let Some(asked) = self.ask_mode(out) {
            self.changes.insert(asked, Change::Mode(self.running_mode.clone()));
        }
    }

    fn ask_mode(&mut self, out: &mut Out) -> Option<String> {
        let wanted = mode(self.mode);
        if self.running_mode == wanted {
            return None;
        }
        self.running_mode = wanted.into();
        Some(request(out, &json!({ "subtype": "set_permission_mode", "mode": wanted })))
    }

    pub(super) fn is_changing_mode(&self) -> bool {
        self.changes.values().any(|change| matches!(change, Change::Mode(_)))
    }

    /// It never said whether it is in the mode it was asked to. Whether that was what it was waited for.
    pub(super) fn gives_up_mode(&mut self, out: &mut Out) -> bool {
        let is_late = self.is_changing_mode();
        if is_late {
            self.changes.retain(|_, change| !matches!(change, Change::Mode(_)));
            self.is_spent = true;
            out.event(Event::Mode(None));
        }
        is_late
    }

    /// It answers something, which its next prompt may have waited for.
    pub(super) fn confirms(&mut self, response: &Value, out: &mut Out) {
        let (id, is_taken) = (words(&response["request_id"]), response["subtype"] != "error");
        if let Some(change) = self.changes.remove(id) {
            self.changed(change, is_taken, out);
        }
        match self.awaited.remove(id) {
            None => {}
            Some(Awaited::Setting | Awaited::Pace) if is_taken => {}
            // What it left running is worth more than its pace.
            Some(Awaited::Pace) if !self.background.is_empty() => {}
            Some(Awaited::Setting | Awaited::Pace) => {
                let why = string(&response["error"]).unwrap_or_default();
                let warning = format!("claude: the warm session refused the new setup ({why}); starting a new one");
                out.event(Event::Warning(warning));
                self.is_spent = true;
            }
            Some(Awaited::Limit) => {
                let holds = self.limit.as_ref().is_none_or(|limit| limit.holds(response));
                // What it left running is worth more than a limit.
                self.is_unfit = self.is_unfit || !holds && self.background.is_empty();
            }
        }
    }

    fn changed(&mut self, change: Change, is_taken: bool, out: &mut Out) {
        match change {
            Change::Effort(effort) if is_taken => out.event(Event::Effort(effort)),
            Change::Speed(speed) if is_taken => out.event(Event::Speed(speed)),
            // It is for the next turn then.
            Change::Effort(_) | Change::Speed(_) => {}
            // Its person chose another one since, which it was asked for too.
            Change::Mode(asked) if asked != mode(self.mode) => {}
            Change::Mode(_) if is_taken => out.event(Event::Mode(Some(self.mode))),
            Change::Mode(_) => {
                self.is_spent = true;
                out.event(Event::Mode(None));
            }
        }
    }
}

fn set(out: &mut Out, settings: &Value) -> String {
    request(out, &json!({ "subtype": "apply_flag_settings", "settings": settings }))
}
