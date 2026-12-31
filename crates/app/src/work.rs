//! What an agent did in a turn, from what its messages say: the steps of a wave, and the part each one comes from.

use crate::{
    store::Message,
    wave::{self, End, Kind, Mark, Step},
};
use api::{
    MessageId, Time,
    messages::{Part, Thinking, Tool},
    steps,
    turns::TurnStatus,
};

/// A silence longer than this between two steps is a thought.
const THOUGHT: f32 = 1.0;

/// The part of a message a step comes from.
pub type Source = (MessageId, usize);

#[derive(Clone, Debug, Default)]
pub struct Work {
    pub steps: Vec<Step>,
    /// None for a thought nobody wrote down, and for the end of a turn that was cut.
    pub from: Vec<Option<Source>>,
    pub marks: Vec<Mark>,
    /// Since the turn began.
    pub seconds: f32,
    pub live: bool,
}

/// From when to when a turn went, and whether it went to its end.
#[derive(Clone, Copy, Debug)]
pub struct Course {
    pub from: Time,
    pub to: Option<Time>,
    pub cut: bool,
}

impl Course {
    pub fn of(status: TurnStatus, from: Time, to: Option<Time>) -> Self {
        let live = matches!(status, TurnStatus::Queued | TurnStatus::Running);
        let cut = matches!(status, TurnStatus::Stopped | TurnStatus::Error);
        Self { from, to: if live { None } else { to.or(Some(from)) }, cut }
    }

    /// Of a turn of which only the messages are known.
    pub fn of_messages(messages: &[&Message]) -> Option<Self> {
        let from = messages.first()?.head.created_at;
        let steps = messages.iter().flat_map(|message| message.parts.iter());
        let ends = steps.filter_map(|part| steps::Step::of(messages[0].head.id, 0, part)?.finished_at);
        let to = ends.chain(messages.iter().map(|message| message.head.created_at)).max_by_key(|at| at.0);
        Some(Self { from, to, cut: false })
    }
}

/// The steps some parts say. One of an old conversation has no time: it stands right after the one before it.
pub fn said<'a>(parts: impl Iterator<Item = (Source, &'a Part)>, from: Time) -> Vec<steps::Step> {
    let mut last = from;
    let step = |((message, index), part): (Source, &Part)| {
        let step =
            steps::Step::of(message, index, part).or_else(|| steps::Step::of(message, index, &timed(part, last)?));
        last = step.and_then(|step| step.finished_at).unwrap_or(last);
        step
    };
    parts.filter_map(step).collect()
}

/// A part without a time, as if it had taken none.
fn timed(part: &Part, at: Time) -> Option<Part> {
    let (started_at, finished_at) = (Some(at), Some(at));
    match part {
        Part::Tool(Tool { deed, lines, status, .. }) => Some(Part::Tool(Tool {
            deed: *deed,
            lines: *lines,
            status: *status,
            started_at,
            finished_at,
            ..Tool::default()
        })),
        Part::Thinking(_) => {
            let finished_at = Some(finished_at);
            Some(Part::Thinking(Thinking { started_at, finished_at, ..Thinking::default() }))
        }
        _ => None,
    }
}

impl Work {
    pub fn of(mut said: Vec<steps::Step>, course: Course, now: Time) -> Self {
        said.sort_by_key(|step| step.started_at.0);
        let end = course.to.unwrap_or(now);
        let since = |at: Time| (at.0.min(end.0) - course.from.0).max(0) as f32 / 1000.0;
        let mut work = Self { seconds: since(end), live: course.to.is_none(), ..Self::default() };
        let waits: Vec<_> = said.iter().filter(|step| step.kind == steps::Kind::Wait).copied().collect();
        for step in &said {
            work.add(step, &waits, since);
        }
        // Waits are cut out of calls, and what is left of a call may start after them.
        let mut order: Vec<_> = work.steps.drain(..).zip(work.from.drain(..)).collect();
        order.sort_by(|(a, _), (b, _)| a.start.total_cmp(&b.start));
        for (step, from) in order {
            work.think(step.start);
            if step.kind == Kind::Think && work.steps.last().is_some_and(|last| last.kind == Kind::Think) {
                let start = work.steps.pop().map_or(step.start, |last| last.start);
                let from = from.or(work.from.pop().flatten());
                work.push(Step { start, seconds: step.start + step.seconds - start, ..step }, from);
            } else {
                work.push(step, from);
            }
        }
        work.close(course.cut);
        work.marks = wave::marks(&work.steps);
        work
    }

