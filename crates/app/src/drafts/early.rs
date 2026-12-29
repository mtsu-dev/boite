//! What was sent and cannot leave yet: its agent is not known, its conversation is being made, or the prompt it replaces
//! is still there. The core has it as if it were in the box, should the window close before it goes.

use super::written::Written;
use crate::{
    files::File,
    web::points::{self, Points},
};
use api::{
    composer::{Choice, Named, Queued},
    messages::Kind,
    references::PreviewReference,
};
use serde_json::Value;

pub(super) struct Early {
    pub(super) item: Queued,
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

    /// It goes, or comes back in the box. Gives it with the names that its files have by now.
    pub fn freed(&mut self, id: &str) -> Option<Queued> {
        self.take_early(id).map(|early| early.item)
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

    /// What was sent from a conversation that is not there yet.
    pub(super) fn starting(&self) -> impl Iterator<Item = &Queued> {
        self.early.iter().map(|early| &early.item)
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

    /// The texts to write down, in their order, with what each names of pages. The pictures of all of them go in a row,
    /// so each text names its own after those before it.
    fn parts(&self) -> Vec<(String, Vec<PreviewReference>)> {
        let pictures = |item: &Queued| item.attachments.iter().filter(|file| file.kind == Kind::Image).count();
        let early = self.early.iter().map(|early| &early.item);
        let early = early.map(|item| (&*item.text, points::read(&item.more), pictures(item)));
        let mut before = 0;
        let parts = early.chain([(&*self.text, self.points.all().to_vec(), self.pictures())]);
        let parts = parts.map(|(text, mut points, count)| {
            let text = points::renumber(&mut points, text, count, |number| Some(before + number));
            before += count;
            (text, points)
        });
        parts.collect()
    }

    /// The text to write down.
    pub(super) fn whole(&self) -> String {
        let texts = self.parts().into_iter().map(|(text, _)| text);
        texts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")
    }

    /// What that text names of pages, at its places in the whole.
    pub(super) fn pointed(&self) -> Vec<Value> {
        let mut all = Points::default();
        let mut whole = String::new();
        for (text, points) in self.parts().into_iter().rev() {
            if !text.is_empty() {
                whole = if whole.is_empty() { text } else { format!("{text}\n{whole}") };
            }
            all.before(points, &whole);
        }
        points::values(all.all())
    }

    /// The files of what left the box.
    pub(super) fn gone_with(&self) -> Vec<String> {
        let files = self.early.iter().flat_map(|early| &early.item.attachments);
        files.map(|file| file.asset_id.clone()).collect()
    }

    /// The files to write down.
    pub(super) fn named(&self) -> impl Iterator<Item = Named> {
        let early = self.early.iter().flat_map(|early| early.item.attachments.iter().cloned());
        early.chain(self.files.iter().filter_map(File::named))
    }
}
