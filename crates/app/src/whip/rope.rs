//! A rope whose handle follows the pointer, and whose tip cracks when it is quick enough. The way it moves is that of
//! OpenWhip (https://github.com/GitFrog1111/OpenWhip, MIT). Nothing here reads a clock or draws.

use std::f64::consts::PI;

pub const POINTS: usize = 28;
const LINK: f64 = 25.0;
/// The last link is this much of the first.
const TAPER: f64 = 0.6;

const GRAVITY: f64 = 1.2;
const DROPPED: f64 = 0.95;
/// What is left of its speed after a step.
const KEEPS: f64 = 0.96;
const ROUNDS: usize = 20;
const STRETCH: f64 = 1.2;

/// Where the handle points at rest, and how the pointer and a spring turn it.
const AIM: f64 = -1.12;
const AIM_BY: [f64; 2] = [0.4, 0.2];
const AIM_MOST: f64 = 2.0;
const SPRING: f64 = 0.7;
const TURNS: f64 = 0.078;
/// How stiff the two links next to the hand are.
const STIFF: [f64; 2] = [0.9, 0.8];

/// How far a joint bends, in degrees, and how hard it comes back: next to the handle, then at the tip.
const BENDS: [f64; 2] = [16.0, 130.0];
const RIGID: [f64; 2] = [0.8, 0.12];

const BOUNCE: f64 = 0.42;
const RUBS: f64 = 0.86;

/// How far the tip goes in a step that cracks.
const QUICK: f64 = 340.0;
/// Between two cracks, in milliseconds, and before the first: the rope unfolds as it is thrown.
const PAUSE: f64 = 200.0;
const GRACE: f64 = 350.0;

const ARC: f64 = 260.0;

/// Where a point is, and where it was a step before: that is its speed.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub at: [f64; 2],
    was: [f64; 2],
}

pub struct Rope {
    pub points: [Point; POINTS],
    /// The hand let go: it falls out of the window.
    pub falls: bool,
    angle: f64,
    rests: f64,
    turning: f64,
    pointer: [f64; 2],
    thrown: f64,
    cracked: Option<f64>,
}

fn between([a, b]: [f64; 2], t: f64) -> f64 {
    a + (b - a) * t
}

fn towards(from: &mut [f64; 2], to: [f64; 2], t: f64) {
    *from = [0, 1].map(|side| between([from[side], to[side]], t));
}

/// The way from one point to another, and how long it is.
fn way(a: [f64; 2], b: [f64; 2]) -> ([f64; 2], f64) {
    let [x, y] = [b[0] - a[0], b[1] - a[1]];
    let far = x.hypot(y);
    ([x, y], if far == 0.0 { 0.0001 } else { far })
}

/// How long the link is that begins at this point.
fn link(nth: usize) -> f64 {
    LINK * (1.0 - nth as f64 / (POINTS - 1) as f64 * (1.0 - TAPER))
}

fn wrapped(angle: f64) -> f64 {
    (angle + PI).rem_euclid(2.0 * PI) - PI
}

/// An arc of this height, with how far along it each of its points is.
fn arc([x, y]: [f64; 2], wide: f64, high: f64) -> Vec<([f64; 2], f64)> {
    let mut all = vec![([x, y], 0.0)];
    for t in (1..=256).map(|nth| f64::from(nth) / 256.0) {
        let at = [x + t * wide, y - (t * PI * 0.75).sin() * high];
        let (last, along) = all[all.len() - 1];
        all.push((at, along + way(last, at).1));
    }
    all
}

impl Rope {
    /// One that hangs from there, in a window of this size, thrown at this millisecond.
    pub fn new(at: [f64; 2], [wide, _]: [f64; 2], now: f64) -> Self {
        // Its first arc is on the side that has room.
        let right = wide - at[0] >= at[0];
        let room = if right { wide - at[0] } else { at[0] };
        let wide = ARC.min((room - 12.0).max(40.0)) * if right { 1.0 } else { -1.0 };
        let rests = if right { AIM } else { -PI - AIM };
        let long: f64 = (0..POINTS - 1).map(link).sum();
        // As high as makes it as long as the rope.
        let (mut low, mut high) = (0.0, long);
        for _ in 0..16 {
            let middle = (low + high) / 2.0;
            let is_short = arc(at, wide, middle)[256].1 < long;
            *(if is_short { &mut low } else { &mut high }) = middle;
        }
        let arc = arc(at, wide, (low + high) / 2.0);
        let (mut points, mut along, mut next) = ([Point { at, was: at }; POINTS], 0.0, 1);
        for (nth, point) in points.iter_mut().enumerate().skip(1) {
            along += link(nth - 1);
            while next < arc.len() - 1 && arc[next].1 < along {
                next += 1;
            }
            let ((mut at, from), (to, end)) = (arc[next - 1], arc[next]);
            towards(&mut at, to, ((along - from) / (end - from)).clamp(0.0, 1.0));
            *point = Point { at, was: at };
        }
        Self { points, falls: false, angle: rests, rests, turning: 0.0, pointer: at, thrown: now, cracked: None }
    }

