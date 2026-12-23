//! The marks a step leaves: how many, of which shape, and how tall.

use super::{End, Kind};

/// How big a wave is drawn, in points.
#[derive(Clone, Copy, Debug)]
pub struct Scale {
    pub height: f32,
    pub bar: f32,
    pub gap: f32,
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
pub(super) enum Shape {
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
    pub(super) shape: Shape,
    /// Which step it is of.
    pub step: usize,
    pub(super) lines: f32,
    pub(super) seconds: f32,
}

impl Shape {
    pub(super) const fn kind(self) -> Kind {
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
pub(super) fn count(seconds: f32) -> usize {
    1 + (2.0 * (1.0 + seconds / 4.0).log2()).round() as usize
}

/// The second at which a mark appears: the same law, read backwards.
pub(super) fn born(nth: usize) -> f32 {
    if nth == 0 { 0.0 } else { 4.0 * (((nth as f32 - 0.5) / 2.0).exp2() - 1.0) }
}

/// The widest a turn may be: sixteen times longer is twice as wide, and two hours are 520 points.
pub fn reach(seconds: f32) -> f32 {
    520.0 * (seconds.max(1.0) / 7200.0).powf(0.25)
}

impl Step {
    pub(super) fn marks(self, index: usize) -> impl Iterator<Item = Mark> {
        let count = if self.kind == Kind::Wait && self.end == End::Open { 1 } else { count(self.seconds) };
        (0..count).map(move |nth| {
            let to = if nth + 1 == count { self.seconds } else { born(nth + 1) };
            // An edit climbs as it is written.
            let written = if self.kind == Kind::Edit && self.seconds > 0.0 { to / self.seconds } else { 1.0 };
            self.mark(index, born(nth), to, self.lines * written)
        })
    }

    /// What stands for it between two of its seconds.
    pub(super) fn mark(self, step: usize, from: f32, to: f32, lines: f32) -> Mark {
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
