//! The to-do list an agent keeps as it works, and what it thinks the person will ask next.

use crate::{
    error::{Result, refuse},
    goals,
    router::Routes,
    store::{Db, Document, Tx},
    words::start,
};
use agents::task;
use api::{
    ThreadId, TurnId,
    activity::{
        Activity, ActivityChanged, Change, ChangeParams, Suggestion, SuggestionChanged, TasksChange, TasksGet, TasksSet,
    },
    messages::Tool,
    threads::{Task, TaskStatus, Thread},
};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// Nobody reads a longer list.
const LONGEST: usize = 200;
/// The most characters of one task: each look at the list gives all of it again.
const LONG: usize = 2000;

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
        let count = task.text.chars().count();
        if count > LONG {
            refuse!({ "id": task.id }, "a task is at most {LONG} characters, task {} has {count}", task.id);
        }
    }
    Ok(tasks)
}

/// What an agent keeps by itself is cut to what is shown.
pub fn set(tx: &mut Tx, thread: ThreadId, mut tasks: Vec<Task>) -> Result<Activity> {
    tasks.truncate(LONGEST);
    for task in tasks.iter_mut().filter(|task| task.text.len() > LONG) {
        task.text = start(&task.text, LONG);
    }
    let before = activity(tx, thread)?;
    let dismissed = before.tasks_dismissed && are_done(&tasks);
    save(tx, thread, Activity { tasks, tasks_dismissed: dismissed, ..before })
}

/// An agent used a tool of its own that keeps a list, such as `TodoWrite`: that is its list here too.
pub fn follow(tx: &mut Tx, thread: ThreadId, call: &Tool) -> Result<()> {
    let name = call.name.to_lowercase();
    let Some(kind) = KEEPERS.iter().find_map(|(keeper, kind)| (*keeper == name).then_some(kind)) else {
        return Ok(());
    };
    let before = activity(tx, thread)?.tasks;
    let now = match kind {
        Keeper::Whole => listed(&call.input),
        Keeper::Adds => added(before, call),
        Keeper::Changes => altered(before, &call.input),
    };
    now.map_or(Ok(()), |tasks| set(tx, thread, tasks).map(drop))
}

/// The tools of the agents that keep a list.
const KEEPERS: [(&str, Keeper); 6] = [
    ("todowrite", Keeper::Whole),
    ("write_todos", Keeper::Whole),
    ("update_plan", Keeper::Whole),
    ("functions.update_plan", Keeper::Whole),
    ("taskcreate", Keeper::Adds),
    ("taskupdate", Keeper::Changes),
];

enum Keeper {
    Whole,
    Adds,
    Changes,
}

fn listed(input: &Value) -> Option<Vec<Task>> {
    let items = input.get("todos").or_else(|| input.get("plan"))?.as_array()?;
    let field = |item: &Value| ["content", "step", "text"].into_iter().find(|field| item[field].is_string());
    let read = |(index, item)| {
        let read = task((index, item), field(item)?);
        Some(Task { id: name_of(&item["id"]).unwrap_or(read.id), ..read })
    };
    Some(items.iter().enumerate().filter_map(read).collect())
}

fn added(mut tasks: Vec<Task>, Tool { input, output, .. }: &Tool) -> Option<Vec<Task>> {
    static MADE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)Task\s+#?(\d+)\s+created").expect("a pattern that is right"));
    let said = output.as_deref()?;
    let answer = api::json::read::<Value>(said).unwrap_or_default();
    let told = [&answer["task"]["id"], &answer["taskId"], &answer["id"]].into_iter().find_map(name_of);
    let id = told.or_else(|| Some(MADE.captures(said)?[1].to_string()))?;
    tasks.retain(|task| task.id != id);
    tasks.push(Task { id, text: input["subject"].as_str()?.into(), status: task((0, input), "subject").status });
    Some(tasks)
}