    /// Whether nothing of it is left in a window this high.
    pub fn is_gone(&self, tall: f64) -> bool {
        self.falls && self.points.iter().all(|point| point.at[1] > tall + 60.0)
    }

    /// How far the quickest of its points went in the last step.
    pub fn speed(&self) -> f64 {
        self.points.iter().map(|point| way(point.was, point.at).1).fold(0.0, f64::max)
    }

    /// Goes on by a sixtieth of a second. Says whether it cracked.
    pub fn step(&mut self, pointer: [f64; 2], size: [f64; 2], now: f64) -> bool {
        if !self.falls {
            self.aim(pointer);
        }
        let pull = if self.falls { DROPPED } else { GRAVITY };
        for Point { at, was } in &mut self.points {
            let speed = [0, 1].map(|side| (at[side] - was[side]) * KEEPS);
            *was = *at;
            *at = [at[0] + speed[0], at[1] + speed[1] + pull];
        }
        if !self.falls {
            self.points[0] = Point { at: pointer, was: pointer };
        }
        self.hold(size);
        self.pose();
        for _ in 0..ROUNDS {
            self.join();
            self.straighten();
            self.pose();
            self.hold(size);
        }
        self.pointer = pointer;
        let tip = self.points[POINTS - 1];
        let is_early = now - self.thrown < GRACE || self.cracked.is_some_and(|last| now - last <= PAUSE);
        let cracks = !self.falls && !is_early && way(tip.was, tip.at).1 > QUICK;
        if cracks {
            self.cracked = Some(now);
        }
        cracks
    }

    /// The pointer bends the handle and a spring takes it back, so that a flick throws the rope.
    fn aim(&mut self, pointer: [f64; 2]) {
        let by: f64 = [0, 1].map(|side| (pointer[side] - self.pointer[side]) * AIM_BY[side]).iter().sum();
        let off = wrapped(self.rests + by.clamp(-AIM_MOST, AIM_MOST) - self.angle);
        self.turning = (self.turning + off * SPRING) * TURNS;
        self.angle = wrapped(self.angle + self.turning);
    }

    /// Has the first links point where the handle does.
    fn pose(&mut self) {
        if self.falls {
            return;
        }
        let (y, x) = self.angle.sin_cos();
        for (nth, stiff) in STIFF.into_iter().enumerate() {
            let from = self.points[nth].at;
            towards(&mut self.points[nth + 1].at, [from[0] + x * link(nth), from[1] + y * link(nth)], stiff);
        }
    }

    /// Has each link as long as it is.
    fn join(&mut self) {
        for nth in 0..POINTS - 1 {
            let ([x, y], far) = way(self.points[nth].at, self.points[nth + 1].at);
            let off = (far - link(nth)) / far * 0.5;
            // The hand holds the first one.
            let (a, b) = if nth == 0 && !self.falls { (0.0, 2.0 * off) } else { (off, off) };
            let [from, to] = [nth, nth + 1];
            self.points[from].at = [self.points[from].at[0] + x * a, self.points[from].at[1] + y * a];
            self.points[to].at = [self.points[to].at[0] - x * b, self.points[to].at[1] - y * b];
        }
    }

