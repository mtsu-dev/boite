//! What the agent set itself to do and what it left running, then what there is to do in the project.

use super::{
    Asks, Pane, Wish,
    page::{self, Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, View},
    order::State,
    sheet::{Act, Sign},
    store::{Conversation, Doing},
    texts::{DONE, PAUSE, PAUSED, RESUME, TAKE_OUT, Text},
    theme::icon,
    undo,
    words::Words,
};
use api::{
    Json, ThreadId,
    activity::{ActivityKind, Control, ControlActivity, ControlParams, Course, CourseStatus},
    messages::{Part, ToolParams, ToolPart},
    pulls::{PullRequestWatch, Unwatch, WatchParams},
    resources::KillTree,
    threads::{BackgroundKind, BackgroundTask, TaskStatus, ThreadParams},
    todos::{self, Todo, TodoStatus},
};
use client::Told;
use egui::{Rect, Ui, UiBuilder, vec2};
use std::collections::HashMap;

const CONFLICT: Text = Text("Conflicts with {}", "En conflit avec {}");
const GOAL_AND_LOOP: Text = Text("Goal and loop", "Objectif et boucle");
const STOP_LOOP: Text = Text("Stop the turn and pause the loop", "Arrêter le tour et mettre la boucle en pause");
const FINISH: Text = Text("Mark complete", "Marquer terminée");
const BEHIND: Text = Text("In the background", "En arrière-plan");
const STOP_PROCESSES: Text =
    Text("Stop the processes of this conversation", "Arrêter les processus de cette conversation");
const WATCHED: Text = Text("Watched pull requests", "PR surveillées");
const STOP_WATCH: Text = Text("Stop watching", "Arrêter la surveillance");
const AGENT_TASKS: Text = Text("Tasks of the agent", "Tâches de l'agent");
const PROJECT_TASKS: Text = Text("Tasks of the project", "Tâches du projet");
const NO_TASKS: Text = Text("No task in this project", "Aucune tâche sur ce projet");
const ADD_TASK: Text = Text("Add a task", "Ajouter une tâche");
const REMOVE_TASK: Text = Text("Delete this task", "Supprimer cette tâche");
const CONFIRM_DONE: Text = Text("Confirm that it is done", "Confirmer que c'est fait");
const TO_DO_AGAIN: Text = Text("Back to do", "Remettre à faire");
const AWAITS_YOU: Text = Text("Waits for you", "Vous attend");

/// How many of those that ended show.
const ENDED: usize = 12;

#[derive(Default)]
pub struct Tasks {
    page: Page,
    revision: u64,
    thread: Option<ThreadId>,
    todos: Option<Vec<Todo>>,
    /// What the programs that were opened said, by the message and the call that started them.
    outputs: HashMap<String, String>,
    written: String,
    problem: Option<String>,
}

impl Pane for Tasks {
    fn ask(&mut self, asks: &Asks) {
        self.thread = Some(asks.thread);
        asks.ask::<Self, todos::List>(ThreadParams { thread_id: asks.thread }, |pane, todos, _| {
            match todos {
                Ok(todos) => pane.todos = Some(todos),
                Err(problem) => pane.problem = Some(problem),
            }
            pane.revision += 1;
        });
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if told.is::<todos::Updated>() {
            self.ask(asks);
        }
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        self.page.flip(key);
        let of = key.split_once(' ').and_then(|(message, tool)| Some((message.parse().ok()?, tool.to_string())));
        let Some((message_id, tool_id)) = of.filter(|_| self.page.is_open(key)) else {
            return;
        };
        let key = key.to_string();
        asks.ask::<Self, ToolPart>(
            ToolParams { thread_id: asks.thread, message_id, tool_id, diffs_only: false },
            |pane, part, _| {
                if let Some(Part::Tool(call)) = part.ok().and_then(|answer| answer.part.read().ok()) {
                    pane.outputs.insert(key, call.output.unwrap_or_default());
                    pane.revision += 1;
                }
            },
        );
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (Some(open), Some(thread_id)) = (&view.store.open, self.thread) else {
            return;
        };
        let (list, foot) = ui.max_rect().split_top_bottom_at_y(ui.max_rect().bottom() - 50.0);
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            self.page.show(
                ui,
                view,
                (self.revision + open.doing.revision) * 2 + u64::from(view.store.leaving.is_some()),
                orders,
                |rows| {
                    goals(rows, view, open);
                    background(rows, view, thread_id, &self.outputs);
                    let watches = view.store.thread(thread_id).map_or(&[][..], |thread| &thread.pull_request_watches);
                    if !watches.is_empty() && rows.section(view.set.words.say(WATCHED), watches.len()) {
                        watches.iter().for_each(|watch| watched(rows, view, thread_id, watch));
                    }
                    planned(rows, view, &open.doing);
                    if rows.section(view.set.words.say(PROJECT_TASKS), 0) {
                        match &self.todos {
                            Some(todos) if todos.is_empty() => rows.none(view.set.words.say(NO_TASKS)),
                            Some(todos) => todos.iter().for_each(|todo| project(rows, view, thread_id, todo)),
                            None => rows.missing(self.problem.as_ref()),
                        }
                    }
                },
            );
        });
        let place = Rect::from_center_size(foot.center(), foot.size() - vec2(20.0, 16.0));
        if page::field(ui, view.set, place, (icon::PLUS, view.set.words.say(ADD_TASK)), &mut self.written) {
            let text = std::mem::take(&mut self.written);
            orders.push(Order::tell::<todos::Add>(todos::AddParams { thread_id, text }));
        }
    }
}

