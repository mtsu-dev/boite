//! Where the steps of a plan are and what is drawn between them, for a width and a scale. None of it hangs on how the
//! steps stand, so nothing moves while they run.

use super::plan::{Loop, Plan};
use api::workflows::Run;
use egui::{Pos2, Rangef, Rect, Vec2, pos2, vec2};
use std::f32::consts::FRAC_PI_2;

/// Around the whole of it.
const SIDE: f32 = 16.0;
const TOP: f32 = 14.0;
const BOTTOM: f32 = 64.0;
/// Room on the right for what runs again.
const LOOPS: f32 = 20.0;
/// Under this width a step does not fit beside another one, and they are all under each other.
const STEP_MIN: f32 = 150.0;
const STEP_MAX: f32 = 320.0;
const ACROSS: f32 = 12.0;
const DOWN: f32 = 16.0;
const LABEL: f32 = 28.0;
/// Between two phases of a list, for the arrow.
const BETWEEN: f32 = 34.0;
pub const PAD: Vec2 = vec2(14.0, 12.0);
pub const TITLE: f32 = 20.0;
pub const LINE: f32 = 20.0;
pub const BAR: f32 = 12.0;

#[derive(Default)]
pub struct Laid {
    /// Those of one phase are side by side.
    pub wide: bool,
    pub places: Vec<Rect>,
    pub phases: Vec<Rangef>,
    pub lines: Vec<Line>,
    pub turns: Vec<Turn>,
    pub tall: f32,
    /// How many lines the title of each step has.
    pub titles: Vec<usize>,
}

/// From a step to one that waits for it.
pub struct Line {
    pub to: usize,
    pub seen: Rangef,
    pub points: Vec<Pos2>,
}

/// From the last step of a loop back to the first, beside them.
pub struct Turn {
    pub of: usize,
    pub seen: Rangef,
    pub points: Vec<Pos2>,
    pub mark: Pos2,
}

impl Laid {
    pub fn new(plan: &Plan, run: &Run, width: f32, zoom: f32) -> Self {
        let most = plan.phases.iter().map(Vec::len).max().unwrap_or_default() as f32;
        let loops = if plan.loops.is_empty() { 0.0 } else { LOOPS };
        let room = (width - 2.0 * SIDE).max(80.0);
        let wide = most <= 1.0 || room - loops >= zoom * (most * STEP_MIN + (most - 1.0) * ACROSS);
        let count = run.nodes.len();
        let mut laid = Self { wide, places: vec![Rect::ZERO; count], titles: vec![1; count], ..Self::default() };
        let mut top = TOP;
        for (nth, phase) in plan.phases.iter().enumerate() {
            if nth > 0 {
                top += if wide { DOWN * zoom } else { BETWEEN };
            }
            let start = top;
            top += LABEL * zoom;
            let beside = if wide { phase.len() as f32 } else { 1.0 };
            let room = if wide { room - loops } else { room };
            let gaps = (beside - 1.0) * ACROSS * zoom;
            let most = if wide { STEP_MAX * zoom } else { f32::INFINITY };
            let own = ((room - gaps) / beside).min(most);
            let left = SIDE + (room - gaps - own * beside) / 2.0;
            let talls = phase.iter().map(|step| laid.tall_of(plan, run, *step, own, zoom)).collect::<Vec<_>>();
            let tallest = talls.iter().copied().fold(0.0, f32::max);
            for (nth, (step, tall)) in phase.iter().zip(talls).enumerate() {
                let (at, tall) = match wide {
                    true => (pos2(left + nth as f32 * (own + ACROSS * zoom), top), tallest),
                    false => (pos2(left, top), tall),
                };
                laid.places[*step] = Rect::from_min_size(at, vec2(own, tall));
                top += if wide { 0.0 } else { tall + 10.0 };
            }
            top += if wide { tallest } else { -10.0 };
            laid.phases.push(Rangef::new(start, top));
        }
        laid.tall = top + BOTTOM;
        if wide {
            laid.lines = plan.edges.iter().map(|(from, to)| laid.line(*from, *to)).collect();
            laid.turn(plan, zoom);
        }
        laid
    }

