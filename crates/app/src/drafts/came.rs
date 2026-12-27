//! What the app that came before this window had in its boxes, once the core said what it has.

use super::{Aside, Drafts};
use crate::{app::Shown, kept::Left};
use api::{
    Time,
    composer::{Input, Record, Value},
};
use std::{collections::BTreeMap, path::Path};

/// Puts the texts that were set aside there, for the window that is about to open.
pub fn bring(folder: &Path, texts: BTreeMap<String, String>) {
    if !texts.is_empty() {
        let _ = Aside::read(folder).add(texts);
    }
}

impl Drafts {
    /// Puts what the core never had beside what it has, in the boxes that `is_there` says are still somebody's. The
    /// prompts that waited come back in their box: whether they were sent is not known, and a person can see it.
    pub fn came(&mut self, left: Left, is_there: impl Fn(Shown) -> bool) {
        let Left { key, text, waited, draft, choice } = left;
        let worktree = draft.as_ref().map(|draft| draft.worktree);
        let value = Value { input: Input::default(), draft, choice: None, more: Default::default() };
        let record = Record { key, revision: 0, updated_at: Time(0), value: Some(value), private_mode: None };
        let Some(shown) = self.place(&record).filter(|shown| is_there(*shown)) else { return };
        let written = self.of(shown);
        let before = written.text.clone();
        for text in waited.into_iter().chain([text]) {
            if text.contains(&written.text) {
                written.text = text;
            } else if !written.text.contains(&text) {
                written.text = format!("{}\n{text}", written.text);
            }
        }
        if written.text != before {
            if written.base.is_none() && worktree.is_some() {
                (written.choice, written.worktree) = (written.choice.take().or(choice), worktree);
            }
            written.asked = true;
            written.typed(0.0);
        }
    }
}
