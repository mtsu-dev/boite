//! How a prompt goes to the agent, and how its turn ends.

use super::{Acp, Agent, Asked, State, agent::blocks, antigravity, antigravity::output::Output, opening::is_gone};
use crate::{Attachment, Codec, Event, Failure, Look, Out, Outcome, Seen, Step as LastStep, cache, rpc::Fault};
use api::threads::Phase;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, mem::take, time::Duration};

/// How often to look whether the agents that a prompt left still work, and how many times to find nothing new.
const LOOK: Duration = Duration::from_secs(1);
const QUIET: u32 = 3;

/// What Antigravity wrote down of a prompt says more of its end than its answer does.
#[derive(Debug, Default, Serialize, Deserialize)]
pub enum Ending {
    #[default]
    None,
    /// The prompt waits until it is known which step was the last one before it.
    Before(Value),
    /// The prompt runs, from this step on. Without one, nothing can be known.
    Runs(Option<i64>),
    /// It ended so, and its last step is not known yet.
    After { from: i64, told: Value },
    /// The agents it started may still work.
    Holds {
        told: Value,
        from: Option<i64>,
        calls: Vec<String>,
        quiet: u32,
        looks: bool,
        is_first: bool,
        at_work: BTreeSet<String>,
    },
    /// The process is gone. These worked when it was last seen, and are looked for once more.
    Gone { at_work: BTreeSet<String>, looks: bool },
}

impl Ending {
    pub fn holds(&self) -> bool {
        matches!(self, Self::Holds { is_first: false, .. })
    }

    pub fn waits(&self) -> Option<Duration> {
        matches!(self, Self::Holds { looks: false, .. }).then_some(LOOK)
    }

    pub fn woken(&mut self) {
        if let Self::Holds { looks, .. } = self {
            *looks = true;
        }
    }

    pub fn dies(&mut self) {
        let at_work = match take(self) {
            Self::Holds { at_work, .. } | Self::Gone { at_work, .. } => at_work,
            Self::None | Self::Before(_) | Self::Runs(_) | Self::After { .. } => BTreeSet::new(),
        };
        *self = Self::Gone { at_work, looks: true };
    }

    /// The agents that a prompt left, by their names.
    pub fn at_work(&self) -> impl Iterator<Item = &str> {
        let names = match self {
            Self::Holds { at_work, .. } | Self::Gone { at_work, .. } => Some(at_work),
            Self::None | Self::Before(_) | Self::Runs(_) | Self::After { .. } => None,
        };
        names.into_iter().flatten().map(|name| &**name)
    }

    /// The agent said something.
    pub fn stirs(&mut self) {
        if let Self::Holds { quiet, .. } = self {
            *quiet = 0;
        }
    }
}

impl Acp {
    /// A turn begins.
    pub(super) fn begin(&mut self) {
        self.prepare();
        self.cards = Default::default();
        self.permitted.clear();
        (self.compacts, self.failed, self.message) = (false, None, None);
        self.meter.begin(self.session.spent.filter(|_| self.resumed));
    }

    pub(super) fn send(&mut self, out: &mut Out) {
        if self.agent == Agent::Antigravity {
            let files = self.waiting.iter_mut().flat_map(|prompt| &mut prompt.attachments);
            files.for_each(antigravity::as_it_takes);
        }
        let is_image = |attachment: &Attachment| matches!(attachment, Attachment::Image { .. });
        let has_images = self.waiting.iter().any(|prompt| prompt.attachments.iter().any(is_image));
        if has_images && !self.sees() {
            return self.fail(format!("{} takes no images", self.session.called), out);
        }
        let blocks: Vec<_> = take(&mut self.waiting).iter().flat_map(blocks).collect();
        if let Some(model) =
            self.controls.model(self.agent).filter(|model| self.session.model.as_deref() != Some(model))
        {
            out.event(Event::Model(model.into()));
        }
        self.state = State::Answering;
        if self.agent == Agent::Antigravity {
            self.ending = Ending::Before(json!(blocks));
        } else {
            self.submit(json!(blocks), out);
        }
    }

