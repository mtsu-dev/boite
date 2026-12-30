//! What the agent goes on with by itself: its goal and its loop, each over one line on how it stands.

use super::{control, controls};
use crate::{
    app::{Order, View},
    ongoing::{self, BLOCKED, GOAL, LOOP},
    panel::{
        Wish,
        page::{END, INSET, Rows, step},
    },
    sheet::{Look, Sheet, meta},
    store::Conversation,
    texts::Text,
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::activity::{ActivityKind, Course, CourseStatus};
use egui::{
    Align2, Color32, Pos2, Rect, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};

const GOAL_AND_LOOP: Text = Text("Goal and loop", "Objectif et boucle");
const NO_GOAL: Text = Text(
    "No goal and no loop on this conversation: /goal sets an objective, /loop repeats a prompt",
    "Aucun objectif ni boucle sur cette conversation\u{a0}: /goal fixe un objectif, /loop répète une consigne",
);
const NEXT_RUN: Text = Text("Next run {}", "Prochain passage {}");
/// Where its words begin.
const LEFT: f32 = INSET - 3.0;
/// How many lines of a long one show until a person opens it.
const LINES: usize = 3;

pub fn goals(rows: &mut Rows, view: &View, open: &Conversation) {
    let words = view.set.words;
    let stays = |kind| view.store.leaving != Some((open.thread, kind));
    let activity = &open.doing.activity;
    let goal = activity.goal.as_ref().filter(|_| stays(ActivityKind::Goal));
    let again = activity.r#loop.as_ref().filter(|_| stays(ActivityKind::Loop));
    let name = match (goal, again) {
        (Some(_), None) => GOAL,
        (None, Some(_)) => LOOP,
        _ => GOAL_AND_LOOP,
    };
    if !rows.part(words.say(name), "") {
        return;
    }
    if goal.is_none() && again.is_none() {
        rows.empty(words.say(NO_GOAL));
    }
    if let Some(goal) = goal {
        let waits = goal.blocked && !goal.retired && goal.course.status == CourseStatus::Paused;
        one(rows, view, open, (ActivityKind::Goal, &goal.objective, &goal.course), waits, None);
    }
    if let Some(again) = again {
        let next = again.next_run_at.map(|at| words.fill(NEXT_RUN, words.moment(at)));
        one(rows, view, open, (ActivityKind::Loop, &again.prompt, &again.course), false, next);
    }
}

/// One of them: its words, then how it stands, how often it went round or when it goes on.
fn one(
    rows: &mut Rows,
    view: &View,
    open: &Conversation,
    (kind, about, course): (ActivityKind, &str, &Course),
    waits: bool,
    next: Option<String>,
) {
    let (set, words, theme) = (view.set, view.set.words, view.set.theme);
    let mut sheet = Sheet::default();
    let (key, mark) = match kind {
        ActivityKind::Goal => ("goal", icon::TARGET),
        ActivityKind::Loop => ("loop", icon::REPEAT),
    };
    let width = rows.wide - LEFT - END;
    let is_whole = rows.is_flipped(key);
    let mut job = LayoutJob::single_section(about.into(), Theme::text(Face::Text, TEXT_BODY, theme.foreground));
    job.wrap = if is_whole {
        TextWrapping::wrap_at_width(width)
    } else {
        TextWrapping { max_width: width, max_rows: LINES, ..TextWrapping::default() }
    };
    let said = set.job(job);
    let place = Rect::from_min_size(pos2(LEFT, 4.0), vec2(width, said.size().y));
    if said.elided || is_whole {
        sheet.press(place, about, Look::Bare, Order::Panel(Wish::Flip(key.into())));
    }
    let first = said.rows.first().map_or(20.0, |row| row.height());
    sheet.mark(Align2::CENTER_CENTER, pos2(LEFT - 13.0, 4.0 + first / 2.0), set.icon(mark, 13.0, theme.muted));
    sheet.text(place.min, said);
    let middle = place.bottom() + 14.0;
    let (stands, ink) = ongoing::stands(kind, course.status, theme);
    let (stands, ink, ground) = match waits {
        true => (BLOCKED, theme.live, theme.live.gamma_multiply(0.16)),
        false => (stands, ink, theme.surface_2),
    };
    let stands = meta(set, words.say(stands), ink);
    let chip = Rect::from_min_size(pos2(LEFT, middle - 11.0), vec2(stands.size().x + 12.0, 22.0));
    sheet.fill(chip, RADIUS_SM, ground, Color32::TRANSPARENT);
    sheet.text(pos2(chip.left() + 6.0, middle - stands.size().y / 2.0), stands);
    let apart = step(set);
    let room = rows.wide - chip.right() - 16.0 - apart * controls(words, open, kind).len() as f32;
    let count = next.unwrap_or_else(|| words.iterations(course.iterations));
    let count = set.line(count, Theme::text(Face::Text, TEXT_META, theme.muted), room);
    sheet.note(pos2(chip.right() + 6.0, middle - count.size().y / 2.0), count);
    sheet.size.y = middle + 24.0;
    let mut tools = Sheet::default();
    for (nth, way) in controls(words, open, kind).into_iter().rev().enumerate() {
        let at = pos2(rows.wide - END - 11.0 - nth as f32 * apart, middle);
        control(&mut tools, set, at, way, (open.thread, kind == ActivityKind::Goal));
    }
    sheet.tools(set, Rect::from_min_size(Pos2::ZERO, vec2(rows.wide, sheet.size.y)), tools);
    rows.named(key, sheet);
}
