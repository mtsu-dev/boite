//! What a person looks at stays where it is on screen while the list grows or gets shorter over it: what is under the
//! pointer, else the first project in sight.

use egui::{Id, Rangef, Ui};
use std::{cmp::Ordering, fmt::Debug, hash::Hash};

/// Something that the list has, how far down it is, and its lines.
pub(super) struct Spot {
    pub id: Id,
    pub range: Rangef,
    pub lines: Vec<(Id, Rangef)>,
}

impl Spot {
    pub fn line(id: Id, range: Rangef) -> Self {
        Self { id, range, lines: Vec::new() }
    }
}

/// How the list is drawn: where it begins, what of it is in sight, and where the pointer is when it is over it.
#[derive(Clone, Copy)]
pub(super) struct Sight {
    pub top: f32,
    pub range: Rangef,
    pub pointer: Option<f32>,
    /// Everything keeps its place, as a menu of the list is open or the pointer is over it.
    pub held: bool,
    /// A person just folded or opened something: the list goes from there as it always did.
    pub folds: bool,
}

impl Default for Sight {
    fn default() -> Self {
        Self { top: 0.0, range: Rangef::NOTHING, pointer: None, held: false, folds: false }
    }
}

/// What is looked at and how far down the list it was, with the line in it.
#[derive(Clone, Copy)]
struct Seen {
    id: Id,
    at: f32,
    line: Option<(Id, f32)>,
    /// The line under that one, or the end of the last one, for when the pointer is not over the list.
    next: Option<(Option<Id>, f32)>,
    /// How far it is from the pointer.
    far: f32,
    in_foot: bool,
}

/// Where the foot of the list begins, how far down the list.
#[derive(Clone, Copy, Default)]
struct Foot {
    /// Where it goes as long as nothing pushes it down, and where the end of the window has it.
    wants: Option<f32>,
    room: f32,
    /// What is over it ends here, and there it is drawn.
    above: f32,
    at: f32,
    /// It is being drawn.
    on: bool,
}

#[derive(Default)]
pub(super) struct Anchor {
    sight: Sight,
    was: Option<Seen>,
    now: Option<Seen>,
    /// How far it went since the last frame.
    by: f32,
    /// How far down the list was left for what came over it while it was at its top.
    rose: Option<f32>,
    /// The empty room over the list, for what went from its top.
    over: f32,
    foot: Foot,
}

/// Which of two ways is the shorter one.
fn least(one: &f32, other: &f32) -> Ordering {
    one.abs().total_cmp(&other.abs())
}

fn is_near(one: f32, other: f32) -> bool {
    (one - other).abs() < 0.1
}

impl Anchor {
    /// The empty room over the list in this frame. Once nothing is held any more there is none, and the list, which is so
    /// far down, goes with it.
    pub fn over(&mut self, held: bool, down: &mut Option<f32>, was: f32) -> f32 {
        if !held && self.over > 0.0 {
            *down = Some((down.unwrap_or(was) - self.over).max(0.0));
            self.over = 0.0;
        }
        self.over
    }

    /// The line that the pointer was on in the last frame.
    pub fn pointed(&self) -> Option<Id> {
        self.sight.pointer?;
        Some(self.now?.line?.0)
    }

    /// Before anything of the list has its place.
    pub fn begin(&mut self, sight: Sight) {
        (self.sight, self.was, self.by, self.foot.on) = (sight, self.now.take(), 0.0, false);
    }

    /// Where the foot of the list begins: at the end of the window, where it has this much over it, or under what is
    /// `above` it. As long as the list is held it keeps its place.
    pub fn foot(&mut self, (room, above): (f32, f32)) -> f32 {
        let Sight { held, folds, .. } = self.sight;
        let by = if folds { room - self.foot.room } else { 0.0 };
        let wants = self.foot.wants.filter(|_| held).map_or(room, |wants| wants + by);
        self.foot = Foot { wants: Some(wants), room, above, at: wants.max(above), on: true };
        self.foot.at
    }

