//! What the box holds in the place of something else, until it is sent or let go of. The other is never lost with it, and
//! what is written for another reason never goes in its place.

use super::written::Written;
use crate::files::File;
use api::{
    MessageId,
    composer::{Input, Queued},
};
use std::mem;

pub enum Instead {
    /// A prompt of the conversation, and whether what goes in its place left the box for it.
    Sent(MessageId, bool),
    /// One that waited.
    Waiting(Box<Waited>),
}

/// What waited, as it was, and is changed in the box.
pub struct Waited {
    /// Its place among the others, and whether the core had yet to hear of it.
    at: usize,
    is_leaving: bool,
    pub(super) item: Queued,
    /// What the box calls each of its files.
    files: Vec<u64>,
    /// Those of them that were taken out of the box since: it goes with them when it waits again.
    pub(super) out: Vec<File>,
}

impl Waited {
    /// This one cannot go with it.
    pub(super) fn is_without(&mut self, file: u64) {
        while let Some(at) = self.files.iter().position(|number| *number == file) {
            self.files.remove(at);
            self.item.attachments.remove(at);
        }
        self.out.retain(|one| one.number != file);
    }
}

impl Written {
    /// Whether what was here is on its way to the place of a prompt. What is written since is for later.
    pub fn is_going(&self) -> bool {
        matches!(self.instead, Some(Instead::Sent(_, true)))
    }

    /// Leaves what is being changed as it was.
    pub fn let_go(&mut self) {
        if !self.is_going() {
            let files = mem::take(&mut self.files);
            self.keeps_out(files);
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
        let Some(Instead::Waiting(waited)) = instead else { return };
        let Waited { at, is_leaving, mut item, files, mut out } = *waited;
        self.withdrawn.retain(|id| *id != item.id);
        if self.leaving.iter().any(|one| one.id == item.id) {
            // Read from the disk since: the core may have heard that it was taken out, all the same.
            return self.resent.push(item.id);
        }
        if self.queued.iter().any(|one| one.id == item.id) {
            return;
        }
        // The core may have heard of it since.
        let waits = |input: &Input| input.queued.iter().find(|one| one.id == item.id).cloned();
        let there = self.input().and_then(waits).or_else(|| (!is_leaving).then(|| item.clone()));
        if let Some(there) = there {
            // The core has its files as they were, also one that was made lighter in the box.
            self.queued.insert(at.min(self.queued.len()), there);
            self.due = Some(0.0);
            return;
        }
        for (named, number) in item.attachments.iter_mut().zip(files) {
            let Some(at) = out.iter().position(|file| file.number == number) else { continue };
            let mut file = out.remove(at);
            // It is called as it is now, and goes with the prompt once the core has it.
            *named = file.goes_along().unwrap_or_else(|| named.clone());
            self.owed.extend(Some(file).filter(File::is_kept));
        }
        // The core may have had it, and heard that it was taken out.
        self.resent.push(item.id.clone());
        self.leaving.insert(at.min(self.leaving.len()), item);
        self.due = Some(0.0);
    }

    /// Keeps those that go with what waited, now that they leave the box.
    pub(super) fn keeps_out(&mut self, files: impl IntoIterator<Item = File>) {
        if let Some(Instead::Waiting(waited)) = &mut self.instead {
            let theirs = files.into_iter().filter(|file| waited.files.contains(&file.number));
            waited.out.extend(theirs);
        }
    }

    /// Those that were taken out of the box, and go with what waited should it do so again.
    pub(super) fn out(&self) -> &[File] {
        if let Some(Instead::Waiting(waited)) = &self.instead { &waited.out } else { &[] }
    }

    /// Takes one that waits back in the box.
    pub(super) fn take_back(&mut self, id: &str) {
        self.part();
        let queued = self.queued.iter().position(|item| item.id == id);
        let found = queued.map(|at| (at, self.queued.remove(at)));
        self.withdrawn.extend(found.iter().map(|(_, item)| item.id.clone()));
        // The core may not have heard of it yet.
        let is_leaving = found.is_none();
        let place = self.leaving.iter().position(|item| item.id == id);
        if let Some((at, item)) = found.or_else(|| Some((place?, self.withdraws(id)?))) {
            let blank = self.is_empty() && !self.is_going();
            let kept = item.clone();
            self.back(item);
            if blank {
                let files = self.files.iter().map(|file| file.number).collect();
                let waited = Waited { at, is_leaving, item: kept, files, out: Vec::new() };
                self.instead = Some(Instead::Waiting(waited.into()));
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
            let theirs = match &self.instead {
                Some(Instead::Sent(..)) => brought,
                Some(Instead::Waiting(waited)) => waited.files.clone(),
                None => Vec::new(),
            };
            let (theirs, own): (Vec<_>, _) =
                mem::take(&mut self.files).into_iter().partition(|file| theirs.contains(&file.number));
            self.files = own;
            self.keeps_out(theirs);
            let instead = self.instead.take();
            self.wait_again(instead);
        }
        self.typed(0.0);
        Some(text).filter(|text| !text.trim().is_empty())
    }
}
