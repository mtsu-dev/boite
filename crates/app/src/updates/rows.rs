//! The lines of the card, from one moment to the next: they leave one at a time, and one whose work is done says so before
//! it goes.

use super::{At, Part};
use crate::{app::Seat, facts::Mark, motion::SLIDE};

/// How long one that is done says it, and then takes to fold away.
const STAYS: f64 = 1.4;
const FOLDS: f64 = SLIDE as f64;
/// How long the card says that nothing is left.
const ENDS: f64 = 3.5;
/// After how long what a machine that went away was at is forgotten.
const FORGETS: f64 = 600.0;
/// After how long nobody waits for the answer of a core any more.
const ANSWERS: f64 = 20.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub seat: Seat,
    pub part: Part,
    /// Since when it is done.
    pub done: Option<f64>,
    /// Since when its machine says nothing of it.
    pub away: Option<f64>,
    /// Its machine looks for what is newer, and says nothing of it until then.
    pub looks: bool,
}

impl Row {
    /// How much of its height is left, as the last of it folds away.
    pub fn fold(&self, now: f64) -> f32 {
        let gone = self.done.map_or(0.0, |done| (now - done - STAYS) / FOLDS);
        1.0 - gone.clamp(0.0, 1.0) as f32
    }

    /// Whether something comes by the second: what waits for the person or for a conversation can do so for hours. A
    /// machine that restarts is away for that, and any other one may never come back.
    pub fn moves(&self) -> bool {
        let is_away = self.away.is_some() && self.part.at != At::Restarts;
        self.done.is_none() && !is_away && matches!(self.part.at, At::Comes(_) | At::Updating | At::Restarts)
    }
}

/// What is known of a part that its machine has nothing to bring for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    /// It is there, and as new as can be.
    There,
    /// It restarts, or its line is down: what it was at is not done for that.
    Away,
    /// Somebody looks whether there is a newer one: what was offered is until then.
    Looks,
    /// The look failed, for this reason: nobody knows any more whether there is.
    Unseen(Option<String>),
    /// What it was at failed, for this reason, and is not offered again.
    Dropped(Option<String>),
    /// What it was at came to nothing, or it is no machine of this window any more.
    Gone,
}

#[derive(Clone, Debug, Default)]
pub struct Rows {
    pub all: Vec<Row>,
    /// What was asked of each machine, since when.
    pub(super) asked: Vec<(Seat, Mark, f64)>,
    /// What was begun here is followed until the last of it is done.
    pub follows: bool,
    /// Something of it left before it was done.
    pub lost: bool,
    /// Since when nothing is left of it.
    pub(super) over: Option<f64>,
    /// The card said that this program follows another channel now.
    pub moved: bool,
}

impl Rows {
    /// Takes what there is to bring now, machine by machine.
    pub fn take(&mut self, mut plan: Vec<(Seat, Part)>, stands: impl Fn(Seat, &Part) -> Stands, now: f64) {
        let (follows, mut lost) = (self.follows, false);
        self.all.retain_mut(|row| {
            let next = plan.iter().position(|(seat, part)| *seat == row.seat && part.id == row.part.id);
            if let Some(next) = next {
                (row.part, row.done, row.away, row.looks) = (plan.remove(next).1, None, None, false);
                return true;
            }
            row.looks = false;
            match (row.done, stands(row.seat, &row.part)) {
                (Some(done), _) => now - done < STAYS + FOLDS,
                (None, Stands::Looks) => {
                    row.looks = true;
                    true
                }
                (None, Stands::Unseen(why)) if !row.part.at.goes_on() => {
                    (row.part.at, row.part.why, row.away) = (At::Unseen, why, None);
                    true
                }
                (None, Stands::There) if row.part.at.goes_on() => {
                    row.done = Some(now);
                    true
                }
                (None, Stands::Away) if row.part.at.goes_on() && now - *row.away.get_or_insert(now) < FORGETS => true,
                (None, Stands::Dropped(why)) if follows && (row.part.at.goes_on() || row.part.at == At::Dropped) => {
                    (row.part.at, row.part.why, row.away) = (At::Dropped, why, None);
                    true
                }
                // One that was only offered was put off, or skipped elsewhere.
                (None, stands) => {
                    lost |= stands != Stands::There && !matches!(row.part.at, At::Offered | At::Ready(_));
                    false
                }
            }
        });
        self.lost |= lost && follows;
        for (seat, part) in plan {
            let last = self.all.iter().rposition(|row| row.seat == seat);
            let row = Row { seat, part, done: None, away: None, looks: false };
            self.all.insert(last.map_or(self.all.len(), |last| last + 1), row);
        }
    }

