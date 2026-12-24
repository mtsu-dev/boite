//! The questions of a page. Nobody sees them in a browser without a window, and each stops every script of its page
//! until it has an answer. One that an action raised is accepted unless the agent decided otherwise before, and told with
//! that action. Any other is of a person or of a timer: an alert is accepted and a question declined, so that nobody
//! confirms by accident.

use crate::{
    hears::complaint,
    tab::{Page, Tab},
    wire::Event,
};
use anyhow::Result;
use api::browser::{Decision, Dialog};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

/// The most that are remembered.
const KEPT: usize = 20;
/// The most letters kept of one.
const MESSAGE: usize = 500;

/// How the next ones are answered.
#[derive(Default)]
pub struct Answers {
    declines: bool,
    text: Option<String>,
    /// How many actions run now.
    acts: u32,
}

/// While it lives, what the page asks is the agent's to answer.
pub struct Acts<'a>(&'a Tab);

impl Drop for Acts<'_> {
    fn drop(&mut self) {
        self.0.answers.lock().acts -= 1;
        // It was in use until now.
        self.0.uses.send_replace(Instant::now());
    }
}

impl Page {
    /// The questions since there were so many.
    pub(crate) fn dialogs_since(&self, before: usize) -> Vec<Dialog> {
        let new = (self.dialogs_raised - before).min(self.dialogs.len());
        self.dialogs.range(self.dialogs.len() - new..).cloned().collect()
    }
}

impl Tab {
    pub(crate) fn acts(&self) -> Acts<'_> {
        self.answers.lock().acts += 1;
        Acts(self)
    }

    pub(crate) fn is_acted_on(&self) -> bool {
        self.answers.lock().acts > 0
    }

    pub(crate) fn decides(&self, decision: Decision, text: Option<&String>) -> Value {
        let mut answers = self.answers.lock();
        let accepts = match decision {
            Decision::Status => {
                let next = if answers.declines { Decision::Dismiss } else { Decision::Accept };
                return json!({ "next": next, "recent": self.page().dialogs });
            }
            decision => decision == Decision::Accept,
        };
        (answers.declines, answers.text) = (!accepts, text.cloned());
        let done = if accepts { "accepted" } else { "dismissed" };
        let note = format!("alerts, confirms and prompts raised by the next actions will be {done}");
        json!({ "ok": true, "note": note })
    }

    pub(crate) fn answer(&self, event: &Event) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Asked {
            r#type: String,
            message: String,
            default_prompt: Option<String>,
        }
        let Asked { r#type: kind, message, default_prompt } = event.read()?;
        let leaves = kind == "beforeunload";
        let (acts, declines, text) = {
            let answers = self.answers.lock();
            (answers.acts > 0 && !leaves, answers.declines, answers.text.clone())
        };
        let accepted = if acts { !declines } else { leaves || kind == "alert" };
        let written = (accepted && kind == "prompt").then(|| text.or(default_prompt).unwrap_or_default());
        let answer = json!({ "accept": accepted, "promptText": written.clone().unwrap_or_default() });
        drop(self.session.send("Page.handleJavaScriptDialog", answer));
        self.page.send_modify(|page| {
            page.complain(complaint("console", "info", &format!("{kind} dialog: {message}"), None));
            if acts {
                page.dialogs_raised += 1;
                let value = (kind == "prompt").then_some(written);
                if page.dialogs.len() == KEPT {
                    page.dialogs.pop_front();
                }
                page.dialogs.push_back(Dialog {
                    r#type: kind,
                    message: message.chars().take(MESSAGE).collect(),
                    accepted,
                    value,
                });
            }
        });
        Ok(())
    }
}