    /// Stiff next to the handle and loose at the tip, which alone can go faster than the wave that comes down to it.
    fn straighten(&mut self) {
        for nth in 1..POINTS - 1 {
            let [a, b, c] = [nth - 1, nth, nth + 1].map(|nth| self.points[nth].at);
            let (([ax, ay], back), ([cx, cy], on)) = (way(b, a), way(b, c));
            let ([ax, ay], [cx, cy]) = ([ax / back, ay / back], [cx / on, cy / on]);
            let t = nth as f64 / (POINTS - 2) as f64;
            let most = between(BENDS, t).to_radians();
            if PI - (ax * cx + ay * cy).clamp(-1.0, 1.0).acos() <= most {
                continue;
            }
            // It keeps the side it was bent to.
            let side = if ax * cy - ay * cx >= 0.0 { 1.0 } else { -1.0 };
            let (y, x) = (ay.atan2(ax) + side * (PI - most)).sin_cos();
            towards(&mut self.points[nth + 1].at, [b[0] + x * on, b[1] + y * on], between(RIGID, t));
        }
    }

    /// Keeps the links from stretching, and the points in the window until it falls.
    fn hold(&mut self, size: [f64; 2]) {
        for nth in 0..POINTS - 1 {
            let from = self.points[nth].at;
            let ([x, y], far) = way(from, self.points[nth + 1].at);
            let most = link(nth) * STRETCH;
            if far > most {
                self.points[nth + 1].at = [from[0] + x * most / far, from[1] + y * most / far];
            }
        }
        if self.falls {
            return;
        }
        for Point { at, was } in &mut self.points[1..] {
            let mut speed = [at[0] - was[0], at[1] - was[1]];
            let mut hits = false;
            for side in [0, 1] {
                let inside = at[side].clamp(0.0, size[side]);
                if inside != at[side] {
                    if (speed[side] > 0.0) == (at[side] > inside) {
                        speed[side] *= -BOUNCE;
                    }
                    speed[1 - side] *= RUBS;
                    (at[side], hits) = (inside, true);
                }
            }
            if hits {
                *was = [at[0] - speed[0], at[1] - speed[1]];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f64; 2] = [1600.0, 900.0];
    const STEP: f64 = 1000.0 / 60.0;

    /// Goes to and fro as a hand does, and counts the cracks.
    fn flick(rope: &mut Rope, steps: u32) -> usize {
        let to = |nth: u32| [800.0 + (f64::from(nth) / 1.5).sin() * 200.0, 500.0];
        (0..steps).filter(|nth| rope.step(to(*nth), SIZE, f64::from(*nth) * STEP)).count()
    }

    fn lengths(rope: &Rope) -> impl Iterator<Item = (usize, f64)> + '_ {
        rope.points.windows(2).map(|pair| way(pair[0].at, pair[1].at).1).enumerate()
    }

    #[test]
    fn it_begins_as_an_arc_where_there_is_room() {
        let rope = Rope::new([400.0, 600.0], SIZE, 0.0);
        assert!(lengths(&rope).all(|(nth, long)| (long - link(nth)).abs() < 0.5), "none of its links is folded");
        assert!(rope.points[1..].iter().all(|point| point.at[1] < 600.0));
        for x in [22.0, 368.0] {
            let rope = Rope::new([x, 800.0], [390.0, 844.0], 0.0);
            assert!(rope.points.iter().all(|Point { at: [x, y], .. }| (0.0..=390.0).contains(x) && *y >= 0.0));
        }
    }

    #[test]
    fn it_cracks_on_a_flick_but_not_as_it_is_thrown_nor_at_rest() {
        assert_eq!(flick(&mut Rope::new([800.0, 500.0], SIZE, 0.0), 20), 0);
        let mut rope = Rope::new([800.0, 500.0], SIZE, 0.0);
        assert!(flick(&mut rope, 240) > 0);
        assert!(lengths(&rope).all(|(nth, long)| long <= link(nth) * STRETCH + 0.01));
        let mut still = Rope::new([800.0, 500.0], SIZE, 0.0);
        assert!(!(0..600).any(|nth| still.step([800.0, 500.0], SIZE, f64::from(nth) * STEP)));
        assert!(still.speed() < super::super::STILL, "it comes to rest: {}", still.speed());
    }

    #[test]
    fn it_stays_in_the_window_until_it_is_dropped() {
        let mut rope = Rope::new([800.0, 500.0], SIZE, 0.0);
        flick(&mut rope, 90);
        let is_in = |point: &Point| (0.0..=SIZE[0]).contains(&point.at[0]) && (0.0..=SIZE[1]).contains(&point.at[1]);
        assert!(rope.points.iter().all(is_in));
        rope.falls = true;
        assert!(!rope.is_gone(SIZE[1]));
        assert_eq!(flick(&mut rope, 600), 0, "it makes no noise as it falls");
        assert!(rope.is_gone(SIZE[1]));
    }
}
