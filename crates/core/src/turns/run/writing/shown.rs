//! A text as the clients and the journal have it.

use super::Open;
use api::{
    Time,
    messages::{Part, Text, Thinking},
};

/// How a text stands when it is shown.
pub(super) enum Shown {
    Grows,
    Ended { at: Time, is_said: bool },
}

impl Open {
    pub(super) fn part(&self, shown: Shown) -> Part {
        let text = self.text.clone();
        let (finished_at, complete) = match shown {
            Shown::Grows => (None, None),
            Shown::Ended { at, is_said } => (Some(at), is_said.then_some(true)),
        };
        if self.thinking {
            let (started_at, finished_at) = (Some(self.since), Some(finished_at));
            Part::Thinking(Thinking { text, started_at, finished_at, ..Thinking::default() })
        } else {
            Part::Text(Text { text, complete, ..Text::default() })
        }
    }
}
