//! The wave: what an agent did, drawn as a voice message is. One law for every drawing of work.
//!
//! What a step did is the shape of its marks: a dot thinks, a bar reads, a bar in the accent writes, a bar cut in two is a
//! command. How long it took is how many there are, how many lines it read or changed is how high they stand. Nothing else
//! decides. A turn too long for its place has several marks in one, and keeps the shares of each kind.

use crate::theme::Theme;
use egui::{Color32, Painter, Rect, Stroke, emath::GuiRounding, lerp, pos2, vec2};
use std::collections::BTreeMap;

/// How big a wave is drawn, in points.
#[derive(Clone, Copy, Debug)]
pub struct Scale {
    pub height: f32,
    pub bar: f32,
    pub gap: f32,
}

/// A turn, and the few marks that stand for one.
pub const TURN: Scale = Scale { height: 28.0, bar: 3.0, gap: 2.0 };
pub const SIGN: Scale = Scale { height: 14.0, bar: 2.0, gap: 2.0 };
/// How many marks are in a sign.
pub const FEW: usize = 6;

/// So many lines are as high as it gets.
const FULL: f32 = 1000.0;
/// Across the ring of a wait, which takes the place of two marks.
const RING: f32 = 7.0;
/// How much more than its share the kind drawn last may take, so that a long turn is phrases and not a flicker.
const HOLD: f32 = 1.5;
/// Older marks of a turn at work share a place below this pitch.
const TIGHT: f32 = 2.6;

impl Scale {
    /// From one mark to the next.
    pub const fn pitch(self) -> f32 {
        self.bar + self.gap
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Think,
    Read,
    Edit,
    Run,
    /// For the person.
    Wait,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// It goes on.
    Open,
    Done,
    Failed,
    /// It failed, and what came later did not.
    Repaired,
}

/// One thing an agent did, in seconds since its turn began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub kind: Kind,
    pub start: f32,
    pub seconds: f32,
    /// Read or changed so far.
    pub lines: f32,
    pub end: End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Think,
    Read,
    Edit,
    Run,
    /// The last mark of a command that failed.
    Repaired,
    Broken,
    /// Where the person was asked, and how long the answer took.
    Waiting,
    Answered,
    Thread,
}

/// One mark, alone or in the place of several.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    shape: Shape,
    /// Which step it is of.
    pub step: usize,
    lines: f32,
    seconds: f32,
}

/// A mark where it is drawn, from the left and around the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub mark: Mark,
    pub x: f32,
    pub width: f32,
    height: f32,
    /// The first and the last of the marks it stands for.
    from: usize,
    to: usize,
}

impl Shape {
    const fn kind(self) -> Kind {
        match self {
            Self::Think => Kind::Think,
            Self::Read => Kind::Read,
            Self::Edit => Kind::Edit,
            Self::Run | Self::Repaired | Self::Broken => Kind::Run,
            Self::Waiting | Self::Answered | Self::Thread => Kind::Wait,
        }
    }
}

/// How many marks a step has after some seconds: 2 after 2 s, 9 after a minute, 23 after two hours.
fn count(seconds: f32) -> usize {
    1 + (2.0 * (1.0 + seconds / 4.0).log2()).round() as usize
}

/// The second at which a mark appears: the same law, read backwards.
fn born(nth: usize) -> f32 {
    if nth == 0 { 0.0 } else { 4.0 * (((nth as f32 - 0.5) / 2.0).exp2() - 1.0) }
}

/// The widest a turn may be: sixteen times longer is twice as wide, and two hours are 520 points.
pub fn reach(seconds: f32) -> f32 {
    520.0 * (seconds.max(1.0) / 7200.0).powf(0.25)
}

impl Step {
    fn marks(self, index: usize) -> impl Iterator<Item = Mark> {
        let count = if self.kind == Kind::Wait && self.end == End::Open { 1 } else { count(self.seconds) };
        (0..count).map(move |nth| {
            let to = if nth + 1 == count { self.seconds } else { born(nth + 1) };
            // An edit climbs as it is written.
            let written = if self.kind == Kind::Edit && self.seconds > 0.0 { to / self.seconds } else { 1.0 };
            self.mark(index, born(nth), to, self.lines * written)
        })
    }

