//! What Muse waits for: a choice at each stage of an approval, or answers to its questions.
//!
//! The commands of one line are approved one by one. Each is a card, and its answer is for that stage alone.

use super::{Asked, Muse, State};
use crate::{
    About, Ask, Event, Out, Reply,
    command::{LATER, in_words},
    read::{list, options, question, string, text},
};
use api::threads::{PermissionMode, Phase};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What an answer has to say.
#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Wait {
    /// One of these choices, for this stage of an approval.
    Stage { approval: String, stage: Value, choices: Vec<Value> },
    /// What the person says to one question of several, by its name there.
    Question { prompt: String, name: String, multiple: bool },
}

impl Wait {
    /// The name of all that is asked together.
    fn of(&self) -> &str {
        match self {
            Self::Stage { approval, .. } => approval,
            Self::Question { prompt, .. } => prompt,
        }
    }
}

impl Muse {
    /// An approval that waits, or something new about it: only another stage is another question.
    pub(super) fn approval(&mut self, method: &str, params: &Value, out: &mut Out) {
        let (approval, stage) = (text(&params["approvalId"]), params["currentRequirementId"].clone());
        let is_known = self.turn.stages.contains_key(&approval);
        if is_known == (method == "approval/requested") || self.turn.stages.get(&approval) == Some(&stage) {
            return;
        }
        self.withdraw(&approval, out);
        self.turn.stages.insert(approval.clone(), stage.clone());
        let choices = params["availableChoices"].as_array().cloned().unwrap_or_default();
        let id = format!("{approval} {}", stage["sourceIndex"]);
        self.turn.asks.insert(id.clone(), Wait::Stage { approval, stage, choices });
        let ask = Box::new(Ask { id: id.clone(), about: card(params) });
        let asks = match self.session.permission_mode {
            PermissionMode::Yolo => return self.reply(&id, Reply::Allow { always: false }, out),
            PermissionMode::AcceptEdits if let Some(path) = edited(params) => Event::Edit { ask, path },
            _ => Event::Ask(ask),
        };
        self.waits(asks, out);
    }

    pub(super) fn questions(&mut self, params: &Value, out: &mut Out) {
        let prompt = text(&params["userInputId"]);
        // Something else than the tool of its model may ask, and so may a subagent, in a turn that no message reaches.
        let is_models = params["toolName"].as_str().is_none_or(|tool| tool.starts_with("request_user_input"));
        let turn = if let State::Running(turn) = &self.state { Some(turn.as_str()) } else { None };
        let waits = !is_models || params["turnId"].as_str().is_some_and(|asks| turn != Some(asks));
        for asked in list(&params["questions"]) {
            let (name, multiple) = (text(&asked["id"]), asked["selection"]["mode"] == "multiple");
            let id = format!("{prompt} {name}");
            self.turn.asks.insert(id.clone(), Wait::Question { prompt: prompt.clone(), name, multiple });
            let (text, options) = (question(asked), options(asked));
            let about = About::Question { text, options, allow_text: true, multiple, waits };
            self.waits(Event::Ask(Box::new(Ask { id, about })), out);
        }
    }

    fn waits(&mut self, asks: Event, out: &mut Out) {
        self.turn.writing.stop();
        out.event(asks);
        out.event(Event::Progress { phase: Phase::Waiting, detail: None });
    }

    pub(super) fn reply(&mut self, ask: &str, reply: Reply, out: &mut Out) {
        match self.turn.asks.remove(ask) {
            Some(Wait::Stage { approval, stage, choices }) => {
                let Some(choice) = pick(&choices, &reply) else { return };
                let decided = json!({ "approvalId": approval, "requirementId": stage, "choiceId": choice["choiceId"] });
                self.order("approval/decide", decided, Asked::Nothing, out);
            }
            Some(Wait::Question { prompt, name, multiple }) => {
                self.turn.answers.extend(said(&name, multiple, reply));
                // Muse takes the answers together, once nobody is asked any more.
                if self.turn.asks.values().any(|wait| wait.of() == prompt) {
                    return;
                }
                let answers = std::mem::take(&mut self.turn.answers);
                if answers.is_empty() {
                    return self.order("userInput/cancel", json!({ "userInputId": prompt }), Asked::Nothing, out);
                }
                let answered = json!({ "userInputId": prompt, "answers": answers });
                self.order("userInput/answer", answered, Asked::Answers(prompt), out);
            }
            None => {}
        }
    }

    /// An approval is over. A rule that the person gave with another answer can have allowed it.
    pub(super) fn decided(&mut self, params: &Value, out: &mut Out) {
        let approval = text(&params["approvalId"]);
        if text(&params["decision"]).starts_with("approved") {
            for (id, _) in self.turn.asks.extract_if(.., |_, wait| wait.of() == approval) {
                out.event(Event::Granted(id));
            }
        }
        self.resolved(&params["approvalId"], out);
    }

