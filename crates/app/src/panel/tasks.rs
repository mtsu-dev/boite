//! What the agent set itself to do and what it left running, then what there is to do in the project.

mod counts;
mod field;
mod goal;
mod planned;
mod watches;

use super::{
    Asks, Pane, Wish,
    page::{Mark, Page, Row, Rows},
    strip,
};
use crate::{
    app::{Order, View},
    sheet::{Act, Setter, Sheet},
    store::Conversation,
    texts::{GONE_DETAILS, PAUSE, RESUME, TAKE_OUT, Text},
    theme::icon,
    undo,
    words::Words,
};
use api::{
    Json, ThreadId,
    activity::{ActivityKind, Control, ControlActivity, ControlParams, CourseStatus},
    messages::{Gone, Part, ToolParams, ToolPart},
    resources::KillTree,
    threads::{BackgroundKind, BackgroundTask, ThreadParams},
    todos::{self, Todo, TodoStatus},
};
use client::Told;
use egui::{Id, Pos2, Rect, Ui, UiBuilder};
use goal::goals;
use planned::planned;
use std::collections::HashMap;

const STOP_LOOP: Text = Text("Stop the turn and pause the loop", "Arrêter le tour et mettre la boucle en pause");
const FINISH: Text = Text("Mark complete", "Marquer terminée");
const BEHIND: Text = Text("In the background", "En arrière-plan");
const STOP_PROCESSES: Text =
    Text("Stop the processes of this conversation", "Arrêter les processus de cette conversation");
const PROJECT_TASKS: Text = Text("Project todos", "Tâches du projet");
const NO_TASKS: Text = Text("No todo on this project", "Aucune tâche sur ce projet");
const REMOVE_TASK: Text = Text("Remove this todo", "Supprimer cette tâche");
const CONFIRM_DONE: Text = Text("Confirm it is done", "Confirmer que c'est fait");
const TO_DO_AGAIN: Text = Text("Move back to open", "Remettre à faire");
const MARK_CLAIMED: Text = Text("Mark it waiting on you", "Marquer comme vous attendant");
const MORE: Text = Text("More actions", "Plus d'actions");
const AWAITS_YOU: Text = Text("Awaiting you", "Vous attend");

/// How many of those that ended show.
const ENDED: usize = 12;
/// What the field is sent by.
const ADDS: &str = "add a task";

#[derive(Default)]
pub struct Tasks {
    page: Page,
    revision: u64,
    thread: Option<ThreadId>,
    todos: Option<Vec<Todo>>,
    /// What the programs that were opened said, by the message and the call that started them.
    /// None of one that Boite no longer keeps.
    outputs: HashMap<String, Option<String>>,
    /// What is written of the next one, once it was brought back: it stays until the core has it.
    written: Option<String>,
    /// What is on its way there.
    adds: Option<String>,
    refused: Option<String>,
    /// How tall what is said under the field was, when the rows were laid out.
    said: f32,
    problem: Option<String>,
}

fn kept(thread: ThreadId) -> String {
    format!("task {thread}")
}

impl Tasks {
    fn add(&mut self, asks: &Asks) {
        let text = self.written.as_deref().unwrap_or_default().trim().to_string();
        if text.is_empty() || self.adds.is_some() {
            return;
        }
        (self.adds, self.refused) = (Some(text.clone()), None);
        asks.ask::<Self, todos::Add>(todos::AddParams { thread_id: asks.thread, text }, |pane, added, _| {
            let sent = pane.adds.take();
            match added {
                Ok(_) => pane.sent(&sent.unwrap_or_default()),
                Err(problem) => pane.refused = Some(problem),
            }
        });
    }

    /// The core has this one: the field is for the next, unless something else is written there already.
    fn sent(&mut self, text: &str) {
        self.written.take_if(|written| written.trim() == text);
        self.written.get_or_insert_default();
    }
}

impl Pane for Tasks {
    fn ask(&mut self, asks: &Asks) {
        self.thread = Some(asks.thread);
        asks.latest::<Self, todos::List>("", ThreadParams { thread_id: asks.thread }, |pane, todos, _| {
            match todos {
                Ok(todos) => {
                    // The answer to one that was added is not heard when something else came in front.
                    if let Some(added) = pane.adds.take_if(|text| todos.iter().any(|todo| todo.text == *text)) {
                        pane.sent(&added);
                    }
                    pane.todos = Some(todos);
                }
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
        if key == ADDS {
            return self.add(asks);
        }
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
                    let is_gone = call.gone == Some(Gone::Details);
                    pane.outputs.insert(key, (!is_gone).then(|| call.output.unwrap_or_default()));
                    pane.revision += 1;
                }
            },
        );
    }

    fn has_head(&self, _: &View) -> bool {
        self.todos.as_ref().is_some_and(|todos| !todos.is_empty())
    }