fn goals(rows: &mut Rows, view: &View, open: &Conversation) {
    let (words, theme) = (view.set.words, view.set.theme);
    let stays = |kind| view.store.leaving != Some((open.thread, kind));
    let activity = &open.doing.activity;
    let goal = activity.goal.as_ref().filter(|_| stays(ActivityKind::Goal));
    let again = activity.r#loop.as_ref().filter(|_| stays(ActivityKind::Loop));
    if goal.is_none() && again.is_none() {
        return;
    }
    if !rows.section(words.say(GOAL_AND_LOOP), 0) {
        return;
    }
    let goal = goal.map(|goal| (ActivityKind::Goal, &goal.objective, &goal.course, None));
    let again = again.map(|again| (ActivityKind::Loop, &again.prompt, &again.course, again.next_run_at));
    for (kind, text, course, next) in goal.into_iter().chain(again) {
        let Course { status, iterations, error, .. } = course.clone();
        let state = match status {
            CourseStatus::Active => None,
            CourseStatus::Paused => Some(words.say(PAUSED)),
            CourseStatus::Complete => Some(words.say(DONE)),
        };
        let next = next.map(|at| words.goes_on(at));
        let count = (iterations > 0).then(|| words.iterations(iterations));
        let under = [state.map(str::to_string), count, next, error.map(|why| words.kept(&why))];
        let mark = if kind == ActivityKind::Goal { icon::CIRCLE_CHECK } else { icon::AGAIN };
        rows.row(Row {
            mark: Some(Mark::Icon(mark, theme.accent_text)),
            title: text.clone(),
            under: under.into_iter().flatten().collect::<Vec<_>>().join(", "),
            tools: controls(words, open, kind),
            tip: text.clone(),
            ..Row::default()
        });
    }
}

/// What a person can have a goal or a loop do.
pub fn controls(words: &Words, open: &Conversation, kind: ActivityKind) -> Vec<(char, String, Act)> {
    let Some(course) = open.doing.course(kind) else {
        return Vec::new();
    };
    let is_goal = kind == ActivityKind::Goal;
    // From a Boite whose goals other agents reviewed: it can only be read, completed or removed.
    let is_retired = is_goal && open.doing.activity.goal.as_ref().is_some_and(|goal| goal.retired);
    let control = |action| Order::tell::<ControlActivity>(ControlParams { thread_id: open.thread, kind, action });
    let pause = || undo::pause(open, kind, None);
    let first = match course.status {
        CourseStatus::Active if !is_goal && open.running().is_some() => Some((icon::SQUARE, STOP_LOOP, pause())),
        CourseStatus::Active => Some((icon::MOON, PAUSE, control(Control::Pause))),
        CourseStatus::Paused => Some((icon::PLAY, RESUME, control(Control::Resume))),
        CourseStatus::Complete => None,
    };
    let ends = is_goal && course.status != CourseStatus::Complete;
    let ways = [
        first.filter(|_| !is_retired),
        ends.then(|| (icon::CHECK, FINISH, control(Control::Complete))),
        undo::give_up(words, open, kind).map(|order| (icon::TRASH, TAKE_OUT, order)),
    ];
    ways.into_iter().flatten().map(|(mark, name, order)| (mark, words.say(name).into(), Act::Does(order))).collect()
}