    /// What stands for it between two of its seconds.
    fn mark(self, step: usize, from: f32, to: f32, lines: f32) -> Mark {
        let last = to >= self.seconds;
        let shape = match (self.kind, self.end) {
            (Kind::Think, _) => Shape::Think,
            (Kind::Read, _) => Shape::Read,
            (Kind::Edit, _) => Shape::Edit,
            (Kind::Run, End::Failed) if last => Shape::Broken,
            (Kind::Run, End::Repaired) if last => Shape::Repaired,
            (Kind::Run, _) => Shape::Run,
            (Kind::Wait, _) if from > 0.0 => Shape::Thread,
            (Kind::Wait, End::Open) => Shape::Waiting,
            (Kind::Wait, _) => Shape::Answered,
        };
        Mark { shape, step, lines, seconds: to - from }
    }
}

/// Every mark of some steps.
pub fn marks(steps: &[Step]) -> Vec<Mark> {
    steps.iter().enumerate().flat_map(|(index, step)| step.marks(index)).collect()
}

/// What each kind is owed along a wave that has less room than marks: a place goes to the one most owed one.
#[derive(Default)]
struct Shares {
    due: [f32; 5],
    last: Option<Kind>,
}

impl Shares {
    /// One mark in the place of some. A wait always shows, and so does a failure that nothing repaired.
    fn merge(&mut self, marks: &[Mark], weight: fn(&Mark) -> f32) -> Mark {
        if let Some(wait) = marks.iter().find(|mark| mark.shape.kind() == Kind::Wait) {
            return *wait;
        }
        let all: f32 = marks.iter().map(weight).sum();
        for mark in marks {
            self.due[mark.shape.kind() as usize] += weight(mark) / all;
        }
        let owed = |kind: Kind| self.due[kind as usize] + if self.last == Some(kind) { HOLD } else { 0.0 };
        let kinds = marks.iter().map(|mark| mark.shape.kind());
        let kind = kinds.max_by(|a, b| owed(*a).total_cmp(&owed(*b))).unwrap_or(Kind::Think);
        let broken = marks.iter().find(|mark| mark.shape == Shape::Broken);
        self.due[broken.map_or(kind, |_| Kind::Run) as usize] -= 1.0;
        if let Some(broken) = broken {
            return *broken;
        }
        self.last = Some(kind);

        let same: Vec<_> = marks.iter().filter(|mark| mark.shape.kind() == kind).copied().collect();
        let longest = same.iter().max_by(|a, b| a.seconds.total_cmp(&b.seconds)).unwrap_or(&marks[0]);
        // The last mark of a step has all of its lines.
        let steps = same.chunk_by(|a, b| a.step == b.step).filter_map(<[_]>::last);
        let failed = same.iter().any(|mark| mark.step == longest.step && mark.shape == Shape::Repaired);
        Mark {
            shape: if failed { Shape::Repaired } else { longest.shape },
            lines: steps.map(|mark| mark.lines).sum(),
            seconds: same.iter().map(|mark| mark.seconds).sum(),
            step: longest.step,
        }
    }
}

impl Mark {
    /// Where nothing is beside it.
    fn bar(self, x: f32, from: usize, to: usize, scale: Scale) -> Bar {
        let low = scale.bar.max(scale.height / 7.0);
        let (x, width, height) = match self.shape {
            Shape::Think => (x, scale.bar, scale.bar),
            Shape::Thread => (x - scale.gap, scale.pitch(), 1.0),
            Shape::Waiting | Shape::Answered => (x, RING, RING),
            Shape::Run | Shape::Repaired | Shape::Broken => (x, scale.bar, scale.height * 0.64),
            Shape::Read | Shape::Edit => {
                let share = (self.lines.max(1.0).log10() / FULL.log10()).min(1.0);
                (x, scale.bar, lerp(low..=scale.height, share))
            }
        };
        Bar { mark: self, x, width, height, from, to }
    }
}