    fn submit(&mut self, blocks: Value, out: &mut Out) {
        self.ask("session/prompt", json!({ "prompt": blocks }), Asked::Prompt, out);
        out.event(Event::phase(Phase::Waiting));
    }

    pub(super) fn prompted(&mut self, told: Value, out: &mut Out) {
        self.meter.spend(&told["usage"], out);
        let model = self.session.model.as_deref().filter(|_| self.about["agentInfo"]["name"] == "OpenCode");
        if let Some(cached) = model.and_then(cache::opencode) {
            out.event(Event::Cached(Some(cached)));
        }
        let ends = told["stopReason"] == "end_turn" || told["stopReason"].is_null();
        let from = match take(&mut self.ending) {
            Ending::Runs(from) if self.state != State::Stopping => from,
            _ => return self.conclude(&told, &LastStep::default(), out),
        };
        let calls: Vec<_> = self.cards.ids().cloned().collect();
        if ends && !calls.is_empty() && !self.output.is_suspect() {
            let at_work = BTreeSet::new();
            self.ending = Ending::Holds { told, from, calls, quiet: 0, looks: true, is_first: true, at_work };
        } else {
            self.look_back(told, from, out);
        }
    }

    /// Asks what the last step was, where that says more than the answer.
    fn look_back(&mut self, told: Value, from: Option<i64>, out: &mut Out) {
        let asks = matches!(told["stopReason"].as_str(), None | Some("end_turn" | "refusal"));
        match from.filter(|_| asks) {
            Some(from) => self.ending = Ending::After { from, told },
            None => self.conclude(&told, &LastStep::default(), out),
        }
    }

    pub(super) fn look(&self) -> Option<Look> {
        let conversation = self.session.resume.clone()?;
        match &self.ending {
            Ending::Before(_) => Some(Look::LastStep { conversation, after: None }),
            Ending::After { from, .. } => Some(Look::LastStep { conversation, after: Some(*from) }),
            Ending::Holds { looks: true, .. } | Ending::Gone { looks: true, .. } => {
                Some(Look::Children { conversation, calls: self.cards.ids().cloned().collect() })
            }
            Ending::Holds { .. } | Ending::Gone { .. } | Ending::Runs(_) | Ending::None => None,
        }
    }

    pub(super) fn saw(&mut self, seen: Seen, out: &mut Out) {
        match (take(&mut self.ending), seen) {
            (Ending::Before(blocks), seen) => {
                let from = match seen {
                    Seen::LastStep(step) => Some(step.at.unwrap_or(-1)),
                    Seen::Children { .. } | Seen::Nothing => None,
                };
                self.output.begin(from.is_some());
                self.ending = Ending::Runs(from);
                self.submit(blocks, out);
            }
            (Ending::After { told, .. }, Seen::LastStep(step)) => self.conclude(&told, &step, out),
            (Ending::After { told, .. }, Seen::Children { .. } | Seen::Nothing) => {
                self.conclude(&told, &LastStep::default(), out);
            }
            (Ending::Holds { told, from, calls, quiet, is_first, .. }, seen) => {
                let (launched, at_work, owes) = match seen {
                    Seen::Children { launched, at_work, owes_answer } => (launched, at_work, owes_answer),
                    Seen::LastStep(_) | Seen::Nothing => (0, BTreeSet::new(), false),
                };
                if is_first && launched == 0 {
                    return self.look_back(told, from, out);
                }
                let busy = !at_work.is_empty()
                    || !self.asks.is_empty()
                    || self.cards.runs_beside(&calls)
                    || owes && !self.output.is_suspect();
                let quiet = if busy || is_first { 0 } else { quiet + 1 };
                if quiet > QUIET {
                    return self.look_back(told, from, out);
                }
                self.ending = Ending::Holds { told, from, calls, quiet, looks: false, is_first: false, at_work };
            }
            (Ending::Gone { at_work: known, .. }, seen) => {
                let at_work = match seen {
                    Seen::Children { launched: 1.., at_work, .. } => at_work,
                    // What cannot be read says nothing against what was read before.
                    Seen::Children { .. } | Seen::LastStep(_) | Seen::Nothing => known,
                };
                self.ending = Ending::Gone { at_work, looks: false };
            }
            (ending @ (Ending::Runs(_) | Ending::None), _) => self.ending = ending,
        }
    }

