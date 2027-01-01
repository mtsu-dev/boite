//! The dialogs of pi's extensions, which wait for an answer, and what those only say.

use super::{Pi, State};
use crate::{
    About, Ask, Event, Out, Reply,
    read::{list, text, words},
};
use api::{logs::Level, messages::Part, questions::QuestionOption, threads::Phase};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{mem::take, time::Duration};

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Dialog {
    kind: Kind,
    /// How long pi waits for the answer. It goes on without, and does not say so.
    within: Option<Duration>,
}

#[derive(Debug, Serialize, Deserialize)]
enum Kind {
    /// The answer is one of these.
    Select(Vec<String>),
    Confirm,
    Words,
}

impl Pi {
    pub(super) fn dialog(&mut self, told: &Value, out: &mut Out) {
        let choices: Vec<String> = list(&told["options"]).filter_map(Value::as_str).map(String::from).collect();
        let kind = match words(&told["method"]) {
            "notify" => return self.notify(told, out),
            "setStatus" => return self.status(told),
            // There is no place for them in a conversation.
            "setWidget" | "setTitle" | "set_editor_text" => return,
            "select" => Some(Kind::Select(choices)),
            "confirm" => Some(Kind::Confirm),
            "input" | "editor" => Some(Kind::Words),
            _ => None,
        };
        let Some(id) = told["id"].as_str() else { return };
        let is_asked = matches!(self.state, State::Starting | State::Running) && !self.turn.is_stopped;
        // An extension that nobody answers waits for ever.
        let Some(kind) = kind.filter(|_| is_asked) else { return cancel(id, out) };
        let option = |id: &str, label: &str| QuestionOption { id: id.into(), label: label.into(), description: None };
        let options = match &kind {
            Kind::Select(choices) => {
                choices.iter().enumerate().map(|(index, label)| option(&index.to_string(), label)).collect()
            }
            Kind::Confirm => vec![option("yes", "Yes"), option("no", "No")],
            Kind::Words => vec![],
        };
        let title = Some(words(&told["title"])).filter(|title| !title.is_empty()).unwrap_or("pi asks");
        let texts = [title, words(&told["message"]), words(&told["prefill"])];
        let asks = texts.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n");
        let allow_text = matches!(kind, Kind::Words);
        let within = told["timeout"].as_u64().filter(|time| *time > 0).map(Duration::from_millis);
        self.turn.dialogs.insert(id.into(), Dialog { kind, within });
        let about = About::Question { text: asks, options, allow_text, multiple: false, waits: true };
        out.event(Event::Ask(Box::new(Ask { id: id.into(), about })));
        out.event(Event::phase(Phase::Waiting));
    }

    pub(super) fn reply(&mut self, ask: &str, reply: Reply, out: &mut Out) {
        let Some(dialog) = self.turn.dialogs.remove(ask) else { return };
        let Reply::Answered(answer) = reply else { return cancel(ask, out) };
        let chosen = answer.option_ids.first();
        let mut told = json!({ "type": "extension_ui_response", "id": ask });
        match dialog.kind {
            Kind::Confirm => told["confirmed"] = json!(chosen.is_some_and(|chosen| chosen == "yes")),
            // The extension takes it as it is, so nothing goes ahead of it: the card alone says that a script gave it.
            Kind::Words => told["value"] = json!(answer.text.unwrap_or_default()),
            Kind::Select(choices) => {
                let choice = chosen.and_then(|chosen| chosen.parse::<usize>().ok()).and_then(|at| choices.get(at));
                match choice {
                    Some(choice) => told["value"] = json!(choice),
                    None => return cancel(ask, out),
                }
            }
        }
        out.send(&told);
    }

    /// pi went on, so what waits only for a while was not answered in time.
    pub(super) fn expire(&mut self, out: &mut Out) {
        for (id, _) in self.turn.dialogs.extract_if(.., |_, dialog| dialog.within.is_some()) {
            out.event(Event::Withdraw(id));
        }
    }

    /// The dialog that waits the least, and how long.
    pub(super) fn brief(&self) -> Option<(&String, Duration)> {
        let brief = self.turn.dialogs.iter().filter_map(|(id, dialog)| Some((id, dialog.within?)));
        brief.min_by_key(|(_, within)| *within)
    }

    /// Nobody is to answer any more.
    pub(super) fn cancel_all(&mut self, out: &mut Out) {
        for id in take(&mut self.turn.dialogs).into_keys() {
            cancel(&id, out);
            out.event(Event::Withdraw(id));
        }
    }

    /// Often all that a command of an extension does. An error of it is not one of the turn.
    fn notify(&mut self, told: &Value, out: &mut Out) {
        let message = text(&told["message"]);
        let is_turn = !matches!(self.state, State::Opening | State::Shut | State::Ready);
        match words(&told["notifyType"]) {
            _ if message.is_empty() => {}
            _ if !is_turn => out.event(Event::Log(Level::Info, format!("pi extension: {message}"))),
            "error" => out.event(Event::part(Part::Error { message })),
            _ => out.event(Event::part(Part::Text(api::messages::Text {
                text: format!("pi: {message}"),
                ..Default::default()
            }))),
        }
    }
}

fn cancel(id: &str, out: &mut Out) {
    out.send(&json!({ "type": "extension_ui_response", "id": id, "cancelled": true }));
}

/// Whether pi says something it could not while an extension waits.
pub(super) fn is_past(told: &Value) -> bool {
    ["message_start", "tool_execution_end", "turn_end", "agent_end", "agent_settled"].contains(&words(&told["type"]))
}