/// One after the other, with more room where what the agent does changes: a long turn reads as phrases.
fn lay(marks: impl IntoIterator<Item = (Mark, usize, usize)>, scale: Scale) -> Vec<Bar> {
    let (mut x, mut last) = (0.0, None);
    let place = |(mark, from, to): (Mark, usize, usize)| {
        let kind = mark.shape.kind();
        x += if last.replace(kind).is_some_and(|last| last != kind) { scale.gap } else { 0.0 };
        let bar = mark.bar(x, from, to, scale);
        x += scale.pitch() * if bar.width == RING { 2.0 } else { 1.0 };
        bar
    };
    marks.into_iter().map(place).collect()
}

/// The marks in about so many places, as many in each. A wait has its own place, and its thread goes.
fn share(marks: &[Mark], places: usize) -> Vec<(Mark, usize, usize)> {
    if places >= marks.len() {
        return marks.iter().enumerate().map(|(at, mark)| (*mark, at, at)).collect();
    }
    let waits = |mark: &Mark| mark.shape.kind() == Kind::Wait;
    let work = marks.iter().filter(|mark| !waits(mark)).count();
    let (mut shares, mut shared, mut start) = (Shares::default(), vec![], 0);
    for run in marks.chunk_by(|a, b| if waits(a) || waits(b) { a.step == b.step } else { true }) {
        let parts = if waits(&run[0]) { 1 } else { (run.len() * places).div_ceil(work) };
        for part in 0..parts {
            let (from, to) = (part * run.len() / parts, (part + 1) * run.len() / parts);
            shared.push((shares.merge(&run[from..to], |_| 1.0), start + from, start + to - 1));
        }
        start += run.len();
    }
    shared
}

pub fn width(bars: &[Bar]) -> f32 {
    bars.last().map_or(0.0, |bar| bar.x + bar.width)
}

/// A turn that is over, in the width there is.
pub fn settled(marks: &[Mark], most: f32, scale: Scale) -> Vec<Bar> {
    let mut places = marks.len();
    loop {
        let bars = lay(share(marks, places), scale);
        let over = width(&bars) - most;
        if over <= 0.0 || places <= FEW {
            return bars;
        }
        places = places.saturating_sub((over / scale.pitch() / 2.0).ceil() as usize).max(FEW);
    }
}

/// A turn at work. The newest marks keep their pitch and the older ones tighten: a wave of any length has the same width, and
/// nothing jumps as it grows. The last mark comes up as `grown` goes from 0 to 1.
pub fn live(marks: &[Mark], grown: f32, most: f32, scale: Scale) -> Vec<Bar> {
    let mut bars = lay(share(marks, marks.len()), scale);
    let before = width(&bars[..bars.len().saturating_sub(1)]);
    let Some(last) = bars.last_mut() else {
        return bars;
    };
    last.height = (last.height * grown).max(scale.gap);
    // It pushes the others by what it has of its own place.
    let all = lerp(before..=last.x + last.width, grown);
    if all <= most {
        return bars;
    }
    let free = (all * 0.55).min(most * 0.62);
    let squeezed = |age: f32, tight: f32| {
        if age <= free { age } else { free + tight * (1.0 - ((free - age) / tight).exp()) }
    };
    // As tight as leaves the first mark on the left edge.
    let (mut low, mut high) = (0.1_f32, 1e6_f32);
    for _ in 0..40 {
        let tight = (low * high).sqrt();
        *(if squeezed(all, tight) > most { &mut high } else { &mut low }) = tight;
    }
    let place = |x: f32| most - squeezed(all - x, low);
    let mut tightened = vec![];
    let mut to = bars.len();
    while to > 0 {
        let right = bars.get(to).map_or(most + scale.gap, |next| place(next.x));
        // Always the same 2, 4 or 8 marks together, so that what they show stays as the wave grows.
        let (mut size, mut from) = (1, to - 1);
        while size < 64 && from > 0 && right - place(bars[from].x) < TIGHT {
            size *= 2;
            from = (to - 1) / size * size;
        }
        let left = place(bars[from].x);
        let bar = Shares::default().merge(&marks[from..to], |_| 1.0).bar(left, from, to - 1, scale);
        let height = if to == bars.len() { bars[to - 1].height } else { bar.height };
        let width = bar.width.min((right - left) * scale.bar / scale.pitch()).max(1.0);
        tightened.push(Bar { width, height, ..bar });
        to = from;
    }
    tightened.reverse();
    tightened
}

