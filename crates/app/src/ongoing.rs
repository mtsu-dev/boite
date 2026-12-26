//! What goes on beside the answer: the subagents a conversation waits for, above its box, and at the head of the box what
//! its agent set itself to do.

use crate::{
    app::{Order, View},
    ask::Ask,
    panel::{Surface, Wish, tasks},
    sheet::{Look, Setter, Sheet, Sign, meta},
    store::{Conversation, News},
    team::State,
    texts::{DONE, PAUSED, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    ThreadId,
    activity::{ActivityKind, Course, CourseStatus, IterationStatus, Loop},
    team::{MemberParams, StopTeam},
    threads::{Task, TaskStatus},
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
const BLOCKED: Text = Text("Waiting for your answer", "Attend votre réponse");
const BLOCKED_HINT: Text = Text("Your next message resumes the goal.", "Votre prochain message relance l'objectif.");
const REPLY: Text = Text("Reply", "Répondre");
const EVERY: Text = Text("Every {}", "Intervalle\u{a0}: {}");
const NTH: Text = Text("Iteration {}", "Itération {}");
const NTH_OF: Text = Text("Iteration {} of {all}", "Itération {} sur {all}");
const HISTORY: Text = Text("Iteration history", "Historique des itérations");
const NO_HISTORY: Text = Text("No completed iterations yet", "Aucune itération terminée pour le moment");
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
    Order::Ask(Ask::by("stop subagents", move |link| {
        for &agent_id in &agents {
            link.ask::<StopTeam>(MemberParams { thread_id, agent_id }, |_| News::Done);
        }
    }))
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

/// What the agent set itself to do: a line for each thing, the place of the one that unfolds, and what is under it.
#[derive(Default)]
pub struct Head {
    pub sheet: Sheet,
    pub folds: Option<Rect>,
    pub list: Sheet,
}

/// The goal, what is done again and the tasks. One that `leaves` is out of sight.
pub fn head(
    set: &Setter,
    open: &Conversation,
    leaves: Option<(ThreadId, ActivityKind)>,
    unfolded: bool,
    width: f32,
) -> Head {
    let (mut sheet, activity) = (Sheet::default(), &open.doing.activity);
    let stays = |kind| leaves != Some((open.thread, kind));
    if let Some(goal) = activity.goal.as_ref().filter(|goal| !goal.dismissed && stays(ActivityKind::Goal)) {
        course(&mut sheet, set, open, (ActivityKind::Goal, &goal.objective, &goal.course, None), width);
    }
    let again = activity.r#loop.as_ref().filter(|_| stays(ActivityKind::Loop));
    if let Some(again) = again {
        let of = (ActivityKind::Loop, &*again.prompt, &again.course, again.max_iterations);
        course(&mut sheet, set, open, of, width);
    }
    let all = if activity.tasks_dismissed { &[][..] } else { &activity.tasks };
    let mut list = Sheet::default();
    if unfolded {
        all.iter().for_each(|task| planned(&mut list, set, task, width));
        again.into_iter().for_each(|again| past(&mut list, set, again, width));
    }
    let folds = (!all.is_empty() || again.is_some()).then(|| fold(&mut sheet, set, all, unfolded, width));
    Head { sheet, folds, list }
}

/// The line that says which task it is at, or that there is a past to read, and unfolds them.
fn fold(sheet: &mut Sheet, set: &Setter, all: &[Task], unfolded: bool, width: f32) -> Rect {
    let (theme, top) = (set.theme, sheet.size.y);
    let done = all.iter().filter(|task| task.status == TaskStatus::Completed).count();
    let now = all.iter().find(|task| task.status == TaskStatus::InProgress).map(|task| &*task.text);
    let rest = if all.is_empty() {
        HISTORY
    } else if done == all.len() {
        ALL
    } else {
        NEXT
    };
    let now = now.unwrap_or(set.words.say(rest));
    let count = if all.is_empty() { String::new() } else { set.words.fill(TASKS, format!("{done}/{}", all.len())) };
    let count = meta(set, count, theme.muted);
    let mark = if unfolded { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN };
    let right = line(sheet, set, (icon::LIST_CHECKS, theme.muted), (None, now), (width, 44.0 + count.size().x));
    sheet.mark(Align2::CENTER_CENTER, pos2(width - 24.0, top + LINE / 2.0), set.icon(mark, 14.0, theme.muted));
    say(sheet, right, top + LINE / 2.0, count);
    if !all.is_empty() {
        let bar = Rect::from_min_size(pos2(14.0, top + LINE - 2.0), vec2(width - 28.0, 2.0));
        sheet.fill(bar, 1, theme.border, Color32::TRANSPARENT);
        let share = bar.width() * done as f32 / all.len() as f32;
        sheet.fill(bar.with_max_x(bar.left() + share), 1, theme.accent, Color32::TRANSPARENT);
    }
    Rect::from_min_size(pos2(6.0, top + 2.0), vec2(width - 12.0, LINE - 6.0))
}

fn planned(sheet: &mut Sheet, set: &Setter, task: &Task, width: f32) {
    let theme = set.theme;
    let state = match task.status {
        TaskStatus::Pending => (icon::CIRCLE, theme.faint),
        TaskStatus::InProgress => (icon::CIRCLE_DASHED, theme.accent),
        TaskStatus::Completed => (icon::CIRCLE_CHECK, theme.success),
    };
    let middle = sheet.size.y + 14.0;
    sheet.mark(Align2::CENTER_CENTER, pos2(22.0, middle), set.icon(state.0, 14.0, state.1));
    let format = Theme::text(Face::Text, TEXT_META, theme.foreground);
    say(sheet, 39.0, middle, set.line(&task.text, format, width - 56.0));
    sheet.size.y = middle + 14.0;
}

/// How often a loop goes round, and what became of each time, the last one first.
fn past(sheet: &mut Sheet, set: &Setter, again: &Loop, width: f32) {
    let (theme, words) = (set.theme, set.words);
    let mut put = |left: f32, gap: f32, said: Arc<Galley>| {
        let top = sheet.size.y + gap;
        sheet.text(pos2(left, top), said);
    };
    if again.interval_ms > 0 {
        let every = words.lasted(again.interval_ms as f32 / 1000.0);
        put(39.0, 8.0, meta(set, words.fill(EVERY, every), theme.muted));
    }
    if again.history.is_empty() {
        put(39.0, 8.0, meta(set, words.say(NO_HISTORY), theme.muted));
    }
    for run in again.history.iter().rev() {
        let (stands, ink) = match run.status {
            IterationStatus::Running => (Text("Running", "En cours"), theme.accent_text),
            IterationStatus::Done => (Text("Done", "Terminée"), theme.muted),
            IterationStatus::Error => (Text("Failed", "Échec"), theme.danger),
            IterationStatus::Stopped => (Text("Stopped", "Arrêtée"), theme.muted),
        };
        let name = words.fill(NTH, run.iteration);
        let name = set.line(name, Theme::text(Face::Text, TEXT_META, theme.foreground), f32::INFINITY);
        let (top, stands) = (sheet.size.y + 8.0, meta(set, words.say(stands), ink));
        sheet.fill(
            Rect::from_min_size(pos2(14.0, top - 4.0), vec2(width - 28.0, 1.0)),
            0,
            theme.border,
            Color32::TRANSPARENT,
        );
        sheet.text(pos2(39.0, top), name);
        sheet.text(pos2(width - 24.0 - stands.size().x, top), stands);
        if !run.summary.is_empty() {
            let said = set.text(&run.summary, Theme::text(Face::Text, TEXT_META, theme.muted), width - 63.0);
            sheet.text(pos2(39.0, sheet.size.y + 4.0), said);
        }
    }
    sheet.size.y += 8.0;
}

/// A goal or a loop: what it is about, how it stands, and what the person can have it do.
fn course(
    sheet: &mut Sheet,
    set: &Setter,
    open: &Conversation,
    (kind, about, course, most): (ActivityKind, &str, &Course, Option<u32>),
    width: f32,
) {
    let (theme, words, top) = (set.theme, set.words, sheet.size.y);
    let goal = open.doing.activity.goal.as_ref().filter(|_| kind == ActivityKind::Goal);
    // The next message of the person sets it going again.
    let waits = goal.is_some_and(|goal| goal.blocked && !goal.retired && course.status == CourseStatus::Paused);
    let (mark, name) = match kind {
        _ if waits => ((icon::HAND, theme.live), GOAL),
        ActivityKind::Goal => ((icon::CIRCLE_CHECK, theme.muted), GOAL),
        ActivityKind::Loop => ((icon::AGAIN, theme.muted), LOOP),
    };
    let ways = tasks::controls(words, open, kind);
    let nth = course.iterations.max(1);
    let (stands, ink) = match (course.status, most) {
        _ if waits => (String::new(), theme.muted),
        (CourseStatus::Active, Some(most)) => {
            (words.fill(NTH_OF, nth).replace("{all}", &most.to_string()), theme.accent_text)
        }
        (CourseStatus::Active, None) => (words.iterations(nth), theme.accent_text),
        (CourseStatus::Paused, _) => (words.say(PAUSED).into(), theme.muted),
        (CourseStatus::Complete, _) => (words.say(DONE).into(), theme.success),
    };
    let stands = meta(set, stands, ink);
    let middle = top + LINE / 2.0;
    let room = 20.0 + stands.size().x + ways.len() as f32 * 30.0;
    let right = line(sheet, set, mark, (Some(words.say(name)), about), (width, room));
    say(sheet, right, middle, stands);
    for (nth, (mark, name, act)) in ways.into_iter().rev().enumerate() {
        sheet.tool(set, pos2(width - 24.0 - nth as f32 * 30.0, middle), mark, name, act);
    }
    let left = 39.0;
    if waits {
        let middle = top + LINE + 14.0;
        sheet.fill(Rect::from_center_size(pos2(22.0, middle), vec2(6.0, 6.0)), 3, theme.live, Color32::TRANSPARENT);
        let end = sheet.button(set, width - 12.0, middle, words.say(REPLY), Look::Bare, Order::Reply);
        let ask = set.line(words.say(BLOCKED), Theme::text(Face::Title, TEXT_META, theme.foreground), end - left);
        let after = left + ask.size().x + 6.0;
        say(sheet, left, middle, ask);
        let hint = Theme::text(Face::Text, TEXT_META, theme.muted);
        say(sheet, after, middle, set.line(words.say(BLOCKED_HINT), hint, (end - after - 8.0).max(0.0)));
        sheet.size.y = top + LINE + 34.0;
    } else if let Some(error) = &course.error {
        let said = set.text(words.kept(error), Theme::text(Face::Text, TEXT_META, theme.muted), width - 63.0);
        sheet.text(pos2(left, top + LINE - 4.0), said);
        sheet.size.y += 6.0;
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
    (mark, ink): (char, Color32),
    (name, about): (Option<&str>, &str),
    (width, room): (f32, f32),
) -> f32 {
    let (theme, top) = (set.theme, sheet.size.y);
    let (middle, mut left, right) = (top + LINE / 2.0, 39.0, width - 14.0 - room);
    sheet.mark(Align2::CENTER_CENTER, pos2(22.0, middle), set.icon(mark, 15.0, ink));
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
