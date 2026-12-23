//! The to-do list an agent keeps as it works, and what it thinks the person will ask next.

use crate::{
    error::{Result, refuse},
    goals,
    router::Routes,
    store::{Db, Document, Tx},
};
use api::{
    ThreadId, TurnId,
    activity::{
        Activity, ActivityChanged, Change, ChangeParams, Suggestion, SuggestionChanged, TasksChange, TasksGet, TasksSet,
    },
    threads::{Task, TaskStatus, Thread},
};

/// Nobody reads a longer list.
const LONGEST: usize = 200;

impl Document for Activity {
    const NAME: &'static str = "activity";
    type Id = ThreadId;
}

impl Document for Option<Suggestion> {
    const NAME: &'static str = "suggestion";
    type Id = ThreadId;
}

pub fn routes(routes: &mut Routes) {
    routes.read::<TasksGet>(|view, asked| Ok(activity(view, asked.thread_id)?.tasks));
    routes.write::<TasksSet>(|tx, asked| set(tx, asked.thread_id, checked(asked.tasks)?));
    routes.write::<TasksChange>(change);
}

pub fn activity(db: &Db, thread: ThreadId) -> Result<Activity> {
    Activity::of(db, thread)
}

/// A list that somebody wrote is kept as it is or not at all: they would believe that all of it is there.
fn checked(tasks: Vec<Task>) -> Result<Vec<Task>> {
    if tasks.len() > LONGEST {
        refuse!({ "count": tasks.len() }, "threads.tasks.set takes at most {LONGEST} tasks, got {}", tasks.len());
    }
    for (index, task) in tasks.iter().enumerate() {
        if task.id.is_empty() {
            refuse!({ "index": index }, "task {index} needs an id");
        }
        if task.text.trim().is_empty() {
            refuse!({ "id": task.id }, "task {} needs text", task.id);
        }
    }
    Ok(tasks)
}

/// What an agent keeps by itself is cut to what is shown.
pub fn set(tx: &mut Tx, thread: ThreadId, mut tasks: Vec<Task>) -> Result<Activity> {
    tasks.truncate(LONGEST);
    let before = activity(tx, thread)?;
    let dismissed = before.tasks_dismissed && are_done(&tasks);
    save(tx, thread, Activity { tasks, tasks_dismissed: dismissed, ..before })
}

pub fn save(tx: &mut Tx, thread_id: ThreadId, now: Activity) -> Result<Activity> {
    if now == activity(tx, thread_id)? {
        return Ok(now);
    }
    now.put(tx, thread_id)?;
    let controls = goals::controls(&now);
    if tx.get::<Thread>(thread_id)?.activity_controls != controls {
        tx.edit(thread_id, |thread: &mut Thread| thread.activity_controls = controls)?;
    }
    tx.emit(&ActivityChanged { thread_id, activity: now.clone() });
    Ok(now)
}

pub fn are_done(tasks: &[Task]) -> bool {
    tasks.iter().all(|task| task.status == TaskStatus::Completed)
}

fn change(tx: &mut Tx, ChangeParams { thread_id, change }: ChangeParams) -> Result<Activity> {
    let tasks = changed(activity(tx, thread_id)?.tasks, change)?;
    set(tx, thread_id, tasks)
}

pub fn changed(mut tasks: Vec<Task>, change: Change) -> Result<Vec<Task>> {
    // `3` is what an agent says for `t3`.
    let number = |id: &str| id.trim_start_matches('t').to_string();
    let find = |tasks: &[Task], id: &str| match tasks.iter().position(|task| number(&task.id) == number(id)) {
        Some(index) => Ok(index),
        None if id.bytes().all(|byte| byte.is_ascii_digit()) => refuse!("no task t{id}"),
        None => refuse!("no task {id}"),
    };
    match change {
        Change::Add { text } if text.trim().is_empty() => refuse!("A task needs a text."),
        Change::Add { .. } if tasks.len() >= LONGEST => refuse!("The list is full: {LONGEST} tasks."),
        Change::Add { text } => {
            let last = tasks.iter().filter_map(|task| number(&task.id).parse::<u32>().ok()).max();
            let id = format!("t{}", last.unwrap_or(0) + 1);
            tasks.push(Task { id, text: text.trim().into(), status: TaskStatus::Pending });
        }
        Change::Start { id } => {
            let index = find(&tasks, &id)?;
            tasks[index].status = TaskStatus::InProgress;
        }
        Change::Done { id } => {
            let index = find(&tasks, &id)?;
            tasks[index].status = TaskStatus::Completed;
        }
        Change::Remove { id } => drop(tasks.remove(find(&tasks, &id)?)),
        Change::Clear => tasks.clear(),
    }
    Ok(tasks)
}

pub fn suggestion(db: &Db, thread: ThreadId) -> Result<Option<Suggestion>> {
    Document::of(db, thread)
}

/// What the person might say after `turn`, for as long as nothing else is said.
pub fn suggest(tx: &mut Tx, thread_id: ThreadId, said: Option<(TurnId, String)>) -> Result<()> {
    let now = tx.now;
    let next = said.map(|(turn_id, text)| Suggestion { turn_id, text: text.trim().into(), at: now });
    let next = next.filter(|next| !next.text.is_empty());
    if next != suggestion(tx, thread_id)? {
        next.put(tx, thread_id)?;
        tx.emit(&SuggestionChanged { thread_id, suggestion: next });
    }
    Ok(())
}