/// On the way from one drawing of the same marks to another: what was one comes apart, and neighbours slide into one.
pub fn between(from: &[Bar], to: &[Bar], way: f32) -> Vec<Bar> {
    let meet = |a: &Bar, b: &Bar| a.from <= b.to && b.from <= a.to;
    let on_the_way = |a: &Bar, b: &Bar| Bar {
        x: lerp(a.x..=b.x, way),
        width: lerp(a.width..=b.width, way),
        height: lerp(a.height..=b.height, way),
        ..if way < 0.5 { *a } else { *b }
    };
    from.iter().flat_map(|a| to.iter().filter(|b| meet(a, b)).map(|b| on_the_way(a, b))).collect()
}

/// A whole turn in a few marks.
pub fn sign(marks: &[Mark]) -> Vec<Bar> {
    let work: Vec<_> = marks.iter().filter(|mark| mark.shape.kind() != Kind::Wait).copied().collect();
    let few = share(&work, FEW).into_iter().take(FEW).enumerate();
    few.map(|(place, (mark, from, to))| mark.bar(place as f32 * SIGN.pitch(), from, to, SIGN)).collect()
}

/// The seconds of a place on a clock, so that a turn fits in so many: a round number, or everything would slide each second.
pub fn slice(seconds: f32, places: usize) -> f32 {
    let round = [5.0, 10.0, 15.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0];
    round.into_iter().find(|slice| seconds / slice <= places as f32).unwrap_or(7200.0)
}

/// The steps of a turn on a clock that others share: a place is a slice of time, and one where nothing ran has no mark.
pub fn clocked(steps: &[Step], slice: f32, scale: Scale) -> Vec<Bar> {
    let mut places = BTreeMap::<usize, Vec<Mark>>::new();
    for (index, step) in steps.iter().enumerate() {
        let end = step.start + step.seconds;
        for place in (step.start / slice) as usize.. {
            let (from, to) = (step.start.max(place as f32 * slice), end.min((place + 1) as f32 * slice));
            let written = if step.kind == Kind::Edit && step.seconds > 0.0 { (to - from) / step.seconds } else { 1.0 };
            let mark = step.mark(index, from - step.start, to - step.start, step.lines * written);
            places.entry(place).or_default().push(mark);
            if to >= end || step.end == End::Open && step.kind == Kind::Wait {
                break;
            }
        }
    }
    let mut shares = Shares::default();
    let merged = places.into_iter().map(|(place, marks)| (place, shares.merge(&marks, |mark| mark.seconds.max(0.01))));
    merged.map(|(place, mark)| mark.bar(place as f32 * scale.pitch(), place, place, scale)).collect()
}

/// The step under a place of the wave.
pub fn at(bars: &[Bar], x: f32) -> Option<usize> {
    let off = |bar: &Bar| (bar.x + bar.width / 2.0 - x).abs();
    bars.iter().min_by(|a, b| off(a).total_cmp(&off(b))).map(|bar| bar.mark.step)
}

/// From where to where a step is.
pub fn span(bars: &[Bar], step: usize) -> Option<(f32, f32)> {
    let mut of = bars.iter().filter(|bar| bar.mark.step == step);
    let first = of.next()?;
    let last = of.next_back().unwrap_or(first);
    Some((first.x, last.x + last.width))
}

impl Bar {
    /// Calm at rest, 0, and with all its ink, 1, at work or where somebody points. What is broken or waits is never calm.
    fn ink(&self, theme: &Theme, lit: f32) -> Color32 {
        let (rest, work) = match self.mark.shape {
            Shape::Think | Shape::Thread => (theme.wave_think, theme.wave_think),
            Shape::Read | Shape::Answered => (theme.wave_read, theme.wave_read),
            Shape::Edit => (theme.rest_edit, theme.wave_edit),
            Shape::Run | Shape::Repaired => (theme.wave_read, theme.foreground),
            Shape::Broken => (theme.danger, theme.danger),
            Shape::Waiting => (theme.live, theme.live),
        };
        rest.lerp_to_gamma(work, lit)
    }

