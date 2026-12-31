//! The line of a turn as the way to its steps: how long it worked opens what it did, in its place over the answer. And
//! what the line says besides: how its mochi looked back at it.

use super::{GAP, IN, Scene, folded::Under, foot::DOT, spent};
use crate::{
    app::Order,
    edits,
    panel::{Surface, Wish},
    runs::{self, Fold},
    sheet::{Look, Sheet, meta},
    store::Message,
    texts::{MEMORY_FAILED, SHOW_STEPS, Text},
    theme::icon,
    tool,
    words::Words,
};
use api::{
    Time, TurnId,
    messages::Part,
    mochis::{Pass, PassStatus},
    threads::Phase,
    turns::{Turn, TurnStatus},
};
use egui::{Align2, Pos2, Rect, pos2, vec2};

const HIDE_STEPS: Text = Text("Hide the steps", "Masquer les étapes");
const WORKING: Text = Text("Working for", "Travaille depuis");
const IN_ALL: Text = Text("in total", "au total");
const REMEMBERS: Text = Text("Updating its memory", "Met à jour sa mémoire");
const REMEMBERED: Text = Text("Memory updated", "Mémoire mise à jour");
const UNCHANGED: Text = Text("Memory checked, nothing to change", "Mémoire relue, rien à changer");
/// Half the height of what is pressed on a line.
const HALF: f32 = 14.0;

/// What a press on the line does, which is also its name when there is no time to say.
pub(super) const fn does(words: &Words, is_open: bool) -> &'static str {
    words.say(if is_open { HIDE_STEPS } else { SHOW_STEPS })
}

/// Makes the words of a line, which end there, the button that opens the steps of a turn. Says where it ends.
pub(super) fn opener(
    scene: &Scene,
    sheet: &mut Sheet,
    turn: TurnId,
    (at, right): (Pos2, f32),
    name: &str,
    is_open: bool,
) -> f32 {
    let Scene { set, open, .. } = *scene;
    let place = Rect::from_min_max(pos2(at.x - 6.0, at.y - HALF), pos2(right + 20.0, at.y + HALF));
    sheet.press(place, name, Look::Bare, Order::Fold(Fold::Steps(turn)));
    let its = open.messages.iter().filter(|message| message.head.turn_id == turn);
    let did = open.turns.iter().find(|known| known.id == turn).and_then(|known| match known.finished_at {
        Some(_) => runs::did(set.words, its),
        None => spent::alone(scene, known),
    });
    let does = does(set.words, is_open);
    sheet.hint(&[Some(does.into()), did].into_iter().flatten().collect::<Vec<String>>().join(" · "));
    let mark = set.icon(if is_open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 12.0, set.theme.muted);
    sheet.mark(Align2::CENTER_CENTER, pos2(right + 9.0, at.y), mark);
    place.right()
}

/// Whether something else on screen says that the agent is at work: a call that runs, or the card of what waits.
fn is_said(scene: &Scene, turn: TurnId) -> bool {
    let Scene { store, open, shapes, .. } = *scene;
    let runs = |(item, message): (usize, &Message)| {
        let calls = message.parts.iter().enumerate();
        let mut calls = calls.filter(|(_, part)| matches!(part, Part::Tool(call) if tool::runs(call)));
        calls.any(|(part, _)| shapes.draws(open, item, part))
    };
    let mut its = open.messages.iter().enumerate().filter(|(_, message)| message.head.turn_id == turn);
    store.requests.iter().any(|asked| asked.thread() == open.thread) || its.any(runs)
}

/// What a turn at work is at, under all that was said: since when, or what opens its steps while it waits for the person.
pub(super) fn at_work(scene: &Scene, phase: Option<&str>, sheet: &mut Sheet) {
    let Scene { set, open, store, width, .. } = *scene;
    let Some(running) = open.running().filter(|turn| turn.started_at.is_some()) else { return };
    let turn = running.id;
    // The card of a key says it all while it waits.
    let waits = open.waits() || store.secrets.iter().any(|asked| asked.thread_id == open.thread);
    let steps = scene.shapes.under(turn).and_then(|under| under.steps);
    // Of a turn that shows its work, this line alone says what it changed.
    let changed = scene.shapes.works(turn) && edits::of(scene, turn).last.is_some();
    // There it stands from the first word on: it would come and go with each call.
    if steps.is_none() && !changed && (waits || !scene.shapes.works(turn) && is_said(scene, turn)) {
        return;
    }
    let at = pos2(IN, sheet.size.y + 10.0);
    let progress = store.thread(open.thread).and_then(|thread| thread.progress.as_ref());
    let compacts = progress.is_some_and(|progress| progress.phase == Phase::Compacting);
    let mut right = at.x;
    if !waits {
        right = clock(scene, running, phase, at, sheet);
    }
    if let Some(is_open) = steps {
        let mut from = at;
        let mut name = set.words.say(WORKING);
        if waits || compacts {
            // With no time to say, or with one that is of something else, the button names itself.
            name = does(set.words, is_open);
            from.x = if waits { right } else { right + 16.0 };
            let said = meta(set, name, set.theme.muted);
            right = from.x + said.size().x;
            sheet.mark(Align2::LEFT_CENTER, from, said);
        }
        right = opener(scene, sheet, turn, (from, right), name, is_open);
    }
    if let Some(waited) = spent::waited(scene, running).filter(|_| !waits && !compacts) {
        let said = meta(set, format!("{DOT}{waited}"), set.theme.muted);
        let left = right;
        right += said.size().x;
        sheet.note(pos2(left, at.y - said.size().y / 2.0), said);
    }
    if steps.is_some() || changed {
        changes(scene, sheet, turn, (right, at.y));
    }
    sheet.size = vec2(width, sheet.size.y.max(at.y + 10.0) + GAP);
}

