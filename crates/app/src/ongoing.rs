//! What goes on beside the answer: the subagents a conversation waits for, above its box, and at the head of the box what
//! its agent set itself to do.

use crate::{
    app::{Order, View},
    panel::{Surface, Wish, tasks},
    sheet::{Look, Setter, Sheet, Sign, meta},
    store::{Conversation, News},
    team::State,
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    ThreadId,
    activity::{Activity, ActivityKind, Course, CourseStatus},
    team::{MemberParams, StopTeam},
    threads::TaskStatus,
};
use egui::{Align2, Color32, Galley, Id, Rect, Ui, pos2, vec2};
use std::sync::Arc;

const TALL: f32 = 34.0;
const LINE: f32 = 36.0;
/// How many agents show their mark.
const MARKS: usize = 5;

const WAITS: Text = Text("Waiting on {} subagents", "En attente de {} sous-agents");
const WAITS_ONE: Text = Text("Waiting on a subagent", "En attente d'un sous-agent");
const SEE: Text = Text("View subagents", "Voir les sous-agents");
const STOP: Text = Text("Stop subagents", "Arrêter les sous-agents");
const GOAL: Text = Text("Goal", "Objectif");
const LOOP: Text = Text("Loop", "Boucle");
const NEXT: Text = Text("Waiting for next task", "En attente de la prochaine tâche");
const ALL: Text = Text("All tasks completed", "Toutes les tâches sont terminées");
const TASKS: Text = Text("{} tasks", "{} tâches");

/// Draws the subagents at work on what is below. Says how much room they take.
pub fn team(ui: &Ui, view: &View, open: &Conversation, below: Rect, orders: &mut Vec<Order>) -> f32 {
    let (set, width) = (view.set, below.width());
    let members = open.team.iter().flat_map(|team| &team.members);
    let busy: Vec<_> = members.filter(|member| matches!(member.state, State::Works | State::Waits)).collect();
    let Some(since) = busy.iter().map(|member| member.from.unwrap_or(member.created)).min_by_key(|at| at.0) else {
        return 0.0;
    };
    let waits = if busy.len() == 1 { set.words.say(WAITS_ONE).into() } else { set.words.fill(WAITS, busy.len()) };
    let said = meta(set, waits, set.theme.muted);
    let marks = busy.len().min(MARKS) as f32 * 18.0;
    let end = 26.0 + marks + said.size().x + 90.0;
    let see = Order::Panel(Wish::Show(Surface::Agents));

    let mut sheet = Sheet::default();
    let middle = TALL / 2.0;
    sheet.press(
        Rect::from_min_size(pos2(0.0, 2.0), vec2(end, TALL - 4.0)),
        set.words.say(SEE),
        Look::Bare,
        see.clone(),
    );
    sheet.spin(pos2(14.0, middle));
    for (nth, member) in busy.iter().take(MARKS).enumerate() {
        let agent = view.store.agent(&member.provider).into();
        sheet.sign(pos2(34.0 + nth as f32 * 18.0, middle), Sign::Agent(member.provider.clone(), agent));
    }
    let left = 26.0 + marks;
    let clock = pos2(left + said.size().x + 10.0, middle);
    say(&mut sheet, left, middle, said);
    sheet.clock(set, Align2::LEFT_CENTER, clock, since, false);
    let right = action(&mut sheet, set, width, (icon::SQUARE, set.words.say(STOP)), stop(view, open, &busy));
    if right - 180.0 > end {
        action(&mut sheet, set, right, (icon::CREW, set.words.say(SEE)), see);
    }
    sheet.draw(ui, Id::unique("ongoing"), pos2(below.left(), below.top() - TALL - 2.0), orders);
    TALL + 2.0
}

/// Stops the subagents of a conversation, and no others of the same team.
fn stop(view: &View, open: &Conversation, busy: &[&crate::team::Member]) -> Order {
    let thread_id = view.store.root(open.thread);
    let whole = thread_id == open.thread;
    let agents: Vec<_> = if whole { vec![None] } else { busy.iter().map(|member| Some(member.thread)).collect() };
    Order::link(move |link| {
        for agent_id in agents.clone() {
            link.ask::<StopTeam>(MemberParams { thread_id, agent_id }, |answer| {
                News::or_refused(answer, |_| News::Done)
            });
        }
    })
}