    /// `middle` is that of the left edge of the wave. What moves is not put on whole pixels, or it would jerk.
    fn paint(&self, painter: &Painter, middle: egui::Pos2, ink: Color32, still: bool) {
        let centre = middle + vec2(self.x + self.width / 2.0, 0.0);
        let mut rect = Rect::from_center_size(centre, vec2(self.width, self.height));
        if still {
            rect = rect.round_to_pixels(painter.pixels_per_point());
        }
        let fill = |from: f32, to: f32| {
            painter.rect_filled(Rect::from_min_max(pos2(rect.left(), from), pos2(rect.right(), to)), 255, ink);
        };
        let gap = (rect.height() / 9.0).round().max(1.0);
        let half = ((rect.height() - gap) / 2.0).round();
        match self.mark.shape {
            Shape::Thread => _ = painter.hline(rect.x_range(), centre.y, Stroke::new(1.0, ink)),
            Shape::Waiting => _ = painter.circle_filled(centre, self.width / 2.0, ink),
            Shape::Answered => _ = painter.circle_stroke(centre, self.width / 2.0 - 0.75, Stroke::new(1.5, ink)),
            Shape::Run if half >= 2.0 => {
                fill(rect.top(), rect.top() + half);
                fill(rect.bottom() - half, rect.bottom());
            }
            Shape::Repaired | Shape::Broken => {
                fill(rect.top(), rect.bottom() - rect.width() - gap);
                fill(rect.bottom() - rect.width(), rect.bottom());
            }
            _ => fill(rect.top(), rect.bottom()),
        }
    }
}

/// How a wave is seen: how much of its ink it has, the step somebody points at, which has all of it, and whether it is still.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub lit: f32,
    pub step: Option<usize>,
    pub still: bool,
}