    fn push(&mut self, step: Step, from: Option<Source>) {
        self.steps.push(step);
        self.from.push(from);
    }

    /// One thing that was done, without the time its agent waited for the person.
    fn add(&mut self, said: &steps::Step, waits: &[steps::Step], since: impl Fn(Time) -> f32) {
        let kind = match said.kind {
            steps::Kind::Think => Kind::Think,
            steps::Kind::Read => Kind::Read,
            steps::Kind::Edit => Kind::Edit,
            steps::Kind::Run => Kind::Run,
            steps::Kind::Wait => Kind::Wait,
        };
        let open = said.finished_at.is_none() && self.live;
        let end = match (open, said.failed) {
            (true, _) => End::Open,
            (false, true) => End::Failed,
            (false, false) => End::Done,
        };
        let (mut start, to) = (since(said.started_at), said.finished_at.map_or(self.seconds, &since));
        let from = Some((said.message_id, said.part_index));
        for wait in waits.iter().filter(|_| kind != Kind::Wait) {
            let until = since(wait.started_at);
            if until >= to || wait.finished_at.is_some_and(|end| since(end) <= start) {
                continue;
            }
            // An agent asks as soon as it calls: what came before the question is nothing.
            if until - start >= THOUGHT {
                self.push(Step { kind, start, seconds: until - start, lines: 0.0, end: End::Done }, from);
            }
            match wait.finished_at {
                Some(end) => start = since(end).min(to),
                None if open => return,
                None => start = to,
            }
        }
        self.push(Step { kind, start, seconds: (to - start).max(0.0), lines: said.lines as f32, end }, from);
    }

    /// What was silence until then was a thought.
    fn think(&mut self, until: f32) {
        let end = self.steps.iter().map(|step| step.start + step.seconds).fold(0.0, f32::max);
        if until - end >= THOUGHT {
            self.push(Step { kind: Kind::Think, start: end, seconds: until - end, lines: 0.0, end: End::Done }, None);
        }
    }

    /// Its last step goes on, or a failure ends it. A command that failed is repaired once a later one went well.
    fn close(&mut self, cut: bool) {
        let idle = self.steps.iter().all(|step| step.end != End::Open);
        if idle {
            self.think(self.seconds);
        }
        if self.live && idle {
            match self.steps.last_mut().filter(|last| last.kind == Kind::Think) {
                Some(last) => last.end = End::Open,
                None => {
                    let start = self.seconds;
                    self.push(Step { kind: Kind::Think, start, seconds: 0.0, lines: 0.0, end: End::Open }, None);
                }
            }
        }
        let well = self.steps.iter().rposition(|step| step.kind == Kind::Run && step.end == End::Done).unwrap_or(0);
        for step in self.steps[..well].iter_mut().filter(|step| step.kind == Kind::Run && step.end == End::Failed) {
            step.end = End::Repaired;
        }
        if cut {
            let start = self.seconds;
            self.push(Step { kind: Kind::Run, start, seconds: 0.0, lines: 0.0, end: End::Failed }, None);
        } else if self.steps.is_empty() {
            // One that answered at once still has its mark.
            let seconds = self.seconds;
            self.push(Step { kind: Kind::Think, start: 0.0, seconds, lines: 0.0, end: End::Done }, None);
        }
    }

