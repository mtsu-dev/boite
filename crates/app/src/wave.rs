//! The wave: what an agent did, drawn as a voice message is. One law for every drawing of work.
//!
//! What a step did is the shape of its marks: a dot thinks, a bar reads, a bar in the accent writes, a bar cut in two is a
//! command. How long it took is how many there are, how many lines it read or changed is how high they stand. Nothing else
//! decides. A turn too long for its place has several marks in one, and keeps the shares of each kind.

mod flow;
mod mark;
mod paint;

pub use flow::{Flow, eased};
pub use mark::{Mark, Scale, Step, marks};
pub use paint::{Look, paint};

use egui::lerp;
use mark::Shape;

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

impl Scale {
    /// From one mark to the next.
    pub const fn pitch(self) -> f32 {
        self.bar + self.gap
    }

    /// The same on a screen: a bar and what is between two are whole pixels, or no two of them would look alike.
    pub fn on(self, pixels_per_point: f32) -> Self {
        let pixels = |points: f32| (points * pixels_per_point).round().max(1.0);
        let pitch = pixels(self.pitch()).max(2.0);
        let bar = pixels(self.bar).min(pitch - 1.0);
        Self { height: self.height, bar: bar / pixels_per_point, gap: (pitch - bar) / pixels_per_point }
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

/// What each kind is owed along a wave that has less room than marks: a place goes to the one most owed one.
#[derive(Default)]
struct Shares {
    due: [f32; 5],
    last: Option<Kind>,
}

impl Shares {
    /// One mark in the place of some. A wait always shows, and so does a failure, first of all one that nothing repaired:
    /// what repairs it then changes nothing else.
    fn merge(&mut self, marks: &[Mark]) -> Mark {
        if let Some(wait) = marks.iter().find(|mark| mark.shape.kind() == Kind::Wait) {
            return *wait;
        }
        for mark in marks {
            self.due[mark.shape.kind() as usize] += 1.0 / marks.len() as f32;
        }
        let owed = |kind: Kind| self.due[kind as usize] + if self.last == Some(kind) { HOLD } else { 0.0 };
        let kinds = marks.iter().map(|mark| mark.shape.kind());
        let kind = kinds.max_by(|a, b| owed(*a).total_cmp(&owed(*b))).unwrap_or(Kind::Think);
        self.due[kind as usize] -= 1.0;
        self.last = Some(kind);
        // It takes the place of what is drawn there, and changes nothing after it.
        let of = |shape| marks.iter().find(|mark| mark.shape == shape);
        if let Some(failed) = of(Shape::Broken).or_else(|| of(Shape::Repaired)) {
            return Mark { among: kind, ..*failed };
        }
        let same: Vec<_> = marks.iter().filter(|mark| mark.shape.kind() == kind).copied().collect();
        let longest = same.iter().max_by(|a, b| a.seconds.total_cmp(&b.seconds)).unwrap_or(&marks[0]);
        // The last mark of a step has all of its lines, and those of another may be between two of its own.
        let last = |(at, mark): &(usize, &Mark)| same[at + 1..].iter().all(|later| later.step != mark.step);
        let steps = same.iter().enumerate().filter(last);
        Mark {
            shape: longest.shape,
            among: kind,
            lines: steps.map(|(_, mark)| mark.lines).sum(),
            seconds: same.iter().map(|mark| mark.seconds).sum(),
            step: longest.step,
        }
    }
}

impl Bar {
    /// Whether nobody can tell one from the other. How long its step took may differ.
    fn is_like(&self, other: &Self) -> bool {
        let seen = |bar: &Self| (bar.x, bar.width, bar.height, bar.mark.shape, bar.from, bar.to);
        seen(self) == seen(other)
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
        let kind = mark.among;
        x += if last.replace(kind).is_some_and(|last| last != kind) { scale.gap } else { 0.0 };
        let bar = mark.bar(x, from, to, scale);
        x += scale.pitch() * if bar.width == RING { 2.0 } else { 1.0 };
        bar
    };
    marks.into_iter().map(place).collect()
}

fn waits(mark: &Mark) -> bool {
    mark.shape.kind() == Kind::Wait
}

/// The marks cut at each wait, which has its own.
fn stretches(marks: &[Mark]) -> impl Iterator<Item = &[Mark]> {
    marks.chunk_by(|a, b| if waits(a) || waits(b) { a.step == b.step } else { true })
}

/// Several marks in one place: `end` says where the part of that number stops in so many marks. A wait has its own place,
/// and its thread goes, unless waits are too many for that.
fn merge(marks: &[Mark], crowded: bool, end: impl Fn(usize, usize) -> usize) -> Vec<(Mark, usize, usize)> {
    let (mut shares, mut shared, mut start) = (Shares::default(), vec![], 0);
    let runs: Vec<_> = if crowded { vec![marks] } else { stretches(marks).collect() };
    for run in runs {
        let (mut from, mut part) = (0, 0);
        while from < run.len() {
            let apart = !crowded && waits(&run[0]);
            let to = if apart { run.len() } else { end(part, run.len()).clamp(from + 1, run.len()) };
            shared.push((shares.merge(&run[from..to]), start + from, start + to - 1));
            (from, part) = (to, part + 1);
        }
        start += run.len();
    }
    shared
}

/// Each in its own place.
fn alone(marks: &[Mark]) -> Vec<(Mark, usize, usize)> {
    marks.iter().enumerate().map(|(at, mark)| (*mark, at, at)).collect()
}

/// The marks in about so many places, as many in each.
fn share(marks: &[Mark], places: usize) -> Vec<(Mark, usize, usize)> {
    if places >= marks.len() {
        return alone(marks);
    }
    let work = marks.iter().filter(|mark| !waits(mark)).count().max(1);
    merge(marks, false, |part, run| (part + 1) * run / (run * places).div_ceil(work).max(1))
}

pub fn width(bars: &[Bar]) -> f32 {
    bars.iter().map(|bar| bar.x + bar.width).fold(0.0, f32::max)
}

/// All of it in the width there is, and the longer the wider.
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

/// A turn in the width there is, with `size` marks or more in one, and how many there are then. It grows at its end, and what
/// is drawn stays where it is: once it has no room left its marks go two by two into one, then four by four.
pub fn row(marks: &[Mark], size: usize, most: f32, scale: Scale) -> (usize, Vec<Bar>) {
    let mut size = size.max(1);
    // They only become more: what is drawn once they are goes on as before.
    let rings = stretches(marks).filter(|run| waits(&run[0])).count() as f32 * scale.pitch() * 3.0;
    let crowded = rings > most / 2.0;
    loop {
        let places = if size == 1 { alone(marks) } else { merge(marks, crowded, |part, _| (part + 1) * size) };
        let bars = lay(places, scale);
        if width(&bars) <= most || bars.len() <= FEW || size >= marks.len() {
            return (size, bars);
        }
        size *= 2;
    }
}

/// On the way from one drawing of a turn to another: what was one comes apart, neighbours slide into one, what is new comes
/// up where it stands, and what is gone goes down.
fn between(from: &[Bar], to: &[Bar], way: f32) -> Vec<Bar> {
    let meet = |a: &Bar, b: &Bar| a.from <= b.to && b.from <= a.to;
    // What does not move is exactly where it was.
    let goes = |a: f32, b: f32| a + (b - a) * way;
    let on_the_way = |a: &Bar, b: &Bar| Bar {
        x: goes(a.x, b.x),
        width: goes(a.width, b.width),
        height: goes(a.height, b.height),
        ..if way < 0.5 { *a } else { *b }
    };
    let as_high = |bar: &Bar, share: f32| Bar { height: bar.height * share, ..*bar };
    let mut bars = vec![];
    for a in from {
        let met = bars.len();
        bars.extend(to.iter().filter(|b| meet(a, b)).map(|b| on_the_way(a, b)));
        if bars.len() == met {
            bars.push(as_high(a, 1.0 - way));
        }
    }
    bars.extend(to.iter().filter(|b| !from.iter().any(|a| meet(a, b))).map(|b| as_high(b, way)));
    bars
}

/// A whole turn in a few marks.
pub fn sign(marks: &[Mark], scale: Scale) -> Vec<Bar> {
    let work: Vec<_> = marks.iter().filter(|mark| mark.shape.kind() != Kind::Wait).copied().collect();
    let few = share(&work, FEW).into_iter().take(FEW).enumerate();
    few.map(|(place, (mark, from, to))| mark.bar(place as f32 * scale.pitch(), from, to, scale)).collect()
}

/// The step under a place of the wave.
pub fn at(bars: &[Bar], x: f32) -> Option<usize> {
    let off = |bar: &Bar| (bar.x + bar.width / 2.0 - x).abs();
    bars.iter().min_by(|a, b| off(a).total_cmp(&off(b))).map(|bar| bar.mark.step)
}

/// From where to where a step is, as often as something else was between.
pub fn spans(bars: &[Bar], step: usize) -> impl Iterator<Item = (f32, f32)> {
    let runs = bars.chunk_by(move |a, b| (a.mark.step == step) == (b.mark.step == step));
    let runs = runs.filter(move |run| run[0].mark.step == step);
    runs.map(|run| (run[0].x, run[run.len() - 1].x + run[run.len() - 1].width))
}

#[cfg(test)]
mod tests {
    use super::{
        mark::{born, count},
        *,
    };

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
    fn a_longer_step_has_more_marks() {
        assert_eq!([0.0, 2.0, 15.0, 60.0, 600.0, 7200.0].map(count), [1, 2, 5, 9, 15, 23]);
        for nth in 1..24 {
            assert_eq!([born(nth) - 0.01, born(nth) + 0.01].map(count), [nth, nth + 1]);
        }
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
        // How high it stands is how many lines were written, from its first mark on, and what changes leaves more room.
        assert!(bars[2..5].iter().all(|bar| bar.height == 28.0), "{bars:?}");
        assert_eq!((bars[1].x, bars[2].x), (5.0, 12.0));
        assert_eq!((at(&bars, 13.0), spans(&bars, 1).collect::<Vec<_>>()), (Some(1), vec![(12.0, 25.0)]));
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
        assert_eq!(sign(&marks, SIGN).len(), FEW);
    }

    /// The steps of a turn as they are known at a second of it: a build goes on beside many short steps. Now and then a
    /// command fails until the next one goes well, and two calls wait for the person together.
    fn known(second: f32) -> Vec<Step> {
        let kinds = [Kind::Read, Kind::Edit, Kind::Run, Kind::Think];
        let short = |nth: usize| {
            let kind = if [97, 98].contains(&(nth % 200)) { Kind::Wait } else { kinds[nth % 4] };
            let start = if nth % 200 == 98 { nth - 1 } else { nth } as f32 * 2.0;
            step(kind, start, if kind == Kind::Wait { 4.0 } else { 2.0 }, (nth * 7 % 90) as f32)
        };
        let steps = [step(Kind::Run, 1.5, 3600.0, 0.0)].into_iter().chain((1..1800).map(short));
        let mut begun: Vec<_> = steps.enumerate().filter(|(_, step)| step.start <= second).collect();
        for (nth, step) in &mut begun {
            let went = second - step.start;
            if step.kind == Kind::Run && *nth % 50 == 14 && went >= 2.0 {
                step.end = if went >= 10.0 { End::Repaired } else { End::Failed };
            } else if went < step.seconds {
                (step.seconds, step.end) = (went, End::Open);
            }
        }
        begun.into_iter().map(|(_, step)| step).collect()
    }

    #[test]
    fn a_turn_at_work_grows_at_its_end_and_what_is_drawn_stays() {
        let (mut size, mut last, mut halved) = (1, vec![], 0);
        for second in 1..1200 {
            let before = size;
            let bars;
            (size, bars) = row(&marks(&known(second as f32)), size, 520.0, TURN);
            assert!(width(&bars) <= 520.0, "{} at {second}", width(&bars));
            let place = |bar: &Bar| (bar.x, bar.width, bar.height, bar.from);
            if size == before {
                // The last one still takes what comes, and so do two that wait.
                let stays = last.len().saturating_sub(2);
                assert!(bars.len() >= last.len(), "{second}");
                assert_eq!(bars[..stays].iter().map(place).collect::<Vec<_>>(), last[..stays], "at {second}");
            } else {
                assert_eq!((size, bars[0].from), (before * 2, 0));
                halved += 1;
            }
            last = bars.iter().map(place).collect();
        }
        assert_eq!((halved, size), (4, 16));
    }

    #[test]
    fn every_mark_is_as_wide_as_the_others_and_as_far_on_any_screen() {
        for screen in [1.0, 1.25, 1.5, 1.75, 2.0, 2.625] {
            for scale in [TURN, SIGN].map(|scale| scale.on(screen)) {
                let bars = row(&marks(&known(90.0)), 1, 520.0, scale).1;
                let pixels = |points: f32| {
                    let pixels = points * screen;
                    assert!((pixels - pixels.round()).abs() < 0.01, "{pixels} on {screen}");
                    pixels.round() as i32
                };
                let (bar, gap) = (pixels(scale.bar), pixels(scale.gap));
                assert!(bars.iter().all(|one| pixels(one.width) == bar));
                let apart = |pair: &[Bar]| pixels(pair[1].x) - pixels(pair[0].x);
                assert!(bars.windows(2).all(|pair| [bar + gap, bar + gap * 2].contains(&apart(pair))), "{bars:?}");
            }
        }
    }

    #[test]
    fn what_fails_late_takes_its_place_and_moves_nothing() {
        let done = known(900.0);
        let mut failed = done.clone();
        failed.iter_mut().filter(|step| step.kind == Kind::Run).step_by(7).for_each(|run| run.end = End::Repaired);
        for size in [2, 4, 8] {
            let [before, after] = [&done, &failed].map(|steps| row(&marks(steps), size, 5000.0, TURN).1);
            let place = |bars: &[Bar]| bars.iter().map(|bar| (bar.x, bar.from)).collect::<Vec<_>>();
            assert_eq!(place(&before), place(&after));
            let is_failed = |bar: &Bar| matches!(bar.mark.shape, Shape::Broken | Shape::Repaired);
            let others = before.iter().zip(&after).filter(|(_, after)| !is_failed(after));
            assert!(after.iter().any(is_failed) && others.into_iter().all(|(a, b)| a == b));
        }
    }

    #[test]
    fn an_edit_that_goes_on_keeps_the_height_of_its_marks() {
        let edit = |seconds: f32| Step { end: End::Open, ..step(Kind::Edit, 0.0, seconds, 40.0) };
        let high =
            |seconds| row(&marks(&[edit(seconds)]), 1, 520.0, TURN).1.iter().map(|bar| bar.height).collect::<Vec<_>>();
        let (one, next) = (high(20.0), high(21.0));
        assert_eq!(one[..], next[..one.len()]);
    }

    #[test]
    fn a_turn_that_asked_a_hundred_times_fits() {
        let asks = |nth: usize| step(if nth % 2 == 0 { Kind::Wait } else { Kind::Edit }, nth as f32 * 9.0, 9.0, 4.0);
        let marks = marks(&(0..200).map(asks).collect::<Vec<_>>());
        for most in [120.0, 520.0] {
            let bars = row(&marks, 1, most, TURN).1;
            assert!((most / 3.0..=most).contains(&width(&bars)), "{} of {most}", width(&bars));
            assert!(kinds(&bars, Kind::Wait) > 2);
        }
    }

    #[test]
    fn a_turn_that_did_little_but_wait_fits_too() {
        let marks = marks(&[step(Kind::Run, 0.0, 9.0, 0.0), step(Kind::Wait, 9.0, 7200.0, 0.0)]);
        let bars = settled(&marks, 60.0, TURN);
        assert!(width(&bars) <= 60.0, "{bars:?}");
        assert_eq!(kinds(&bars, Kind::Wait), 1);
    }

    #[test]
    fn a_wave_moves_nothing_but_what_changes() {
        let (ctx, mut wave, mut time) = (egui::Context::default(), Flow::default(), 0.0);
        let mut frames = |bars: &[Bar], count: usize| {
            let (mut drawn, mut asks) = (vec![], false);
            for _ in 0..count {
                time += 1.0 / 60.0;
                let input = egui::RawInput { time: Some(time), ..<_>::default() };
                let output = ctx.run_ui(input, |ui| wave.go(ui.ctx(), bars.to_vec(), 0.3));
                asks = output.viewport_output.values().any(|view| view.repaint_delay.is_zero());
                output.drop_without_applying_deltas();
                drawn.push(wave.bars().to_vec());
            }
            (drawn, asks)
        };
        let marks = marks(&known(90.0));
        let of = |count: usize, size: usize| row(&marks[..count], size, 520.0, TURN).1;
        let first = of(40, 1);
        assert_eq!(frames(&first, 2).0[0], first, "what was there before is there at once");
        // One more comes up where it stands, beside others that do not stir.
        let next = of(41, 1);
        let (drawn, asks) = frames(&next, 30);
        assert!(!asks, "it rests");
        assert!(drawn.iter().all(|bars| bars[..40] == first[..]));
        let high: Vec<_> = drawn.iter().map(|bars| (bars[40].x, bars[40].height)).collect();
        assert!(high[0].1 < 1.0 && high.windows(2).all(|pair| pair[0].0 == pair[1].0 && pair[0].1 <= pair[1].1));
        assert_eq!(drawn[29], next);
        // A step that goes on without another mark is no reason to draw.
        let mut older = next.clone();
        older[40].mark.seconds += 1.0;
        let (drawn, asks) = frames(&older, 1);
        assert!(drawn[0] == older && !asks);
        // Two by two, each goes on from where it is drawn, also when it was still on its way.
        let halves = of(41, 2);
        let mut all = frames(&halves, 6).0;
        all.extend(frames(&next, 30).0);
        let end = |bars: &[Bar]| width(bars);
        let most = all.windows(2).map(|pair| (end(&pair[0]) - end(&pair[1])).abs()).fold(0.0, f32::max);
        assert!(most < width(&next) / 5.0, "{most}");
        assert_eq!(all[35], next);
    }
}
