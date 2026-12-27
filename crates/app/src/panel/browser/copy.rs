//! The text that is selected in the page, on its way to the clipboard of the person.

use super::{Asks, Browser};
use api::browser::{Gesture, Selection, SelectionParams};

/// What the core has not done yet of what was asked in the page, and the copy that waits for it, cut or not.
#[derive(Default)]
pub struct Copies {
    left: usize,
    waits: Option<bool>,
}

impl Copies {
    pub fn begins(&mut self) {
        self.left += 1;
    }
}

impl Browser {
    /// Copies what is selected once all that was done before reached the page: a cut would take out more than was copied.
    pub(super) fn copy(&mut self, cut: bool, asks: &Asks) {
        if self.copies.left > 0 {
            self.copies.waits = Some(cut);
            return;
        }
        let Some(frame_id) = self.frame.as_ref().map(|page| page.id.clone()) else { return };
        let params = SelectionParams { thread_id: asks.thread, frame_id };
        asks.ask::<Self, Selection>(params, move |pane, answer, asks| match answer {
            Ok(answer) if answer.text.is_empty() => {}
            Ok(answer) => {
                // What was not copied is nowhere else.
                if cut && !answer.truncated {
                    pane.input(Gesture::Press { keys: vec!["Backspace".into()] }, asks);
                }
                pane.copied = Some((answer.text, answer.truncated));
            }
            Err(problem) => pane.failed = Some((problem, true)),
        });
    }

    /// Something that was done reached the page.
    pub(super) fn reached(&mut self, asks: &Asks) {
        self.copies.left = self.copies.left.saturating_sub(1);
        if self.copies.left == 0
            && let Some(cut) = self.copies.waits.take()
        {
            self.copy(cut, asks);
        }
    }
}
