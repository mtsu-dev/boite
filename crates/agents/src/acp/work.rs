//! The calls that outlive their prompt. A shell command of Antigravity runs on after the answer, and only the end of the
//! process stops it. Another agent leaves one running when it was asked to.

use super::{Agent, antigravity::payload};
use crate::{Background, Event, Out, read::words};
use api::threads::{BackgroundKind, BackgroundState};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Work(Vec<Call>);

#[derive(Debug, Serialize, Deserialize)]
struct Call {
    id: String,
    is_shell: bool,
    name: String,
    /// It was asked to run beside the conversation, under this name.
    beside: Option<String>,
    runs: bool,
    /// Its prompt is over.
    is_left: bool,
}

impl Work {
    /// Whether something that a prompt left still runs.
    pub fn outlives(&self) -> bool {
        self.0.iter().any(|call| call.is_left && call.runs)
    }

    /// What a call says of itself, during a prompt or after it.
    pub fn note(&mut self, told: &Value, out: &mut Out) {
        let (id, status) = (words(&told["toolCallId"]), words(&told["status"]));
        let known = self.0.iter().position(|call| call.id == id);
        if let "completed" | "failed" = status {
            if known.map(|at| self.0.remove(at)).is_some_and(|call| call.is_left && call.runs) {
                let state = if status == "completed" { BackgroundState::Completed } else { BackgroundState::Error };
                out.event(Event::Over { id: id.into(), state });
                self.show(out);
            }
            return;
        }
        let (is_shell, runs) = (told["kind"] == "execute", status == "in_progress");
        let command = payload::command(&told["rawInput"]);
        if let Some(call) = known.map(|at| &mut self.0[at]) {
            call.is_shell |= is_shell;
            call.name = command.unwrap_or_else(|| std::mem::take(&mut call.name));
            call.beside = beside(&call.name, &told["rawInput"]).or(call.beside.take());
            let starts = runs && !call.runs;
            call.runs |= runs;
            if starts && call.is_left {
                self.show(out);
            }
            return;
        }
        let name = command.or_else(|| told["title"].as_str().map(Into::into)).unwrap_or_else(|| id.into());
        let beside = beside(&name, &told["rawInput"]);
        if is_shell || runs || beside.is_some() {
            self.0.push(Call { id: id.into(), is_shell, name, beside, runs, is_left: false });
        }
    }

    /// The prompt is over: what it left running is the conversation's.
    pub fn leave(&mut self, agent: Agent, out: &mut Out) {
        let shells = agent == Agent::Antigravity;
        self.0.retain(|call| call.beside.is_some() || shells && call.is_shell && call.runs);
        let fresh = self.0.iter().any(|call| !call.is_left && call.runs);
        self.0.iter_mut().for_each(|call| call.is_left = true);
        if fresh {
            self.show(out);
        }
    }

    /// What runs beside the conversation for a prompt that is not over.
    pub fn beside(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter(|call| call.runs && !call.is_left).filter_map(|call| call.beside.as_deref())
    }

    fn show(&self, out: &mut Out) {
        let task = |call: &Call| Background {
            id: call.id.clone(),
            kind: if call.is_shell { BackgroundKind::Shell } else { BackgroundKind::Other },
            description: call.beside.as_ref().unwrap_or(&call.name).clone(),
            tool_id: Some(call.id.clone()),
        };
        out.event(Event::Background(self.0.iter().filter(|call| call.is_left && call.runs).map(task).collect()));
    }
}

/// How a call that is to run beside the conversation is named by what it is given.
fn beside(name: &str, input: &Value) -> Option<String> {
    let is_beside = input["run_in_background"] == true || input["background"] == true;
    let names = ["description", "command", "prompt", "task", "objective"];
    let label = || names.iter().find_map(|field| input[*field].as_str().filter(|label| !label.trim().is_empty()));
    is_beside.then(|| label().unwrap_or(name).into())
}