fn background(rows: &mut Rows, view: &View, thread_id: ThreadId, outputs: &HashMap<String, String>) {
    let Some(open) = &view.store.open else { return };
    let (words, theme, doing) = (view.set.words, view.set.theme, &open.doing);
    let ended: Vec<_> = doing.ended.iter().filter(|one| one.finished_at.is_some()).rev().take(ENDED).collect();
    if doing.running.is_empty() && ended.is_empty() || !rows.section(words.say(BEHIND), doing.running.len()) {
        return;
    }
    let mut line = |task: &BackgroundTask, took: Option<f32>| {
        let mark = match task.kind {
            BackgroundKind::Shell => icon::TERMINAL,
            BackgroundKind::Agent => icon::BOT,
            BackgroundKind::Monitor => icon::CLOCK,
            BackgroundKind::Workflow => icon::CREW,
            BackgroundKind::Other => icon::CIRCLE,
        };
        // Its output is that of the call that started it.
        let calls = |part: &Part| matches!(part, Part::Tool(call) if Some(&call.tool_id) == task.tool_id.as_ref());
        let of = open.messages.iter().rfind(|message| message.parts.iter().any(calls));
        let key = of.zip(task.tool_id.as_ref()).map(|(message, tool)| format!("{} {tool}", message.head.id));
        rows.row(Row {
            mark: Some(Mark::Icon(mark, if took.is_none() { theme.accent_text } else { theme.muted })),
            title: task.description.clone(),
            end: took.map(|took| words.lasted(took)).unwrap_or_default(),
            since: took.is_none().then_some(task.started_at),
            order: key.clone().map(|key| Order::Panel(Wish::Flip(key))),
            tip: task.description.clone(),
            quiet: took.is_some(),
            ..Row::default()
        });
        match key.filter(|key| rows.is_flipped(key)).map(|key| outputs.get(&key)) {
            Some(Some(output)) => rows.output(output),
            Some(None) => rows.wait(),
            None => {}
        }
    };
    doing.running.iter().for_each(|task| line(task, None));
    for one in ended {
        line(&one.task, one.finished_at.map(|at| (at.0 - one.task.started_at.0) as f32 / 1000.0));
    }
    if !doing.running.is_empty() {
        rows.row(Row {
            mark: Some(Mark::Icon(icon::SQUARE, theme.muted)),
            title: words.say(STOP_PROCESSES).into(),
            order: Some(Order::tell::<KillTree>(ThreadParams { thread_id })),
            quiet: true,
            ..Row::default()
        });
    }
}

fn watched(rows: &mut Rows, view: &View, thread_id: ThreadId, watch: &PullRequestWatch) {
    let (words, theme) = (view.set.words, view.set.theme);
    let checks = watch.seen.as_ref().map(|seen| seen.checks);
    let failing = checks.as_ref().is_some_and(|checks| checks.failed > 0);
    let conflict = watch.seen.as_ref().filter(|seen| seen.conflicting).map(|seen| words.fill(CONFLICT, &seen.base));
    let checks = checks.map(|checks| words.checks_of(checks.total, checks.running, checks.failed));
    let mark = if failing { icon::PULL_FAILING } else { icon::PULL_OPEN };
    let stop = Order::tell::<Unwatch>(WatchParams { thread_id, url: Some(watch.url.clone()) });
    rows.row(Row {
        mark: Some(Mark::Icon(mark, theme.pull_open)),
        title: format!("{} #{}", watch.repository, watch.number),
        under: [conflict, checks].into_iter().flatten().collect::<Vec<_>>().join(", "),
        order: Some(Order::Visit(watch.url.clone())),
        tools: vec![(icon::SQUARE, words.say(STOP_WATCH).into(), Act::Does(stop))],
        ..Row::default()
    });
}

/// What the agent plans, in its order.
fn planned(rows: &mut Rows, view: &View, doing: &Doing) {
    let (tasks, theme) = (&doing.activity.tasks, view.set.theme);
    let left = tasks.iter().filter(|task| task.status != TaskStatus::Completed).count();
    if tasks.is_empty() || !rows.section(view.set.words.say(AGENT_TASKS), left) {
        return;
    }
    for task in tasks {
        let (mark, quiet) = match task.status {
            TaskStatus::Pending => (Mark::Icon(icon::CIRCLE, theme.faint), false),
            TaskStatus::InProgress => (Mark::Sign(Sign::State(State::Works)), false),
            TaskStatus::Completed => (Mark::Icon(icon::CIRCLE_CHECK, theme.success), true),
        };
        rows.row(Row { mark: Some(mark), title: task.text.clone(), tip: task.text.clone(), quiet, ..Row::default() });
    }
}

fn project(rows: &mut Rows, view: &View, thread_id: ThreadId, todo: &Todo) {
    let (words, theme) = (view.set.words, view.set.theme);
    let put = |status| {
        let params =
            todos::UpdateParams { thread_id, todo_id: todo.id.clone(), status: Some(Json::new(&status)), text: None };
        Order::tell::<todos::Update>(params)
    };
    let (mark, ink, name, next) = match todo.status {
        TodoStatus::Open => (icon::CIRCLE, theme.muted, words.say(CONFIRM_DONE), TodoStatus::Done),
        TodoStatus::Claimed => (icon::CIRCLE, theme.live, words.say(CONFIRM_DONE), TodoStatus::Done),
        TodoStatus::Done => (icon::CIRCLE_CHECK, theme.success, words.say(TO_DO_AGAIN), TodoStatus::Open),
    };
    let remove = undo::remove_task(words, thread_id, todo);
    let claimed = todo.status == TodoStatus::Claimed;
    rows.row(Row {
        mark: Some(Mark::Tick(mark, ink, format!("{name}: {}", todo.text), put(next))),
        title: todo.text.clone(),
        end: if claimed { words.say(AWAITS_YOU).into() } else { String::new() },
        ink: claimed.then_some(theme.live),
        tools: vec![(icon::TRASH, words.say(REMOVE_TASK).into(), Act::Does(remove))],
        tip: todo.text.clone(),
        quiet: todo.status == TodoStatus::Done,
        ..Row::default()
    });
}