fn altered(mut tasks: Vec<Task>, input: &Value) -> Option<Vec<Task>> {
    let id = name_of(&input["taskId"])?;
    let known = tasks.iter().position(|task| task.id == id);
    if input["status"] == "deleted" {
        tasks.remove(known?);
        return Some(tasks);
    }
    let subject = input["subject"].as_str();
    let index = known.or_else(|| {
        tasks.push(Task { id, text: subject?.into(), status: TaskStatus::Pending });
        Some(tasks.len() - 1)
    })?;
    let one = &mut tasks[index];
    if let Some(subject) = subject {
        one.text = subject.into();
    }
    if input["status"].is_string() {
        one.status = task((0, input), "subject").status;
    }
    Some(tasks)
}

fn name_of(id: &Value) -> Option<String> {
    match id {
        Value::String(id) => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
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

/// The list, for the agent of a turn that takes up what another one left: its own memory of it may miss the end.
pub fn reminder(db: &Db, thread: ThreadId) -> Result<String> {
    let Activity { tasks, tasks_dismissed, .. } = activity(db, thread)?;
    if tasks.is_empty() || tasks_dismissed {
        return Ok(String::new());
    }
    let line = |task: &Task| format!("\n- [{}] {}", json!(task.status).as_str().unwrap_or_default(), task.text);
    Ok(format!("\n\nThe thread's task list at resume:{}", tasks.iter().map(line).collect::<String>()))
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
        Change::Add { text } if text.trim().is_empty() => refuse!({ "says": "task-empty" }, "A task needs a text."),
        Change::Add { .. } if tasks.len() >= LONGEST => refuse!(
            { "says": "tasks-full", "max": LONGEST },
            "The list is full: {LONGEST} tasks."
        ),
        Change::Add { text } => {
            let count = text.trim().chars().count();
            if count > LONG {
                refuse!(
                    { "says": "task-long", "max": LONG, "count": count },
                    "A task is at most {LONG} characters, this one is {count}."
                );
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shown(tasks: &[Task]) -> Vec<(&str, &str, TaskStatus)> {
        tasks.iter().map(|task| (&*task.id, &*task.text, task.status)).collect()
    }

    #[test]
    fn a_list_that_an_agent_keeps_with_a_tool_of_its_own() {
        use TaskStatus::{Completed, InProgress, Pending};
        let whole = json!({ "todos": [
            { "content": "read", "status": "completed" },
            { "step": "run", "status": "in_progress", "id": "a" },
            { "status": "pending" },
        ] });
        let tasks = listed(&whole).unwrap();
        assert_eq!(shown(&tasks), [("0", "read", Completed), ("a", "run", InProgress)]);
        assert!(listed(&json!({ "todos": "all" })).is_none());

        let adds = |tasks: &[Task], subject: &str, output: &str| {
            let input = json!({ "subject": subject, "description": "more" });
            added(tasks.to_vec(), &Tool { input, output: Some(output.into()), ..Tool::default() })
        };
        let tasks = adds(&[], "look", "Task #1 created successfully: look").unwrap();
        let tasks = adds(&tasks, "write", r#"{"task":{"id":"task-2"}}"#).unwrap();
        assert!(adds(&tasks, "lost", "no").is_none(), "one without a name cannot be changed later");
        assert_eq!(shown(&tasks), [("1", "look", Pending), ("task-2", "write", Pending)]);

        let alters = |tasks: &[Task], input: Value| altered(tasks.to_vec(), &input);
        let tasks = alters(&tasks, json!({ "taskId": "1", "status": "in_progress" })).unwrap();
        let tasks = alters(&tasks, json!({ "taskId": "task-2", "subject": "write it" })).unwrap();
        assert_eq!(shown(&tasks), [("1", "look", InProgress), ("task-2", "write it", Pending)]);
        let tasks = alters(&tasks, json!({ "taskId": 1, "status": "deleted" })).unwrap();
        let tasks = alters(&tasks, json!({ "taskId": "task-2", "status": "completed" })).unwrap();
        assert_eq!(shown(&tasks), [("task-2", "write it", Completed)]);
        assert!(alters(&tasks, json!({ "taskId": "9", "status": "completed" })).is_none(), "nobody knows it");
    }
}
