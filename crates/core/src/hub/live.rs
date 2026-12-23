//! What is known only while the core runs, by conversation.

use api::{
    MessageId, ThreadId,
    messages::{Part, Text, Thinking, Tool},
    threads::{Load, Progress},
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub struct Live(HashMap<ThreadId, Arc<Running>>);

/// A conversation at work.
#[derive(Clone, Debug, Default)]
pub struct Running {
    pub progress: Option<Progress>,
    pub load: Option<Load>,
    /// Parts of a message that are ahead of the journal, by place: text that is still being written, the output of a
    /// call that still runs. They are shown over what the journal has.
    pub parts: BTreeMap<(MessageId, usize), Part>,
}

impl Live {
    pub fn get(&self, thread: ThreadId) -> Option<&Running> {
        self.0.get(&thread).map(|running| &**running)
    }

    pub fn threads(&self) -> impl Iterator<Item = ThreadId> {
        self.0.keys().copied()
    }

    pub fn edit(&mut self, thread: ThreadId) -> &mut Running {
        Arc::make_mut(self.0.entry(thread).or_default())
    }

    pub fn clear(&mut self, thread: ThreadId) {
        self.0.remove(&thread);
    }
}

impl Running {
    /// The parts of one message that are ahead of the journal, in order.
    pub fn parts_of(&self, message: MessageId) -> impl Iterator<Item = (usize, &Part)> {
        self.parts.range((message, 0)..=(message, usize::MAX)).map(|((_, index), part)| (*index, part))
    }

    /// Adds to a text that is being written.
    pub fn append(&mut self, message: MessageId, index: usize, more: &str) {
        if let Some(
            Part::Text(Text { text, .. })
            | Part::Thinking(Thinking { text, .. })
            | Part::Tool(Tool { input_text: Some(Some(text)), .. }),
        ) = self.parts.get_mut(&(message, index))
        {
            text.push_str(more);
        }
    }
}
