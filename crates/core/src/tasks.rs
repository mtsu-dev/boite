//! The to-do list an agent keeps as it works, and what it thinks the person will ask next.

use crate::{
    error::{Result, refuse},
    router::Routes,
    store::{Db, Tx},
};
use api::{
    ThreadId, TurnId,
    activity::{
        Activity, ActivityChanged, Change, ChangeParams, Suggestion, SuggestionChanged, TasksChange, TasksGet, TasksSet,
    },
    threads::{Task, TaskStatus},
};

/// Nobody reads a longer list.
const LONGEST: usize = 200;

pub fn routes(routes: &mut Routes) {
    routes.read::<TasksGet>(|view, asked| Ok(activity(view, asked.thread_id)?.tasks));
    routes.write::<TasksSet>(|tx, asked| set(tx, asked.thread_id, asked.tasks));
    routes.write::<TasksChange>(change);
}

pub fn activity(db: &Db, thread: ThreadId) -> Result<Activity> {
    db.document(&format!("activity/{thread}"))
}

pub fn set(tx: &mut Tx, thread: ThreadId, mut tasks: Vec<Task>) -> Result<Activity> {
    tasks.truncate(LONGEST);
    let before = activity(tx, thread)?;
    let dismissed = before.tasks_dismissed && are_done(&tasks);
    save(tx, thread, Activity { tasks, tasks_dismissed: dismissed, ..before })
}

fn save(tx: &mut Tx, thread_id: ThreadId, activity: Activity) -> Result<Activity> {
    tx.put_document(&format!("activity/{thread_id}"), &activity)?;
    tx.emit(&ActivityChanged { thread_id, activity: activity.clone() });
    Ok(activity)
}

fn are_done(tasks: &[Task]) -> bool {
    tasks.iter().all(|task| task.status == TaskStatus::Completed)
}

/// The person goes on to something else: a list that is done has been seen.
pub fn dismiss(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let before = activity(tx, thread)?;
    if !before.tasks.is_empty() && !before.tasks_dismissed && are_done(&before.tasks) {
        save(tx, thread, Activity { tasks_dismissed: true, ..before })?;
    }
    Ok(())
}

fn change(tx: &mut Tx, ChangeParams { thread_id, change }: ChangeParams) -> Result<Activity> {
    let mut tasks = activity(tx, thread_id)?.tasks;
    // `3` is what an agent says for `t3`.
    let number = |id: &str| id.trim_start_matches('t').to_string();
    let find = |tasks: &[Task], id: &str| match tasks.iter().position(|task| number(&task.id) == number(id)) {
        Some(index) => Ok(index),
        None => refuse!("There is no task {id}."),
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
    set(tx, thread_id, tasks)
}

pub fn suggestion(db: &Db, thread: ThreadId) -> Result<Option<Suggestion>> {
    db.document(&format!("suggestion/{thread}"))
}

/// What the person might say after `turn`, for as long as nothing else is said.
pub fn suggest(tx: &mut Tx, thread_id: ThreadId, said: Option<(TurnId, String)>) -> Result<()> {
    let now = tx.now;
    let next = said.map(|(turn_id, text)| Suggestion { turn_id, text: text.trim().into(), at: now });
    let next = next.filter(|next| !next.text.is_empty());
    if next != suggestion(tx, thread_id)? {
        tx.put_document(&format!("suggestion/{thread_id}"), &next)?;
        tx.emit(&SuggestionChanged { thread_id, suggestion: next });
    }
    Ok(())
}
