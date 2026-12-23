//! A conversation that an agent sums up because it was asked to in words, for one that has no `/compact`.
//!
//! Nobody reads the answer as such. It is the summary that another conversation begins with.

use super::Acp;
use crate::{Event, Failure, Out, Outcome};
use api::threads::Phase;

const NONE: &str = "The agent wrote no summary, so the conversation was not compacted.";

impl Acp {
    /// Takes what was just said, from the event at `from` on, for the summary.
    pub(super) fn gather(&mut self, from: usize, out: &mut Out) {
        let Some(mut summary) = self.summary.take() else { return };
        for event in out.events.split_off(from) {
            match event {
                Event::Text(text) => summary += &text,
                // What it said before it looked at something is no part of it.
                Event::Tool(_) => summary.clear(),
                Event::Thinking(_)
                | Event::Tasks(_)
                | Event::Input { .. }
                | Event::Output { .. }
                | Event::Progress { phase: Phase::Working | Phase::Thinking | Phase::Tool, .. } => {}
                Event::Done(Outcome::Done) => {
                    let said = summary.trim();
                    if said.is_empty() {
                        out.event(Event::Done(Outcome::Failed { why: Failure::Other, message: NONE.into() }));
                    } else {
                        // Another process begins with it.
                        self.worn = true;
                        out.event(Event::Summed(said.into()));
                        out.event(Event::Done(Outcome::Done));
                    }
                    return;
                }
                Event::Done(outcome) => {
                    out.event(Event::Done(outcome));
                    return;
                }
                other => {
                    out.event(other);
                    continue;
                }
            }
            out.event(Event::phase(Phase::Compacting));
        }
        self.summary = Some(summary);
    }
}
