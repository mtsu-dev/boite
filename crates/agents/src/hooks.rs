//! The person's own hooks: scripts that an agent runs by itself on what happens to it.

use crate::{Event, PartEvent};
use api::{hooks::Outcome, messages::Part};

/// How much of what a hook says goes in the conversation, in letters.
const SAID: usize = 500;

/// A hook ended the turn, of which the agent writes nothing else.
pub fn ended(event: &str, outcome: Outcome, said: &str) -> Event {
    let message = said.trim().chars().take(SAID).collect();
    Event::Part(Box::new(PartEvent(Part::Hook { event: event.into(), outcome, message })))
}
