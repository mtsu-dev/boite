//! What a mochi had beside its profile in the Boite before this one: what its person answered it, what it has yet to be
//! told, and what its nights, its routines apart and a merge left.

pub use super::{
    apart::Past,
    decisions::Answers,
    desk::{Follow, leave, take_over as follow, told as told_of},
    merge::Kept as Merged,
    quiet::Spotted,
    session::Last,
    tidy::Nights,
};

use super::{Mochi, state, told};
use crate::{
    error::Result,
    store::{Document, Tx},
};
use api::RoutineId;

pub struct Habits {
    pub past: Vec<(RoutineId, Past)>,
    pub nights: Option<Nights>,
    /// What it was made of, while that can be undone.
    pub merged: Option<Merged>,
    pub answers: Option<Answers>,
    pub session: Option<Last>,
    /// When it last sent a find.
    pub spotted: Option<Spotted>,
    /// How many of its turns its person has yet to read.
    pub unread: u32,
    /// What it hears once of the instructions that no longer reach it.
    pub left_out: Option<String>,
}

impl Habits {
    pub fn take_over(self, tx: &mut Tx, mochi: &Mochi) -> Result<()> {
        let (id, thread) = (mochi.profile.id, mochi.thread());
        self.past.into_iter().try_for_each(|(routine, past)| past.put(tx, routine))?;
        self.nights.map_or(Ok(()), |nights| nights.put(tx, id))?;
        self.merged.map_or(Ok(()), |merged| merged.put(tx, id))?;
        self.answers.map_or(Ok(()), |answers| answers.take_over(tx, thread))?;
        self.session.map_or(Ok(()), |session| session.take_over(tx, thread))?;
        self.left_out.map_or(Ok(()), |left_out| told::once(tx, thread, left_out))?;
        self.spotted.map_or(Ok(()), |spotted| spotted.put(tx, thread))?;
        state::take_over(tx, thread, self.unread)
    }

    /// The same of a mochi that is here already, for whoever went back to that Boite. Unless its conversation comes
    /// `is_whole` from there, what was said here was read in no night of there.
    pub fn again(self, tx: &mut Tx, mochi: &Mochi, is_whole: bool) -> Result<()> {
        self.spotted.map_or(Ok(()), |spotted| spotted.again(tx, mochi.thread()))?;
        let nights = self.nights.filter(|_| is_whole);
        nights.map_or(Ok(()), |nights| nights.again(tx, mochi.profile.id))
    }
}