    fn head(&mut self, ui: &mut Ui, view: &View, room: Rect, _: &mut Vec<Order>) {
        let said = counts::said(self.todos.as_deref().unwrap_or_default(), view.set.words);
        strip::holds(ui, view.set, room, room.right(), &said);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (Some(open), Some(thread_id)) = (&view.store.open, self.thread) else {
            return;
        };
        let list = ui.max_rect();
        let under = self.under(view, thread_id, list.width());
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
                    watches::watches(rows, view, thread_id, watches);
                    planned(rows, view, &open.doing);
                    if rows.part(view.set.words.say(PROJECT_TASKS), "") {
                        rows.room(field::ROW, under);
                        match &self.todos {
                            Some(todos) if todos.is_empty() => rows.empty(view.set.words.say(NO_TASKS)),
                            Some(todos) => todos.iter().for_each(|todo| project(rows, view, thread_id, todo)),
                            None => rows.missing(self.problem.as_ref()),
                        }
                    }
                },
            );
        });
        self.adds_one(ui, view, list, thread_id, orders);
    }
}

/// How many there are, or nothing when there is none.
fn number(count: usize) -> String {
    if count > 0 { count.to_string() } else { String::new() }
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
        CourseStatus::Active => Some((icon::PAUSE, PAUSE, control(Control::Pause))),
        CourseStatus::Paused => Some((icon::PLAY, RESUME, control(Control::Resume))),
        CourseStatus::Complete => None,
    };
    let ends = is_goal && course.status != CourseStatus::Complete;
    let ways = [
        first.filter(|_| !is_retired),
        ends.then(|| (icon::CHECK, FINISH, control(Control::Complete))),
        undo::give_up(words, open, kind).map(|order| (icon::CLOSE, TAKE_OUT, order)),
    ];
    ways.into_iter().flatten().map(|(mark, name, order)| (mark, words.say(name).into(), Act::Does(order))).collect()
}

/// The button of one of them there. What stops it, holds it and has it go on is one button.
pub fn control(
    sheet: &mut Sheet,
    set: &Setter,
    at: Pos2,
    (mark, name, act): (char, String, Act),
    of: (ThreadId, bool),
) {
    sheet.tool(set, at, mark, name, act);
    if matches!(mark, icon::SQUARE | icon::PAUSE | icon::PLAY) {
        sheet.known(Id::unique(("goes on", of)));
    }
}

fn background(rows: &mut Rows, view: &View, thread_id: ThreadId, outputs: &HashMap<String, Option<String>>) {
    let Some(open) = &view.store.open else { return };
    let (words, theme, doing) = (view.set.words, view.set.theme, &open.doing);
    let ended: Vec<_> = doing.ended.iter().filter(|one| one.finished_at.is_some()).rev().take(ENDED).collect();
    if doing.running.is_empty() && ended.is_empty() || !rows.part(words.say(BEHIND), &number(doing.running.len())) {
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
            Some(Some(output)) => rows.output(output.as_deref().unwrap_or(words.say(GONE_DETAILS))),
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

fn project(rows: &mut Rows, view: &View, thread_id: ThreadId, todo: &Todo) {
    let (words, theme) = (view.set.words, view.set.theme);
    let put = |status| {
        let params =
            todos::UpdateParams { thread_id, todo_id: todo.id.clone(), status: Some(Json::new(&status)), text: None };
        Order::tell::<todos::Update>(params)
    };
    let (mark, ink, name, next) = match todo.status {
        TodoStatus::Open => (icon::CIRCLE, theme.muted, words.say(CONFIRM_DONE), TodoStatus::Done),
        TodoStatus::Claimed => (icon::CIRCLE_DOT, theme.live, words.say(CONFIRM_DONE), TodoStatus::Done),
        TodoStatus::Done => (icon::CIRCLE_CHECK, theme.success, words.say(TO_DO_AGAIN), TodoStatus::Open),
    };
    let (is_done, claimed) = (todo.status == TodoStatus::Done, todo.status == TodoStatus::Claimed);
    let done = (!is_done).then(|| (icon::CHECK, words.say(CONFIRM_DONE), put(TodoStatus::Done)));
    // What the box of the row does not do has its own button.
    let other = match todo.status {
        TodoStatus::Open => Some((icon::CIRCLE_DOT, words.say(MARK_CLAIMED), put(TodoStatus::Claimed))),
        TodoStatus::Claimed | TodoStatus::Done => Some((icon::CIRCLE, words.say(TO_DO_AGAIN), put(TodoStatus::Open))),
    };
    let remove = (icon::TRASH, words.say(REMOVE_TASK), undo::remove_task(words, thread_id, todo));
    let beside = other.clone().filter(|_| !is_done).map(|(mark, name, order)| (mark, name.into(), Act::Does(order)));
    let menu: Vec<_> = done.into_iter().chain(other).chain([remove]).collect();
    let more = (icon::MORE, words.say(MORE).into(), Act::Offers(menu.clone()));
    rows.row(Row {
        mark: Some(Mark::Tick(mark, ink, format!("{name}: {}", todo.text), put(next))),
        title: todo.text.clone(),
        end: if claimed { words.say(AWAITS_YOU).into() } else { String::new() },
        ink: claimed.then_some(theme.live),
        tools: beside.into_iter().chain([more]).collect(),
        menu,
        tip: todo.text.clone(),
        quiet: is_done,
        struck: is_done,
        ..Row::default()
    });
}