    /// The agent is done with a prompt. The turn goes on if words were added to it that it does not have.
    fn conclude(&mut self, told: &Value, step: &LastStep, out: &mut Out) {
        let (stopped, why) = (self.state == State::Stopping, told["stopReason"].as_str());
        let yields = self.state == State::Yielding;
        self.state = State::Ready;
        self.message = self.message.take().map(|_| "before".into());
        // Any other end says itself why.
        if self.agent == Agent::Antigravity
            && !stopped
            && matches!(why, None | Some("end_turn" | "refusal"))
            && let Some(failure) = self.output.finish(why == Some("refusal"), step, out)
        {
            // Only another process can reach its server again.
            self.worn = yields
                || matches!(&failure, Outcome::Failed { message, .. } if message.ends_with("connection was lost."));
            return self.finish(failure, out);
        }
        if let Some(why) = self.failed.take().filter(|_| !stopped) {
            return self.fail(why, out);
        }
        match why {
            _ if stopped => self.finish(Outcome::Stopped, out),
            Some("end_turn") | None if !self.waiting.is_empty() => {
                self.prepare();
                self.advance(out);
            }
            Some("cancelled") => self.finish(Outcome::Stopped, out),
            Some("end_turn") | None => self.finish(Outcome::Done, out),
            Some(why) => self.fail(format!("the agent stopped: {why}"), out),
        }
    }

    /// It answered the prompt with an error.
    pub(super) fn unanswered(&mut self, fault: &Fault, out: &mut Out) {
        let stopped = self.state == State::Stopping;
        // One that was only asked to stop may say so with an error, and still has the conversation.
        self.worn = self.state != State::Yielding || is_gone(fault);
        self.state = State::Ready;
        self.ending = Ending::None;
        self.meter.spend(&fault.data["usage"], out);
        self.finish(if stopped { Outcome::Stopped } else { failure(fault) }, out);
    }

    pub(super) fn finish(&mut self, outcome: Outcome, out: &mut Out) {
        if outcome == Outcome::Stopped {
            // A failure that a stop comes across is no part of the answer.
            self.output.finish(false, &LastStep::default(), out);
        }
        self.release(out);
        self.output = Output::default();
        self.ending = Ending::None;
        self.work.leave(self.agent, out);
        take(&mut self.waiting).iter().for_each(|prompt| out.untold(prompt));
        self.asks.clear();
        (self.changing, self.moving) = (None, false);
        self.name(out);
        out.event(Event::Done(outcome));
    }

    fn fail(&mut self, message: String, out: &mut Out) {
        self.finish(Outcome::Failed { why: Failure::Other, message }, out);
    }
}

pub fn failure(fault: &Fault) -> Outcome {
    let limit = &fault.data["limit"];
    let why = match (fault.code, fault.data["status"].as_u64()) {
        _ if limit["resetsIn"].is_i64() => Failure::LimitFor { millis: limit["resetsIn"].as_i64().unwrap_or_default() },
        _ if limit.is_object() => Failure::Limit { resets_at: limit["resetsAt"].as_i64() },
        // Before the code of a sign-in, which some send with every refusal of a provider.
        (_, Some(402)) => Failure::Unpaid,
        (-32000, _) | (_, Some(401)) => Failure::SignedOut,
        (_, Some(429 | 500..=599)) => Failure::Busy,
        _ => Failure::Other,
    };
    Outcome::Failed { why, message: reason(fault) }
}

/// The reason of the agent, which may hide behind a bare "Internal error".
pub fn reason(fault: &Fault) -> String {
    let text = fault.data["details"].as_str().filter(|text| !text.is_empty()).unwrap_or(&fault.message);
    let short = text.trim_start_matches("Internal error:").trim();
    if short.is_empty() { fault.message.clone() } else { short.chars().take(2000).collect() }
}
