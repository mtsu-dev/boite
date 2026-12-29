//! What the box holds in the place of something else, until it is sent or let go of. The other is never lost with it, and
//! what is written for another reason never goes in its place.

use super::written::Written;
use crate::files::File;
use api::{MessageId, composer::Queued};
use std::mem;

pub enum Instead {
    /// A prompt of the conversation, and whether what goes in its place left the box for it.
    Sent(MessageId, bool),
    /// One that waited, as it was, and its place among the others.
    Waiting(usize, Box<Queued>),
}

impl Written {
    /// Whether what was here is on its way to the place of a prompt. What is written since is for later.
    pub fn is_going(&self) -> bool {
        matches!(self.instead, Some(Instead::Sent(_, true)))
    }

    /// Leaves what is being changed as it was.
    pub fn let_go(&mut self) {
        if !self.is_going() {
            let instead = self.instead.take();
            self.clear();
            self.wait_again(instead);
        }
    }

    /// What is in the box is only itself from now on. One that waited does so again when nothing is left of it here.
    pub fn part(&mut self) {
        if !self.is_going() {
            let instead = self.instead.take().filter(|_| self.is_empty());
            self.wait_again(instead);
        }
    }

    fn wait_again(&mut self, instead: Option<Instead>) {
        if let Some(Instead::Waiting(at, item)) = instead {
            self.withdrawn.retain(|id| *id != item.id);
            self.queued.insert(at.min(self.queued.len()), *item);
            self.due = Some(0.0);
        }
    }

    /// Takes one that waits back in the box.
    pub(super) fn take_back(&mut self, id: &str) {
        self.part();
        let queued = self.queued.iter().position(|item| item.id == id);
        let found = queued.map(|at| (at, self.queued.remove(at)));
        self.withdrawn.extend(found.iter().map(|(_, item)| item.id.clone()));
        // The core may not have heard of it yet: it is the last of them there.
        if let Some((at, item)) = found.or_else(|| Some((self.queued.len(), self.withdraws(id)?))) {
            let blank = self.is_empty() && !self.is_going();
            let kept = Box::new(item.clone());
            self.back(item);
            if blank {
                self.instead = Some(Instead::Waiting(at, kept));
            }
        }
    }

    /// Empties the box into what goes in the place of this prompt.
    pub fn replace(&mut self, message: MessageId) -> Queued {
        let item = self.leave();
        self.instead = Some(Instead::Sent(message, true));
        self.hold(&item);
        item
    }

    /// Makes room for another prompt. The files that the person added stay.
    pub fn walk_on(&mut self) {
        let brought = mem::take(&mut self.brought);
        let own = mem::take(&mut self.files).into_iter().filter(|file| !brought.contains(&file.number)).collect();
        self.clear();
        self.files = own;
    }

    /// It can go there now.
    pub fn replaced(&mut self, item: Queued) {
        self.instead = None;
        self.freed(&item.id);
        self.send(item, false);
    }

    /// It cannot: it is here again, to be tried once more unless something else was written meanwhile. It is a prompt
    /// like any other when the one it was for is no more.
    pub fn not_replaced(&mut self, message: Option<MessageId>, item: Queued) {
        self.instead = None;
        self.freed(&item.id);
        let blank = self.is_empty();
        self.back(item);
        self.instead = message.filter(|_| blank).map(|message| Instead::Sent(message, false));
    }

    /// Takes the text out, to be set aside. What it was to replace stays as it is, with its files.
    pub(super) fn put_aside(&mut self) -> Option<String> {
        let text = mem::take(&mut self.text);
        if !self.is_going() {
            let brought = mem::take(&mut self.brought);
            let instead = self.instead.take();
            let theirs = |file: &File| match &instead {
                Some(Instead::Sent(..)) => brought.contains(&file.number),
                Some(Instead::Waiting(_, item)) => item.attachments.iter().any(|one| file.was(&one.asset_id)),
                None => false,
            };
            self.files.retain(|file| !theirs(file));
            self.wait_again(instead);
        }
        self.typed(0.0);
        Some(text).filter(|text| !text.trim().is_empty())
    }
}