/// Draws a wave from the left of a place, around its middle.
pub fn paint(painter: &Painter, theme: &Theme, place: Rect, bars: &[Bar], look: Look) {
    for bar in bars {
        let lit = if look.step == Some(bar.mark.step) { 1.0 } else { look.lit };
        bar.paint(painter, place.left_center(), bar.ink(theme, lit), look.still);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(kind: Kind, start: f32, seconds: f32, lines: f32) -> Step {
        Step { kind, start, seconds, lines, end: End::Done }
    }

    /// Two hours of thinking, reading, editing and testing, one test in ten failing, the last for good.
    fn long() -> Vec<Step> {
        let kinds = [Kind::Think, Kind::Read, Kind::Think, Kind::Edit, Kind::Run];
        let mut steps: Vec<_> =
            (0..360).map(|nth| step(kinds[nth % 5], nth as f32 * 20.0, 20.0, (nth % 90) as f32)).collect();
        steps.iter_mut().filter(|step| step.kind == Kind::Run).step_by(10).for_each(|run| run.end = End::Repaired);
        steps[354].end = End::Failed;
        steps
    }

    fn shapes(bars: &[Bar]) -> Vec<Shape> {
        bars.iter().map(|bar| bar.mark.shape).collect()
    }

    fn kinds(bars: &[Bar], kind: Kind) -> usize {
        bars.iter().filter(|bar| bar.mark.shape.kind() == kind).count()
    }

    #[test]
    fn a_longer_step_has_more_marks_and_a_longer_turn_is_wider() {
        assert_eq!([0.0, 2.0, 15.0, 60.0, 600.0, 7200.0].map(count), [1, 2, 5, 9, 15, 23]);
        for nth in 1..24 {
            assert_eq!([born(nth) - 0.01, born(nth) + 0.01].map(count), [nth, nth + 1]);
        }
        assert_eq!([28.0, 450.0, 7200.0].map(|seconds| reach(seconds).round()), [130.0, 260.0, 520.0]);
    }

    #[test]
    fn every_kind_has_its_shape() {
        let mut steps = [
            step(Kind::Think, 0.0, 1.0, 0.0),
            step(Kind::Edit, 1.0, 4.0, 1000.0),
            step(Kind::Run, 5.0, 2.0, 0.0),
            step(Kind::Wait, 7.0, 4.0, 0.0),
            step(Kind::Wait, 11.0, 90.0, 0.0),
        ];
        (steps[2].end, steps[4].end) = (End::Failed, End::Open);
        let bars = settled(&marks(&steps), 520.0, TURN);
        use Shape::{Answered, Broken, Edit, Run, Think, Thread, Waiting};
        assert_eq!(shapes(&bars), [Think, Think, Edit, Edit, Edit, Run, Broken, Answered, Thread, Thread, Waiting]);
        // An edit climbs to its thousand lines, and what changes leaves more room.
        assert!(bars[2].height < bars[3].height && bars[4].height == 28.0, "{bars:?}");
        assert_eq!((bars[1].x, bars[2].x), (5.0, 12.0));
        assert_eq!((at(&bars, 13.0), span(&bars, 1)), (Some(1), Some((12.0, 25.0))));
    }

    #[test]
    fn a_long_turn_fits_and_keeps_its_shares() {
        let marks = marks(&long());
        let bars = settled(&marks, 520.0, TURN);
        assert!((440.0..=520.0).contains(&width(&bars)), "{}", width(&bars));
        assert_eq!((bars[0].from, bars.last().unwrap().to), (0, marks.len() - 1));
        assert!(bars.windows(2).all(|pair| pair[0].to + 1 == pair[1].from && pair[0].x < pair[1].x));
        let shares = [Kind::Think, Kind::Read, Kind::Edit, Kind::Run].map(|kind| kinds(&bars, kind) * 10 / bars.len());
        assert!(shares[0] >= 3 && shares[1..].iter().all(|share| (1..=2).contains(share)), "{shares:?}");
        assert_eq!(shapes(&bars).iter().filter(|shape| **shape == Shape::Broken).count(), 1);
        assert_eq!(sign(&marks).len(), FEW);
    }

    #[test]
    fn a_turn_at_work_grows_without_a_jump() {
        let marks = marks(&long());
        let mut last = live(&marks[..150], 1.0, 520.0, TURN);
        for (count, grown) in (151..500).flat_map(|count| [0.0, 0.25, 0.5, 0.75, 1.0].map(|grown| (count, grown))) {
            let bars = live(&marks[..count], grown, 520.0, TURN);
            assert!(bars[0].x.abs() < 0.5 && bars[0].from == 0, "{:?}", bars[0]);
            assert!(bars.windows(2).all(|pair| pair[0].to + 1 == pair[1].from && pair[0].x < pair[1].x));
            let moved = |bar: &Bar| last.iter().find(|before| before.from == bar.from).map(|before| before.x - bar.x);
            let most = bars.iter().filter_map(moved).fold(0.0, |most: f32, moved| most.max(moved.abs()));
            assert!(most <= 7.0 / 4.0 + 0.1, "{most} at {count}, {grown}");
            last = bars;
        }
        let over = settled(&marks[..499], 520.0, TURN);
        let half = between(&last, &over, 0.5);
        assert_eq!((half[0].from, half.last().unwrap().to), (0, 498));
        assert_eq!(between(&last, &over, 1.0).last().map(|bar| bar.x), over.last().map(|bar| bar.x));
    }

    #[test]
    fn on_a_clock_a_place_is_a_slice_of_time() {
        let steps = [step(Kind::Read, 0.0, 20.0, 10.0), step(Kind::Run, 40.0, 25.0, 0.0)];
        let places: Vec<_> = clocked(&steps, 10.0, TURN).iter().map(|bar| (bar.from, bar.mark.step)).collect();
        assert_eq!(places, [(0, 0), (1, 0), (4, 1), (5, 1), (6, 1)]);
        assert_eq!([90.0, 1450.0, 7200.0].map(|seconds| slice(seconds, 100)), [5.0, 15.0, 120.0]);
    }
}
