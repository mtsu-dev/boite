//! Whether all that goes with a prompt fits in it: the core takes so much with one, and an agent is given its pictures
//! whole.

use super::written::Written;
use crate::files::{File, light::Held};
use api::{attachments::LARGEST_TURN, messages::Attachment};
use std::{mem, sync::Arc};

/// What is to be done before all that was read is with the core.
#[derive(Debug)]
pub enum Next {
    /// The rest is on its way.
    Wait,
    /// These are with the core, and nobody here knows what they weigh.
    Weigh(Vec<(u64, String)>),
    /// These are to be made lighter, for all of them to have so much room.
    Lighten(Vec<Held>, u64),
    /// These can go, with what each weighs.
    Give(Vec<(u64, Option<u64>, Arc<Attachment>)>),
}

impl Written {
    /// Whether it came from the core with pictures that may be too much for one prompt. Two never are.
    pub(super) fn is_unweighed(&self) -> bool {
        self.asked && self.pictures() > 2 && self.files.iter().any(File::is_unknown)
    }

    /// Whether [`Self::next`] has something to say. The core says what a file weighs once a box that it keeps names it.
    pub(super) fn is_waiting(&self) -> bool {
        !self.files.iter().any(File::works)
            && (self.joined || self.is_unweighed() || self.files.iter().any(File::is_ready))
            && (!self.files.iter().any(File::is_unknown) || self.is_kept() || self.private && !self.is_heard())
    }

    /// All that was read, as it is.
    pub fn gives(&mut self) -> Vec<(u64, Option<u64>, Arc<Attachment>)> {
        self.files.iter_mut().filter_map(File::gives).collect()
    }

    pub fn next(&mut self) -> Next {
        if !self.is_waiting() {
            return Next::Wait;
        }
        let unknown: Vec<_> = self.files.iter_mut().filter_map(File::weighs).collect();
        if !unknown.is_empty() {
            // Whether they fit is to be seen once that is known.
            self.joined = true;
            return Next::Weigh(unknown);
        }
        let total: u64 = self.files.iter().map(|file| file.weight(self.private)).sum();
        // All of them are made to fit at once.
        if total > LARGEST_TURN && self.files.iter().any(File::is_read_soon) {
            return Next::Wait;
        }
        self.joined = false;
        let numbers: Vec<_> = self.files.iter().map(|file| file.number).collect();
        // What could not be made to fit does not fit the next time either: then the core says so.
        if total > LARGEST_TURN && mem::replace(&mut self.tried, numbers.clone()) != numbers {
            let held: Vec<_> = self.files.iter_mut().filter_map(File::held).collect();
            if !held.is_empty() {
                let fixed = total - held.iter().map(|one| one.weight).sum::<u64>();
                return Next::Lighten(held, LARGEST_TURN.saturating_sub(fixed));
            }
        }
        Next::Give(self.gives())
    }
}
