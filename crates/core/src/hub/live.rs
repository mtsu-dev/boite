//! What is known only while the core runs, by conversation.

use crate::Caller;
use api::{
    MessageId, SessionId, ThreadId,
    devices::Role,
    messages::{Part, Text, Thinking, Tool},
    threads::{Load, Progress},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub struct Live {
    running: HashMap<ThreadId, Arc<Running>>,
    /// The incognito conversations and those below one, with the device that started them, if one did. They stay here
    /// once they are erased: what is still told of one is for nobody else either.
    private: HashMap<ThreadId, Option<SessionId>>,
}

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
        self.running.get(&thread).map(|running| &**running)
    }

    pub fn threads(&self) -> impl Iterator<Item = ThreadId> {
        self.running.keys().copied()
    }

    pub fn edit(&mut self, thread: ThreadId) -> &mut Running {
        Arc::make_mut(self.running.entry(thread).or_default())
    }

    pub fn clear(&mut self, thread: ThreadId) {
        self.running.remove(&thread);
    }

    pub fn is_private(&self, thread: ThreadId) -> bool {
        self.private.contains_key(&thread)
    }

    /// The device that started a private conversation.
    pub fn starter(&self, thread: ThreadId) -> Option<SessionId> {
        self.private.get(&thread).copied().flatten()
    }

    pub fn keep_private(&mut self, thread: ThreadId, starter: Option<SessionId>) {
        self.private.insert(thread, starter);
    }

    /// Whether nobody may tell a caller of a conversation: to a device, a private one that it did not start.
    pub fn hides(&self, thread: ThreadId, caller: Caller) -> bool {
        let Caller::Paired(own, Role::Device) = caller else { return false };
        self.private.get(&thread).is_some_and(|starter| *starter != Some(own))
    }

    /// The private ones that a caller started.
    pub fn own(&self, caller: Caller) -> HashSet<ThreadId> {
        self.private.keys().copied().filter(|thread| !self.hides(*thread, caller)).collect()
    }

    /// All that it hides.
    pub fn hidden(&self, caller: Caller) -> Vec<ThreadId> {
        self.private.keys().copied().filter(|thread| self.hides(*thread, caller)).collect()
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