    /// How tall a step is: room is kept for all that it may say, for it to stay as it is while it runs.
    fn tall_of(&mut self, plan: &Plan, run: &Run, step: usize, width: f32, zoom: f32) -> f32 {
        let node = &run.nodes[step];
        // What stands beside a title: its mark, how many of a list are done, and the round.
        let beside = 22.0
            + if node.for_each.is_some() { 40.0 } else { 0.0 }
            + if plan.loops.iter().any(|around| around.to == step) { 46.0 } else { 0.0 };
        let letters = (width / zoom - 2.0 * PAD.x - beside) / 7.4;
        self.titles[step] = if node.title.chars().count() as f32 > letters { 2 } else { 1 };
        let backs = !self.wide && plan.loops.iter().any(|around| around.to == step);
        let lines = 1 + usize::from(backs);
        let bar = if node.for_each.is_some() { BAR } else { 0.0 };
        (2.0 * PAD.y + self.titles[step] as f32 * TITLE + lines as f32 * LINE + bar) * zoom
    }

    fn line(&self, from: usize, to: usize) -> Line {
        let (from, end) = (self.places[from].center_bottom(), self.places[to].center_top() - vec2(0.0, 4.0));
        let bend = vec2(0.0, ((end.y - from.y) / 2.0).max(10.0));
        let curve = [from, from + bend, end - bend, end];
        // A straight one needs no more than its ends.
        let steps = if (from.x - end.x).abs() < 0.5 { 1 } else { 14 };
        let points = (0..=steps).map(|step| bezier(curve, step as f32 / steps as f32)).collect();
        Line { to, seen: Rangef::new(from.y.min(end.y), from.y.max(end.y)), points }
    }

    /// Each loop goes up beside every step between its two ends, further out when it goes beside another one.
    fn turn(&mut self, plan: &Plan, zoom: f32) {
        let row = |step: usize| plan.phases.iter().position(|phase| phase.contains(&step)).unwrap_or_default();
        let mut taken: Vec<(usize, usize)> = Vec::new();
        for (of, Loop { from, to, .. }) in plan.loops.iter().enumerate() {
            let (top, bottom) = (row(*from), row(*to));
            let lane = taken.iter().filter(|(first, last)| *first <= bottom && top <= *last).count();
            taken.push((top, bottom));
            let within = plan.phases[top..=bottom.max(top)].iter().flatten();
            let right = within.map(|step| self.places[*step].right()).fold(0.0, f32::max);
            let x = right + 13.0 + lane as f32 * 7.0 * zoom.min(1.0);
            let anchor = |place: Rect| place.right_top() + vec2(0.0, (place.height() / 2.0).min(22.0 * zoom));
            let (start, end) = (anchor(self.places[*to]), anchor(self.places[*from]) + vec2(2.0, 0.0));
            let (start, end) = if from == to { (start + vec2(0.0, 6.0), end - vec2(0.0, 6.0)) } else { (start, end) };
            let bend = ((start.y - end.y) / 2.0).clamp(1.0, 6.0);
            let mut points = vec![start];
            points.extend(corner(pos2(x - bend, start.y - bend), bend, FRAC_PI_2));
            points.extend(corner(pos2(x - bend, end.y + bend), bend, 0.0));
            points.push(end);
            let seen = Rangef::new(end.y, start.y);
            self.turns.push(Turn { of, seen, points, mark: pos2(x, seen.center()) });
        }
    }
}

/// A quarter of a circle, back from this angle.
fn corner(center: Pos2, radius: f32, from: f32) -> impl Iterator<Item = Pos2> {
    (0..=4).map(move |step| center + radius * Vec2::angled(from - step as f32 / 4.0 * FRAC_PI_2))
}

fn bezier([a, b, c, d]: [Pos2; 4], at: f32) -> Pos2 {
    let (ab, bc, cd) = (a.lerp(b, at), b.lerp(c, at), c.lerp(d, at));
    let (left, right) = (ab.lerp(bc, at), bc.lerp(cd, at));
    left.lerp(right, at)
}