    /// The step at work, or the last one.
    pub fn now(&self) -> Option<usize> {
        self.steps.iter().rposition(|step| step.end == End::Open).or(self.steps.len().checked_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steps::Kind as Does;

    fn step(kind: Does, from: i64, to: Option<i64>) -> steps::Step {
        let (started_at, finished_at) = (Time(from * 1000), to.map(|to| Time(to * 1000)));
        steps::Step {
            message_id: MessageId::new(),
            part_index: 0,
            kind,
            started_at,
            finished_at,
            lines: 3,
            failed: false,
        }
    }

    fn seen(said: &[steps::Step], to: Option<i64>, cut: bool) -> Vec<(Kind, f32, f32, End)> {
        let course = Course { from: Time(0), to: to.map(|to| Time(to * 1000)), cut };
        let work = Work::of(said.to_vec(), course, Time(100_000));
        assert_eq!(work.steps.len(), work.from.len());
        work.steps.iter().map(|step| (step.kind, step.start, step.seconds, step.end)).collect()
    }

    #[test]
    fn what_is_silent_between_two_steps_is_a_thought() {
        let said = [step(Does::Read, 4, Some(5)), step(Does::Think, 7, Some(9)), step(Does::Edit, 9, Some(12))];
        let done = [
            (Kind::Think, 0.0, 4.0, End::Done),
            (Kind::Read, 4.0, 1.0, End::Done),
            (Kind::Think, 5.0, 4.0, End::Done),
            (Kind::Edit, 9.0, 3.0, End::Done),
        ];
        assert_eq!(seen(&said, Some(12), false), done);
        let live = seen(&said, None, false);
        assert_eq!(live[4], (Kind::Think, 12.0, 88.0, End::Open), "it thinks now");
    }

    #[test]
    fn a_wait_is_taken_out_of_the_call_that_waited() {
        let asked = [step(Does::Run, 2, Some(30)), step(Does::Wait, 2, Some(20))];
        let both = [
            (Kind::Think, 0.0, 2.0, End::Done),
            (Kind::Wait, 2.0, 18.0, End::Done),
            (Kind::Run, 20.0, 10.0, End::Done),
        ];
        assert_eq!(seen(&asked, Some(30), false), both);
        let midway = [step(Does::Run, 0, Some(30)), step(Does::Wait, 10, Some(20))];
        let kinds: Vec<_> = seen(&midway, Some(30), false).into_iter().map(|(kind, start, ..)| (kind, start)).collect();
        assert_eq!(kinds, [(Kind::Run, 0.0), (Kind::Wait, 10.0), (Kind::Run, 20.0)]);
        // Nothing runs while the person has not answered.
        let waits = [step(Does::Run, 0, None), step(Does::Wait, 0, None)];
        assert_eq!(seen(&waits, None, false), [(Kind::Wait, 0.0, 100.0, End::Open)]);
    }

    #[test]
    fn a_failure_is_repaired_by_what_went_well_after_it() {
        let failed = |from| steps::Step { failed: true, ..step(Does::Run, from, Some(from + 1)) };
        let ends = |said: &[steps::Step], cut| -> Vec<End> {
            seen(said, Some(9), cut).into_iter().filter(|(kind, ..)| *kind == Kind::Run).map(|(.., end)| end).collect()
        };
        assert_eq!(ends(&[failed(0), step(Does::Run, 1, Some(9))], false), [End::Repaired, End::Done]);
        assert_eq!(ends(&[step(Does::Run, 0, Some(8)), failed(8)], false), [End::Done, End::Failed]);
        assert_eq!(ends(&[step(Does::Run, 0, Some(9))], true), [End::Done, End::Failed], "it was cut");
    }

    #[test]
    fn a_part_without_a_time_stands_after_the_one_before_it() {
        let call = Tool { deed: Some(steps::Deed::Read), ..Tool::default() };
        let old = Part::Tool(call.clone());
        let timed = Part::Tool(Tool { started_at: Some(Time(5)), finished_at: Some(Time(9)), ..call });
        let parts = [&old, &timed, &old].into_iter().map(|part| ((MessageId::new(), 0), part));
        assert_eq!(said(parts, Time(2)).iter().map(|step| step.started_at.0).collect::<Vec<_>>(), [2, 5, 9]);
    }
}