    pub fn asks(&mut self, seat: Seat, mark: Mark, now: f64) {
        self.asked.push((seat, mark, now));
    }

    /// Whether a machine did not answer yet to what was asked of it. One that looks for what is newer answers after that.
    pub fn waits(&mut self, answered: impl Fn(Seat, Mark) -> bool, looks: impl Fn(Seat) -> bool, now: f64) -> bool {
        self.asked.retain_mut(|(seat, mark, since)| {
            *since = if looks(*seat) { now } else { *since };
            now - *since < ANSWERS && !answered(*seat, *mark)
        });
        !self.asked.is_empty()
    }

    /// Those that are not done.
    pub fn left(&self) -> impl Iterator<Item = &Part> + Clone {
        self.all.iter().filter(|row| row.done.is_none()).map(|row| &row.part)
    }

    /// The same of a machine.
    pub fn left_of(&self, seat: Seat) -> Vec<Part> {
        let own = self.all.iter().filter(|row| row.seat == seat && row.done.is_none());
        own.map(|row| row.part.clone()).collect()
    }

    /// Whether what says that nothing is left was there long enough.
    pub fn ends(&mut self, is_over: bool, now: f64) -> bool {
        self.over = is_over.then(|| self.over.unwrap_or(now));
        self.over.is_some_and(|over| now - over >= ENDS)
    }