    /// Muse no longer waits: somebody answered, or it gave up.
    pub(super) fn resolved(&mut self, asked: &Value, out: &mut Out) {
        let asked = text(asked);
        self.turn.stages.remove(&asked);
        self.withdraw(&asked, out);
    }

    fn withdraw(&mut self, asked: &str, out: &mut Out) {
        for (id, _) in self.turn.asks.extract_if(.., |_, wait| wait.of() == asked) {
            out.event(Event::Withdraw(id));
        }
    }
}

/// The card of an approval, or of the stage it is at.
fn card(params: &Value) -> About {
    let subject = &params["subject"];
    let kept = ["kind", "command", "path", "access", "host", "port", "target"];
    let input = kept.into_iter().filter(|name| !subject[name].is_null()).map(|name| (name, subject[name].clone()));
    let tool = [&params["toolName"], &subject["toolName"], &subject["kind"]].into_iter().find_map(Value::as_str);
    let tool = if subject["kind"] == "shell" { "Bash" } else { tool.unwrap_or("tool") };
    let stages = subject["stages"].as_array().filter(|stages| stages.len() > 1);
    let stage = stages.and_then(|stages| {
        let stage = stages.iter().find(|stage| stage["requirementId"] == params["currentRequirementId"])?;
        let words = stage["argv"].as_array()?.iter().filter_map(Value::as_str).collect::<Vec<_>>();
        Some(format!("Command {} of {}: {}", stage["position"], stages.len(), words.join(" ")))
    });
    let whole = ["command", "path", "host", "target"].into_iter().find_map(|name| subject[name].as_str());
    let description = stage.or(whole.or(params["rawArgs"].as_str()).map(String::from));
    About::Permission { tool: tool.into(), input: input.collect(), description, path: None }
}

/// The choice an answer stands for: the one that allows the least, or that lasts when it is to.
fn pick<'a>(choices: &'a [Value], reply: &Reply) -> Option<&'a Value> {
    let decisions: &[&str] = match reply {
        Reply::Allow { always: false } => &["approved", "approvedForSession", "approvedPolicyAmendment"],
        Reply::Allow { always: true } => &["approvedForSession", "approvedPolicyAmendment", "approved"],
        Reply::Deny | Reply::Answered(_) | Reply::Skipped | Reply::Later => &["denied", "deniedPolicyAmendment"],
    };
    let lasts = |choice: &&Value| ["once", "session"].iter().position(|scope| choice["scope"] == *scope).unwrap_or(2);
    let of = |decision: &&str| choices.iter().filter(|choice| choice["decision"] == **decision).min_by_key(lasts);
    // `abort` refuses the call, and the turn goes on. Some releases have no other refusal.
    decisions.iter().chain(&["abort"]).find_map(of)
}

/// The file that Muse wants to write, unless it protects that one or its own judge wants a person to see it.
fn edited(params: &Value) -> Option<String> {
    let subject = &params["subject"];
    let writes = subject["kind"] == "fileAccess" && matches!(subject["access"].as_str(), Some("write" | "readWrite"));
    let is_guarded = params["protectedWrite"] == true || params["judgeEscalated"] == true;
    string(&subject["path"]).filter(|_| writes && !is_guarded)
}

/// The most characters that Muse takes in an answer. With more, it takes none of them.
const LONGEST: usize = 500;
const CUT: &str = " [cut]";

/// What the person answered to one question, if anything.
fn said(name: &str, multiple: bool, reply: Reply) -> Option<Value> {
    let answer = match reply {
        Reply::Answered(answer) => answer,
        Reply::Later => return Some(json!({ "questionId": name, "freeText": LATER })),
        Reply::Allow { .. } | Reply::Deny | Reply::Skipped => return None,
    };
    let mut said = json!({ "questionId": name });
    match answer.option_ids.first() {
        Some(_) if multiple => said["selectedLabels"] = json!(answer.option_ids),
        Some(first) => said["selectedLabel"] = json!(first),
        None => {}
    }
    if let Some(text) = in_words(&answer).filter(|text| !text.trim().is_empty()) {
        // What says that a script wrote it leaves less room for its words.
        let is_over = answer.by_script == Some(true) && text.trim().chars().count() > LONGEST;
        let cut = || text.trim().chars().take(LONGEST - CUT.len()).chain(CUT.chars()).collect();
        said["freeText"] = json!(if is_over { cut() } else { text.trim().to_string() });
    }
    Some(said)
}