    pub fn meets(&mut self, spot: &Spot) {
        let Sight { top, range, pointer, held, .. } = self.sight;
        if spot.range.span() <= 0.0 {
            return;
        }
        let own = spot.range.min - top;
        if let Some(was) = self.was.filter(|was| was.id == spot.id) {
            // A day is there twice while the rows keep their places: it is the one that is the nearest.
            let of = |(line, was): (Id, f32)| {
                let places = spot.lines.iter().filter(|(one, _)| *one == line).map(|(_, place)| place.min - top - was);
                places.min_by(least)
            };
            let next = was.next.filter(|_| !held).and_then(|(line, was)| match line {
                Some(line) => of((line, was)),
                None => Some(spot.range.max - top - was),
            });
            // One that goes to another place leaves the one under it where it was: the list does not go with it.
            let by = was.line.and_then(of).into_iter().chain(next).min_by(least);
            self.by = by.unwrap_or(own - was.at);
        }
        if spot.range.max < range.min || spot.range.min > range.max {
            return;
        }
        let is_first = |place: Rangef| range.contains(place.min);
        let (far, line) = match pointer {
            Some(at) => {
                let line = spot.lines.iter().find(|(_, place)| place.contains(at));
                ((spot.range.min - at).max(at - spot.range.max).max(0.0), line)
            }
            // Where all of it is in sight, what comes in it comes under its head.
            None if is_first(spot.range) => (0.0, None),
            None => match spot.lines.iter().find(|(_, place)| is_first(*place)) {
                Some(line) => (0.0, Some(line)),
                None => return,
            },
        };
        if self.now.is_none_or(|now| far < now.far) {
            let line = line.map(|(line, place)| (*line, place.min - top));
            let under = |(line, _): (Id, f32)| {
                let place = spot.lines.iter().position(|(one, _)| *one == line)?;
                let next = spot.lines.get(place + 1).map(|(id, place)| (Some(*id), place.min - top));
                Some(next.unwrap_or((None, spot.range.max - top)))
            };
            let next = line.and_then(under);
            self.now = Some(Seen { id: spot.id, at: own, line, next, far, in_foot: self.foot.on });
        }
    }

    /// Draws something that has no lines of its own.
    pub fn around(&mut self, ui: &mut Ui, id: impl Hash + Debug, draw: impl FnOnce(&mut Ui)) {
        let top = ui.cursor().top();
        draw(ui);
        self.meets(&Spot::line(Id::unique(("around", id)), Rangef::new(top, ui.cursor().top())));
    }

    /// The foot of the list is drawn.
    pub fn ends(&mut self) {
        self.foot.on = false;
    }