/// What a turn is at and since when, on a clock that goes on: without the time it stood on the person, and with what its
/// request had been worked on before it. Says where that ends.
fn clock(scene: &Scene, turn: &Turn, phase: Option<&str>, at: Pos2, sheet: &mut Sheet) -> f32 {
    let (set, words) = (scene.set, scene.set.words);
    let said = meta(set, phase.unwrap_or(words.say(WORKING)), set.theme.muted);
    // What a phase is about is this turn alone.
    let before = spent::before(scene, turn).filter(|_| phase.is_none());
    let by = spent::stood(scene, turn).cast_signed() - before.unwrap_or_default().cast_signed();
    let from = Time(turn.started_at.map_or(0, |from| from.0) + by);
    let since = at.x + said.size().x + 4.0;
    sheet.mark(Align2::LEFT_CENTER, at, said);
    sheet.clock(set, Align2::LEFT_CENTER, pos2(since, at.y), from, false);
    let spent = (Time::now().0 - from.0) as f32 / 1000.0;
    let right = since + meta(set, words.lasted(spent), set.theme.muted).size().x;
    if before.is_none() {
        return right;
    }
    let total = meta(set, words.say(IN_ALL), set.theme.muted);
    // The digits of a clock are drawn a little wider than words of their size.
    let left = right + 5.5;
    let end = left + total.size().x;
    sheet.mark(Align2::LEFT_CENTER, pos2(left, at.y), total);
    end
}

/// What it changed so far, on the line that stands for the steps that did it, and under it the files a person wants to
/// see.
fn changes(scene: &Scene, sheet: &mut Sheet, turn: TurnId, (left, middle): (f32, f32)) {
    let edits = edits::of(scene, turn);
    if edits.last.is_none() || !scene.shapes.tells_changes(turn) {
        return;
    }
    edits::counted(scene, sheet, turn, &edits.files, (left + 8.0, middle));
    edits::whole(scene, sheet, turn, &edits.files, (scene.width, middle));
    let files = scene.shapes.files(|| edits::files(scene, turn, &edits.files, scene.width));
    if files.size.y > 0.0 {
        sheet.part(files, vec2(0.0, middle + HALF));
    }
}

/// Whether what a mochi made of its memory is news: it is at it, or could not.
pub(super) fn is_news(under: &Under) -> bool {
    under.pass.as_ref().is_some_and(|pass| matches!(pass.status, PassStatus::Running | PassStatus::Error))
}

/// That, as a way to the desk of the mochi. Says where it ends.
pub(super) fn memory(scene: &Scene, sheet: &mut Sheet, at: Pos2, pass: &Pass) -> f32 {
    let set = scene.set;
    let (said, ink) = match pass.status {
        PassStatus::Running => (REMEMBERS, set.theme.muted),
        PassStatus::Done => (REMEMBERED, set.theme.muted),
        PassStatus::Unchanged => (UNCHANGED, set.theme.muted),
        PassStatus::Error => (MEMORY_FAILED, set.theme.danger),
    };
    let name = set.words.say(said);
    let summary = pass.summary.as_deref().filter(|_| pass.status != PassStatus::Running);
    let said = meta(set, name, ink);
    let place = Rect::from_min_max(pos2(at.x - 4.0, at.y - HALF), pos2(at.x + said.size().x + 4.0, at.y + HALF));
    sheet.press(place, name, Look::Bare, Order::Panel(Wish::Show(Surface::Desk)));
    sheet.hint(&[Some(name), summary].into_iter().flatten().collect::<Vec<_>>().join(" · "));
    sheet.mark(Align2::LEFT_CENTER, at, said);
    place.right()
}

/// Whether a turn ended before its time.
pub(super) const fn is_cut(status: TurnStatus) -> bool {
    matches!(status, TurnStatus::Error | TurnStatus::Stopped)
}
