//! The sign of an agent at work: the last marks of the wave of its turn.

use crate::{
    motion::glide,
    theme::Theme,
    wave::{self, End, FEW, SIGN},
};
use api::{
    Time,
    steps::{Kind, Step},
    threads::Thread,
};
use egui::{Id, Pos2, Rect, Ui, pos2, vec2};

/// The room it takes.
pub const WIDTH: f32 = FEW as f32 * SIGN.pitch() - SIGN.gap;
/// A silence this long between two steps, in seconds, is a thought.
const PAUSE: f32 = 0.5;

/// Draws it to the left of a point, and again at the next second.
pub fn show(ui: &Ui, theme: &Theme, thread: &Thread, known: &[Step], right: Pos2) {
    let began = thread.running_since.unwrap_or(thread.updated_at);
    let mut steps = since(began, Time::now(), known);
    steps.retain(|step| step.kind != wave::Kind::Wait);
    let (marks, scale) = (wave::marks(&steps), SIGN.on(ui.pixels_per_point()));
    let mut bars = wave::sign(&marks[marks.len().saturating_sub(FEW)..], scale);
    // A new mark pushes the others to its left.
    let count = marks.len() as f32;
    let behind = (count - glide(ui.ctx(), Id::unique(("sign", thread.id)), count)).clamp(0.0, 1.0) * scale.pitch();
    bars.iter_mut().for_each(|bar| bar.x += behind);
    let width = bars.len() as f32 * scale.pitch() - scale.gap;
    let from = pos2(right.x - width, right.y - SIGN.height / 2.0);
    let whole = FEW as f32 * scale.pitch() - scale.gap;
    let clip = Rect::from_min_max(pos2(right.x - whole, from.y), pos2(right.x, from.y + SIGN.height)).expand(1.0);
    let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    let look = wave::Look { lit: 1.0, step: None, still: behind == 0.0 };
    wave::paint(&painter, theme, Rect::from_min_size(from, vec2(width, SIGN.height)), &bars, look);
    ui.ctx().request_repaint_after_secs(1.0);
}

/// What was done since a turn began, with the thoughts nobody wrote down.
fn since(began: Time, now: Time, known: &[Step]) -> Vec<wave::Step> {
    let seconds = |at: Time| (at.0 - began.0).max(0) as f32 / 1000.0;
    let thought =
        |start: f32, to: f32, end| wave::Step { kind: wave::Kind::Think, start, seconds: to - start, lines: 0.0, end };
    let mut known: Vec<_> = known.iter().filter(|step| step.started_at >= began).collect();
    known.sort_by_key(|step| step.started_at);
    let (mut steps, mut last) = (Vec::new(), 0.0_f32);
    for (place, step) in known.iter().enumerate() {
        let (start, end) = (seconds(step.started_at), seconds(step.finished_at.unwrap_or(now)));
        if start - last > PAUSE {
            steps.push(thought(last, start, End::Done));
        }
        let mended = |later: &&Step| later.kind == Kind::Run && later.finished_at.is_some() && !later.failed;
        let how = match (step.finished_at, step.failed) {
            (None, _) => End::Open,
            (Some(_), false) => End::Done,
            (Some(_), true) if known[place + 1..].iter().any(mended) => End::Repaired,
            (Some(_), true) => End::Failed,
        };
        steps.push(wave::Step {
            kind: kind(step.kind),
            start,
            seconds: end - start,
            lines: step.lines as f32,
            end: how,
        });
        last = last.max(end);
    }
    if seconds(now) - last > PAUSE || steps.is_empty() {
        steps.push(thought(last, seconds(now), End::Open));
    }
    steps
}

fn kind(kind: Kind) -> wave::Kind {
    match kind {
        Kind::Think => wave::Kind::Think,
        Kind::Read => wave::Kind::Read,
        Kind::Edit => wave::Kind::Edit,
        Kind::Run => wave::Kind::Run,
        Kind::Wait => wave::Kind::Wait,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::MessageId;

    #[test]
    fn a_silence_is_a_thought_and_a_failure_is_mended_by_what_follows() {
        let step = |kind, from: i64, to: i64, failed| Step {
            message_id: MessageId::new(),
            part_index: 0,
            kind,
            started_at: Time(from * 1000),
            finished_at: (to > 0).then_some(Time(to * 1000)),
            lines: 3,
            failed,
        };
        let known = [
            step(Kind::Run, 104, 106, true),
            step(Kind::Run, 1, 2, true),
            step(Kind::Edit, 106, 0, false),
            step(Kind::Read, 102, 103, false),
        ];
        let told = since(Time(100_000), Time(110_000), &known);
        let said: Vec<_> = told.iter().map(|step| (step.kind, step.start, step.seconds, step.end)).collect();
        assert_eq!(
            said,
            [
                (wave::Kind::Think, 0.0, 2.0, End::Done),
                (wave::Kind::Read, 2.0, 1.0, End::Done),
                (wave::Kind::Think, 3.0, 1.0, End::Done),
                (wave::Kind::Run, 4.0, 2.0, End::Failed),
                (wave::Kind::Edit, 6.0, 4.0, End::Open),
            ],
            "what an older turn did is not in it"
        );
    }
}