    /// Once everything has its place: how far down the list has to be for what is looked at to be where it was. It was
    /// drawn that far down, is so far down now, and can be `most`. A list that took another order moves by itself.
    pub fn strays(&mut self, (drawn, after, most): (f32, f32, f32), turns: bool) -> Option<f32> {
        let Sight { held, pointer, folds, .. } = self.sight;
        // A list that got shorter ends sooner: nobody moved it back.
        let is_cut = !held && after < drawn && is_near(after, most.max(0.0));
        let down = if is_cut { drawn } else { after - self.over };
        let rose = self.rose.take().filter(|rose| is_near(*rose, down));
        if rose.is_some() && !held {
            return Some(0.0);
        }
        // At its top the list shows what comes there, unless the pointer is at something in it.
        let is_at_top = down <= 0.0;
        if is_near(self.by, 0.0) || turns || folds || is_at_top && pointer.is_none() {
            self.rose = rose;
            return None;
        }
        let mut to = down + self.by;
        if !held {
            to = to.clamp(0.0, most.max(0.0));
        } else if self.was.is_some_and(|was| was.in_foot) {
            // The foot makes room for it, as far as there is some.
            let wants = self.foot.at - self.by;
            let at = wants.max(self.foot.above);
            to = down + at - wants;
            if let Some(now) = self.now.as_mut().filter(|now| now.in_foot) {
                let by = at - self.foot.at;
                now.at += by;
                now.line = now.line.map(|(line, was)| (line, was + by));
                now.next = now.next.map(|(line, was)| (line, was + by));
            }
            self.foot.wants = Some(wants);
        } else {
            self.foot.wants = self.foot.wants.map(|wants| wants + self.by);
        }
        self.over = (-to).max(0.0);
        self.rose = Some(to).filter(|to| !is_near(*to, 0.0) && (is_at_top || rose.is_some()));
        Some(to.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list of which 300 are in sight, and how far down it is.
    #[derive(Default)]
    struct List {
        anchor: Anchor,
        down: f32,
        folds: bool,
    }

    /// What it has, by a number, and how tall each is. The last 20 of one are a line of it.
    type Cards<'a> = &'a [(u8, f32)];

    impl List {
        /// Draws these, over those of its foot. Says where each begins once nothing moves any more.
        fn draw(&mut self, over: Cards, foot: Cards, pointer: Option<f32>) -> Vec<(u8, f32)> {
            for _ in 0..4 {
                let (held, mut down) = (pointer.is_some(), None);
                let room = self.anchor.over(held, &mut down, self.down);
                self.down = down.unwrap_or(self.down);
                let top = room - self.down;
                self.anchor.begin(Sight { top, range: Rangef::new(0.0, 300.0), pointer, held, folds: self.folds });
                let (mut at, mut places) = (top, Vec::new());
                self.put(over, &mut at, &mut places);
                let tall: f32 = foot.iter().map(|(_, tall)| tall).sum();
                at = top + self.anchor.foot((300.0 - tall, at - top));
                self.put(foot, &mut at, &mut places);
                self.anchor.ends();
                let at = if held { at.max(300.0) } else { at };
                let most = at + self.down - 300.0;
                let after = self.down.min(most.max(0.0));
                let Some(to) = self.anchor.strays((-top, after, most), false) else {
                    self.down = after;
                    return places;
                };
                self.down = to;
            }
            panic!("it never comes to rest")
        }

        fn put(&mut self, cards: Cards, at: &mut f32, places: &mut Vec<(u8, f32)>) {
            for (nth, tall) in cards {
                let range = Rangef::new(*at, *at + tall);
                let line = (Id::unique((nth, "line")), Rangef::new(range.max - 20.0, range.max));
                self.anchor.meets(&Spot { id: Id::unique(nth), range, lines: vec![line] });
                places.push((*nth, *at));
                *at = range.max;
            }
        }
    }

    /// These over the ten of a long list.
    fn long(first: Cards) -> Vec<(u8, f32)> {
        first.iter().copied().chain((0..10).map(|nth| (nth, 100.0))).collect()
    }

    fn place(places: &[(u8, f32)], nth: u8) -> f32 {
        places.iter().find(|(own, _)| *own == nth).expect("it is there").1
    }

    #[test]
    fn what_is_in_sight_stays_there_as_the_list_grows_over_it() {
        let mut list = List { down: 250.0, ..List::default() };
        assert_eq!(place(&list.draw(&long(&[]), &[], None), 3), 50.0);
        assert_eq!(place(&list.draw(&long(&[(90, 30.0)]), &[], None), 3), 50.0);
        assert_eq!(place(&list.draw(&long(&[(90, 80.0)]), &[], None), 3), 50.0);
        assert_eq!(place(&list.draw(&long(&[]), &[], None), 3), 50.0);
        // At its top it shows what comes there.
        list.down = 0.0;
        list.draw(&long(&[]), &[], None);
        assert_eq!(place(&list.draw(&long(&[(90, 30.0)]), &[], None), 90), 0.0);
    }

    #[test]
    fn a_list_that_ends_sooner_is_moved_once() {
        let mut list = List { down: 730.0, ..List::default() };
        assert_eq!(place(&list.draw(&long(&[(90, 30.0)]), &[], None), 7), 0.0);
        assert_eq!(place(&list.draw(&long(&[]), &[], None), 7), 0.0);
        // Under the pointer it does not end sooner, until that is away.
        assert_eq!(place(&list.draw(&long(&[]), &[], Some(50.0)), 7), 0.0);
        assert_eq!(place(&list.draw(&long(&[])[..9], &[], Some(50.0)), 7), 0.0);
        list.draw(&long(&[])[..9], &[], None);
        assert_eq!(place(&list.draw(&long(&[])[..9], &[], None), 7), 100.0);
    }

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let (mut list, at) = (List::default(), Some(250.0));
        assert_eq!(place(&list.draw(&long(&[]), &[], at), 2), 200.0);
        assert_eq!(place(&list.draw(&long(&[(90, 30.0)]), &[], at), 2), 200.0);
        assert_eq!(place(&list.draw(&long(&[(90, 50.0)]), &[], at), 2), 200.0);
        // Its top was in sight, and is again once the pointer is away.
        assert_eq!(place(&list.draw(&long(&[(90, 50.0)]), &[], None), 90), 0.0);
        // One that a person scrolled meanwhile is left where they went.
        list.draw(&long(&[(90, 50.0)]), &[], at);
        list.draw(&long(&[(90, 80.0)]), &[], at);
        list.down = 200.0;
        assert_eq!(place(&list.draw(&long(&[(90, 80.0)]), &[], at), 3), 180.0);
        assert_eq!(place(&list.draw(&long(&[(90, 80.0)]), &[], None), 3), 180.0);
    }

    #[test]
    fn a_line_of_what_is_under_the_pointer_stays_there() {
        let (mut list, at) = (List::default(), Some(90.0));
        list.draw(&[(1, 100.0), (2, 50.0)], &[], at);
        // It grows over the line that the pointer is on.
        assert_eq!(list.draw(&[(1, 130.0), (2, 50.0)], &[], at), [(1, -30.0), (2, 100.0)]);
        // A person who opened it sees it from its top.
        list.folds = true;
        assert_eq!(list.draw(&[(1, 160.0), (2, 50.0)], &[], at), [(1, -30.0), (2, 130.0)]);
    }

    /// Draws one card with these lines, 20 tall each, in a list that is 200 down: the one at 10 is the first in sight.
    /// Says how far the list goes for it.
    fn goes(anchor: &mut Anchor, lines: &[u8], pointer: Option<f32>) -> f32 {
        let (top, held) = (-200.0, pointer.is_some());
        anchor.begin(Sight { top, range: Rangef::new(0.0, 300.0), pointer, held, folds: false });
        let mut at = top;
        let mut place = |nth: &u8| {
            at += 20.0;
            (Id::unique((nth, "line")), Rangef::new(at - 20.0, at))
        };
        let lines: Vec<_> = lines.iter().map(&mut place).collect();
        anchor.meets(&Spot { id: Id::unique("card"), range: Rangef::new(top, at), lines });
        anchor.strays((200.0, 200.0, 1000.0), false).map_or(0.0, |to| to - 200.0)
    }

    #[test]
    fn a_day_that_is_there_twice_is_the_one_that_was_there() {
        // It is there at 0, 8, 16 and 24, and the pointer is on the third one.
        let mut lines: Vec<u8> = (0..30).map(|nth| if nth % 8 == 0 { 90 } else { nth }).collect();
        let (mut anchor, at) = (Anchor::default(), Some(130.0));
        goes(&mut anchor, &lines, at);
        assert_eq!(goes(&mut anchor, &lines, at), 0.0);
        lines.insert(3, 91);
        assert_eq!(goes(&mut anchor, &lines, at), 20.0);
    }

    #[test]
    fn a_list_does_not_go_with_a_line_that_takes_another_place() {
        let lines: Vec<u8> = (0..30).collect();
        let rises: Vec<u8> = [0, 1, 10].into_iter().chain(2..10).chain(11..30).collect();
        let without: Vec<u8> = (0..30).filter(|nth| *nth != 10).collect();
        for (now, by) in [(&rises, 0.0), (&without, -20.0)] {
            let mut anchor = Anchor::default();
            goes(&mut anchor, &lines, None);
            assert_eq!(goes(&mut anchor, now, None), by);
        }
    }

    #[test]
    fn what_goes_from_the_top_leaves_its_place_empty() {
        let (mut list, at) = (List::default(), Some(150.0));
        let all = |first: Cards| [first, &[(0, 100.0), (1, 100.0)]].concat();
        assert_eq!(place(&list.draw(&all(&[(90, 30.0)]), &[], at), 1), 130.0);
        assert_eq!(place(&list.draw(&all(&[]), &[], at), 1), 130.0);
        // Down in it a person sees the same list, and it has no such room once the pointer is away.
        assert_eq!(place(&list.draw(&all(&[(91, 10.0)]), &[], at), 1), 130.0);
        assert_eq!(place(&list.draw(&all(&[(91, 10.0)]), &[], None), 91), 0.0);
        let mut list = List::default();
        assert_eq!(place(&list.draw(&long(&[(90, 30.0)]), &[], at), 1), 130.0);
        assert_eq!(place(&list.draw(&long(&[]), &[], at), 1), 130.0);
        list.down = 50.0;
        assert_eq!(place(&list.draw(&long(&[]), &[], at), 1), 80.0);
        assert_eq!(place(&list.draw(&long(&[]), &[], None), 1), 80.0);
    }

    #[test]
    fn the_foot_of_a_short_list_stays_where_it_is() {
        let (over, foot) = ([(0, 50.0), (1, 50.0)], [(5, 40.0), (6, 40.0)]);
        let mut list = List::default();
        assert_eq!(list.draw(&over, &foot, Some(70.0)), [(0, 0.0), (1, 50.0), (5, 220.0), (6, 260.0)]);
        let grown = [&[(90, 30.0)], &over[..]].concat();
        assert_eq!(list.draw(&grown, &foot, Some(70.0)), [(90, -30.0), (0, 0.0), (1, 50.0), (5, 220.0), (6, 260.0)]);
        assert_eq!(list.draw(&grown, &foot, None), [(90, 0.0), (0, 30.0), (1, 80.0), (5, 220.0), (6, 260.0)]);
        // The pointer is on one of the foot, which grows over it, then under it, and gets shorter.
        let at = Some(230.0);
        assert_eq!(list.draw(&over, &foot, at)[2..], [(5, 220.0), (6, 260.0)]);
        let grown = [&[(7, 30.0)], &foot[..]].concat();
        assert_eq!(list.draw(&over, &grown, at), [(0, 0.0), (1, 50.0), (7, 190.0), (5, 220.0), (6, 260.0)]);
        let grown = [(5, 40.0), (8, 30.0), (6, 40.0)];
        assert_eq!(list.draw(&over, &grown, at), [(0, 0.0), (1, 50.0), (5, 220.0), (8, 260.0), (6, 290.0)]);
        assert_eq!(list.draw(&over, &foot[..1], at), [(0, 0.0), (1, 50.0), (5, 220.0)]);
        // There is no more room over it: the list goes up.
        let grown = [(7, 200.0), (5, 40.0)];
        assert_eq!(list.draw(&over, &grown, at), [(0, -80.0), (1, -30.0), (7, 20.0), (5, 220.0)]);
        assert_eq!(list.draw(&over, &grown, None), [(0, 0.0), (1, 50.0), (7, 100.0), (5, 300.0)]);
    }

    #[test]
    fn a_foot_that_a_person_opens_goes_up_for_it() {
        let (mut list, over) = (List::default(), [(0, 50.0)]);
        list.draw(&over, &[(5, 40.0)], Some(270.0));
        list.folds = true;
        assert_eq!(list.draw(&over, &[(5, 40.0), (6, 100.0)], Some(270.0)), [(0, 0.0), (5, 160.0), (6, 200.0)]);
    }
}
