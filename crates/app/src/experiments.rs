//! What may become part of the window one day. Each is off until a person switches it on, and costs nothing until then.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Experiment {
    /// A turn as the wave of what was done in it, and the results it left.
    Wave,
    /// A team as a line of work for each of its agents, on the same clock.
    Score,
    /// The projects in categories that the person names, in their own order.
    Categories,
    /// What a person said to an agent outside Boite, brought in as a conversation.
    SessionImport,
    /// The canvas of the designs of a project.
    Design,
    /// A whip to crack over the window.
    Whip,
    /// A drawn scene behind a new conversation.
    DraftBackdrop,
    /// What a person says, given as it is to a model that hears.
    RawAudio,
    /// How the work of a conversation goes, from its row and from the title bar.
    WorkDetails,
}

/// Those that are on.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Value>")]
pub struct Experiments(HashSet<Experiment>);

impl From<Vec<Value>> for Experiments {
    /// As the person left them. One that this build no longer has is not on.
    fn from(kept: Vec<Value>) -> Self {
        Self(kept.into_iter().filter_map(|name| serde_json::from_value(name).ok()).collect())
    }
}

impl Experiments {
    pub fn is_on(&self, one: Experiment) -> bool {
        self.0.contains(&one)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_switched_on_is_on_the_next_time() {
        assert!(!Experiments::default().is_on(Experiment::Wave), "nothing is on at first");
        let read = |text: &str| serde_json::from_str::<Experiments>(text).expect("a list of names");
        let kept = read(r#"["score", "gone"]"#);
        assert!(kept.is_on(Experiment::Score) && !kept.is_on(Experiment::Wave));
    }
}