/// A button with an icon before its words, whose right end is at `right`. Returns its left one.
fn action(sheet: &mut Sheet, set: &Setter, right: f32, (mark, name): (char, &'static str), order: Order) -> f32 {
    let ink = set.theme.muted;
    let said = meta(set, name, ink);
    let size = vec2(said.size().x + 38.0, TALL - 4.0);
    let place = Rect::from_min_size(pos2(right - size.x, 2.0), size);
    sheet.press(place, name, Look::Bare, order);
    sheet.mark(Align2::CENTER_CENTER, pos2(place.left() + 16.0, TALL / 2.0), set.icon(mark, 14.0, ink));
    sheet.mark(Align2::LEFT_CENTER, pos2(place.left() + 28.0, TALL / 2.0), said);
    place.left() - 4.0
}

/// The goal, what is done again and the tasks, each on a line, and the place of the one that unfolds the tasks.
pub fn head(set: &Setter, thread: ThreadId, activity: &Activity, unfolded: bool, width: f32) -> (Sheet, Option<Rect>) {
    let mut sheet = Sheet::default();
    if let Some(goal) = activity.goal.as_ref().filter(|goal| !goal.dismissed) {
        course(&mut sheet, set, thread, (ActivityKind::Goal, &goal.objective, &goal.course), width);
    }
    if let Some(again) = &activity.r#loop {
        course(&mut sheet, set, thread, (ActivityKind::Loop, &again.prompt, &again.course), width);
    }
    let all = &activity.tasks;
    let folds = (!all.is_empty() && !activity.tasks_dismissed).then(|| {
        let (theme, top) = (set.theme, sheet.size.y);
        let done = all.iter().filter(|task| task.status == TaskStatus::Completed).count();
        let now = all.iter().find(|task| task.status == TaskStatus::InProgress).map(|task| &*task.text);
        let now = now.unwrap_or(set.words.say(if done == all.len() { ALL } else { NEXT }));
        let count = meta(set, set.words.fill(TASKS, format!("{done}/{}", all.len())), theme.muted);
        let mark = if unfolded { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
        let right = line(&mut sheet, set, (icon::LIST_CHECKS, None, now), (width, 44.0 + count.size().x));
        sheet.mark(Align2::CENTER_CENTER, pos2(width - 24.0, top + LINE / 2.0), set.icon(mark, 14.0, theme.muted));
        say(&mut sheet, right, top + LINE / 2.0, count);
        let bar = Rect::from_min_size(pos2(14.0, top + LINE - 2.0), vec2(width - 28.0, 2.0));
        sheet.fill(bar, 1, theme.border, Color32::TRANSPARENT);
        let share = bar.width() * done as f32 / all.len() as f32;
        sheet.fill(bar.with_max_x(bar.left() + share), 1, theme.accent, Color32::TRANSPARENT);
        for task in all.iter().filter(|_| unfolded) {
            let state = match task.status {
                TaskStatus::Pending => (icon::CIRCLE, theme.faint),
                TaskStatus::InProgress => (icon::CIRCLE_DASHED, theme.accent),
                TaskStatus::Completed => (icon::CIRCLE_CHECK, theme.success),
            };
            let middle = sheet.size.y + 14.0;
            sheet.mark(Align2::CENTER_CENTER, pos2(22.0, middle), set.icon(state.0, 14.0, state.1));
            let format = Theme::text(Face::Text, TEXT_META, theme.foreground);
            say(&mut sheet, 39.0, middle, set.line(&task.text, format, width - 56.0));
            sheet.size.y = middle + 14.0;
        }
        Rect::from_min_size(pos2(6.0, top + 2.0), vec2(width - 12.0, LINE - 6.0))
    });
    (sheet, folds)
}

/// A goal or a loop: what it is about, how it stands, and what the person can have it do.
fn course(
    sheet: &mut Sheet,
    set: &Setter,
    thread: ThreadId,
    (kind, about, course): (ActivityKind, &str, &Course),
    width: f32,
) {
    let (mark, name) = match kind {
        ActivityKind::Goal => (icon::CIRCLE_CHECK, GOAL),
        ActivityKind::Loop => (icon::AGAIN, LOOP),
    };
    let ways = tasks::controls(set.words, thread, kind, course.status);
    let (stands, ink) = match course.status {
        CourseStatus::Active => (set.words.iterations(course.iterations.max(1)), set.theme.accent_text),
        CourseStatus::Paused => (set.words.paused().into(), set.theme.muted),
        CourseStatus::Complete => (set.words.done.into(), set.theme.success),
    };
    let stands = meta(set, stands, ink);
    let middle = sheet.size.y + LINE / 2.0;
    let room = 20.0 + stands.size().x + ways.len() as f32 * 30.0;
    let right = line(sheet, set, (mark, Some(set.words.say(name)), about), (width, room));
    say(sheet, right, middle, stands);
    for (nth, (mark, name, act)) in ways.into_iter().rev().enumerate() {
        sheet.tool(set, pos2(width - 24.0 - nth as f32 * 30.0, middle), mark, name, act);
    }
}

/// Words from this point on, which are read aloud too: a mark is not.
fn say(sheet: &mut Sheet, left: f32, middle: f32, said: Arc<Galley>) {
    sheet.text(pos2(left, middle - said.size().y / 2.0), said);
}

/// A line that leaves some room at its end. Says where that room begins.
fn line(
    sheet: &mut Sheet,
    set: &Setter,
    (mark, name, about): (char, Option<&str>, &str),
    (width, room): (f32, f32),
) -> f32 {
    let (theme, top) = (set.theme, sheet.size.y);
    let (middle, mut left, right) = (top + LINE / 2.0, 39.0, width - 14.0 - room);
    sheet.mark(Align2::CENTER_CENTER, pos2(22.0, middle), set.icon(mark, 15.0, theme.muted));
    if let Some(name) = name {
        let name = set.line(name, Theme::text(Face::Title, TEXT_META, theme.foreground), f32::INFINITY);
        let from = pos2(left, middle);
        left += name.size().x + 8.0;
        say(sheet, from.x, from.y, name);
    }
    let about = set.line(about, Theme::text(Face::Text, TEXT_META, theme.foreground), right - left - 12.0);
    say(sheet, left, middle, about);
    sheet.size = vec2(width, top + LINE);
    right
}
