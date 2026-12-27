//! What was sent and cannot leave yet: its agent is not known, its conversation is being made, or the prompt it replaces
//! is still there. The core has it as if it were in the box, should the window close before it goes.

use super::written::Written;
use crate::{
    files::File,
    web::points::{self, Points},
};
use api::composer::{Choice, Named, Queued};
use serde_json::Value;

pub(super) struct Early {
    item: Queued,
    /// What its conversation is to begin with, once that is asked for.
    on: Option<On>,
}

struct On {
    choice: Option<Choice>,
    worktree: Option<bool>,
}

impl Written {
    /// Keeps a prompt that left the box with what is written down.
    pub fn hold(&mut self, item: &Queued) {
        if self.early.iter().all(|early| early.item.id != item.id) {
            self.early.push(Early { item: item.clone(), on: None });
        }
        self.due = Some(0.0);
    }

    /// It goes, or comes back in the box.
    pub fn freed(&mut self, id: &str) {
        self.take_early(id);
    }

    fn take_early(&mut self, id: &str) -> Option<Early> {
        self.due = Some(0.0);
        let at = self.early.iter().position(|early| early.item.id == id)?;
        Some(self.early.remove(at))
    }

    /// The conversation of this prompt is being made: the next one written here begins as any other. Says whether it has
    /// a worktree of its own.
    pub fn begins(&mut self, id: &str) -> bool {
        let on = On { choice: self.choice.take(), worktree: self.worktree.take() };
        let isolated = on.worktree == Some(true);
        if let Some(early) = self.early.iter_mut().find(|early| early.item.id == id) {
            early.on = Some(on);
        }
        isolated
    }

    /// It could not be made: the prompt is here again, with what its conversation was to begin with.
    pub fn not_begun(&mut self, item: Queued) {
        if let Some(On { choice, worktree }) = self.take_early(&item.id).and_then(|early| early.on) {
            // What the person chose since is the last word.
            self.choice = self.choice.take().or(choice);
            self.worktree = worktree.or(self.worktree);
        }
        self.back(item);
    }

    /// What the conversation written down here is to begin with.
    pub(super) fn on(&self) -> (&Option<Choice>, Option<bool>) {
        let on = self.early.iter().rev().find_map(|early| early.on.as_ref());
        on.map_or((&self.choice, self.worktree), |on| (&on.choice, on.worktree))
    }

    /// The text to write down.
    pub(super) fn whole(&self) -> String {
        let texts = self.early.iter().map(|early| &*early.item.text).chain([&*self.text]);
        texts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")
    }

    /// What that text names of pages, at its places in the whole.
    pub(super) fn pointed(&self) -> Vec<Value> {
        let mut all = Points::default();
        let early = self.early.iter().map(|early| (&*early.item.text, points::read(&early.item.more)));
        let mut whole = String::new();
        for (text, points) in
            early.chain([(&*self.text, self.points.all().to_vec())]).collect::<Vec<_>>().into_iter().rev()
        {
            if !text.is_empty() {
                whole = if whole.is_empty() { text.into() } else { format!("{text}\n{whole}") };
            }
            all.before(points, &whole);
        }
        points::values(all.all())
    }

    /// The files to write down.
    pub(super) fn named(&self) -> impl Iterator<Item = Named> {
        let early = self.early.iter().flat_map(|early| early.item.attachments.iter().cloned());
        early.chain(self.files.iter().filter_map(File::named))
    }
}