    /// When the next of them changes by itself, in seconds: at once while one folds away.
    pub fn next(&self, now: f64) -> Option<f64> {
        let rows = self.all.iter().filter_map(|row| Some((row.done? + STAYS - now).max(0.0)));
        rows.chain(self.over.map(|over| (over + ENDS - now).max(0.0))).reduce(f64::min)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::HOME;

    fn part(id: &str, at: At) -> (Seat, Part) {
        let (from, to) = (Some("1.0".into()), "1.1".into());
        (HOME, Part { id: id.into(), name: id.into(), from, to, at, why: None })
    }

    fn there(_: Seat, _: &Part) -> Stands {
        Stands::There
    }

    fn seen(rows: &Rows) -> Vec<(&str, bool)> {
        rows.all.iter().map(|row| (&*row.part.id, row.done.is_some())).collect()
    }

    #[test]
    fn one_that_was_under_way_says_that_it_is_done_and_then_goes() {
        let mut rows = Rows::default();
        rows.take(vec![part("claude", At::Updating), part("codex", At::Offered)], there, 0.0);
        rows.take(vec![], there, 1.0);
        assert_eq!(seen(&rows), [("claude", true)], "what was only offered goes without a word");
        assert_eq!((rows.left().count(), rows.all[0].fold(1.0)), (0, 1.0));
        assert_eq!(rows.next(1.0), Some(STAYS));
        rows.take(vec![], there, 2.5);
        assert!((0.1..0.9).contains(&rows.all[0].fold(2.5)));
        assert_eq!(rows.next(2.5), Some(0.0));
        rows.take(vec![], there, 1.0 + STAYS + FOLDS);
        assert_eq!(seen(&rows), []);
    }

    #[test]
    fn what_is_offered_stays_while_somebody_looks_for_a_newer_one() {
        let mut rows = Rows::default();
        rows.take(vec![part("claude", At::Offered), part("codex", At::Failed)], there, 0.0);
        rows.take(vec![], |_, _| Stands::Looks, 1.0);
        assert_eq!(seen(&rows), [("claude", false), ("codex", false)]);
        assert!(rows.all.iter().all(|row| row.looks && !row.moves()));
        // It is as new as can be after all.
        rows.take(vec![part("claude", At::Offered)], there, 2.0);
        assert_eq!((seen(&rows), rows.all[0].looks), (vec![("claude", false)], false));
    }

    #[test]
    fn what_was_offered_stays_when_the_look_failed_and_no_button_brings_it() {
        let failed = |_, _: &Part| Stands::Unseen(Some("No network.".into()));
        let mut rows = Rows { follows: true, ..Rows::default() };
        rows.take(vec![part("server", At::Failed)], there, 0.0);
        rows.take(vec![], |_, _| Stands::Looks, 1.0);
        rows.take(vec![], failed, 2.0);
        rows.take(vec![], failed, 60.0);
        let row = &rows.all[0];
        assert_eq!((row.part.at, row.part.why.as_deref(), row.looks), (At::Unseen, Some("No network."), false));
        assert!(!row.part.at.begins() && !row.part.at.goes_on());
        rows.take(vec![part("server", At::Offered)], there, 61.0);
        assert_eq!((rows.all[0].part.at, &rows.all[0].part.why), (At::Offered, &None));
        rows.take(vec![], failed, 62.0);
        rows.take(vec![], there, 63.0);
        assert_eq!((seen(&rows), rows.lost), (vec![], false), "it is as new as can be");
    }

    #[test]
    fn a_machine_that_restarts_is_not_done_for_that() {
        let mut rows = Rows::default();
        rows.take(vec![part("server", At::Restarts), part("codex", At::Offered)], there, 0.0);
        rows.take(vec![], |_, _| Stands::Away, 1.0);
        assert_eq!(seen(&rows), [("server", false)]);
        assert!(rows.all[0].moves());
        rows.take(vec![], there, 2.0);
        assert_eq!(seen(&rows), [("server", true)]);
        let mut rows = Rows::default();
        rows.take(vec![part("server", At::Restarts)], there, 0.0);
        rows.take(vec![], |_, _| Stands::Gone, 1.0);
        assert_eq!(seen(&rows), [], "it left the group");
        // One that is cut off in the middle does not move for ever.
        rows.take(vec![part("claude", At::Updating)], there, 0.0);
        rows.take(vec![], |_, _| Stands::Away, 1.0);
        assert!(!rows.all[0].moves());
        rows.take(vec![part("claude", At::Updating)], there, 2.0);
        assert!(rows.all[0].moves());
        rows.take(vec![], |_, _| Stands::Away, 3.0);
        rows.take(vec![], |_, _| Stands::Away, 3.0 + FORGETS);
        assert_eq!(seen(&rows), []);
    }

    #[test]
    fn one_that_fails_keeps_its_place_and_a_new_one_comes_last() {
        let mut rows = Rows::default();
        rows.take(vec![part("claude", At::Updating), part("codex", At::Updating)], there, 0.0);
        rows.take(vec![part("pi", At::Offered), part("codex", At::Updating), part("claude", At::Failed)], there, 1.0);
        assert_eq!(seen(&rows), [("claude", false), ("codex", false), ("pi", false)]);
        assert_eq!(rows.all[0].part.at, At::Failed);
    }

    #[test]
    fn one_that_the_core_went_back_from_is_not_done() {
        let dropped = |_, _: &Part| Stands::Dropped(Some("It does not start.".into()));
        let mut rows = Rows { follows: true, ..Rows::default() };
        rows.take(vec![part("claude", At::Updating)], there, 0.0);
        rows.take(vec![], dropped, 1.0);
        rows.take(vec![], dropped, 60.0);
        assert_eq!(seen(&rows), [("claude", false)]);
        assert_eq!((rows.all[0].part.at, rows.all[0].part.why.as_deref()), (At::Dropped, Some("It does not start.")));
        rows.follows = false;
        rows.take(vec![], dropped, 61.0);
        assert_eq!(seen(&rows), [], "it was read");
        assert!(!rows.lost);
    }

    #[test]
    fn what_leaves_before_it_is_done_is_not_forgotten() {
        for (at, stands, lost) in [
            (At::Waits, Stands::Gone, true),
            (At::Failed, Stands::Away, true),
            (At::Offered, Stands::Away, false),
            (At::Updating, Stands::There, false),
        ] {
            let mut rows = Rows { follows: true, ..Rows::default() };
            rows.take(vec![part("claude", at)], there, 0.0);
            rows.take(vec![], |_, _| stands.clone(), 1.0);
            assert_eq!(rows.lost, lost, "{at:?} {stands:?}");
        }
    }

    #[test]
    fn it_says_for_a_moment_that_nothing_is_left() {
        let mut rows = Rows::default();
        assert!(!rows.ends(true, 1.0) && !rows.ends(true, 1.0 + ENDS - 0.1));
        assert!(rows.ends(true, 1.0 + ENDS));
        assert!(!rows.ends(false, 9.0) && !rows.ends(true, 10.0), "it begins again");
    }

    #[test]
    fn nobody_waits_for_ever_for_an_answer() {
        let (mut rows, mark) = (Rows::default(), Mark::next());
        rows.asks(HOME, mark, 0.0);
        assert!(rows.waits(|_, _| false, |_| false, 1.0));
        assert!(!rows.clone().waits(|_, of| of == mark, |_| true, 1.0));
        assert!(!rows.clone().waits(|_, _| false, |_| false, ANSWERS));
        // One that looks for what is newer answers after that.
        assert!(rows.waits(|_, _| false, |_| true, 3.0 * ANSWERS));
        assert!(rows.waits(|_, _| false, |_| false, 3.5 * ANSWERS));
        assert!(!rows.waits(|_, _| false, |_| false, 4.0 * ANSWERS));
    }
}
