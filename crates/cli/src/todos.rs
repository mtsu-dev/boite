//! `boite todo` and `boite task`: what there is to do in a project, and what an agent does now.

use crate::boite::{Boite, Said};
use anyhow::{Result, anyhow};
use api::{
    Json,
    activity::{Change, ChangeParams, TasksChange, TasksGet, TasksParams, TasksSet},
    code,
    threads::{Task, TaskStatus, ThreadParams},
    todos::{Add, AddParams, List, Todo, TodoStatus, Update, UpdateParams},
};
use boite_core::tasks::changed;
use serde::Serialize;

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let todos = boite.call::<List>(ThreadParams { thread_id: boite.thread()? }).await?;
    said(&todos, todos.iter().map(card).collect(), "todos: none")
}

pub async fn add(boite: Boite) -> Result<Said> {
    let text = boite.text(0, "todo add needs a text")?;
    let todo = boite.call::<Add>(AddParams { thread_id: boite.thread()?, text }).await?;
    Said::new([card(&todo)], &todo)
}

pub async fn claim(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let (thread_id, todo_id) = (boite.thread()?, boite.word(0, "a todo id")?.into());
    let asked = UpdateParams { thread_id, todo_id, status: Some(Json::new(&TodoStatus::Claimed)), text: None };
    let todo = boite.call::<Update>(asked).await?;
    Said::new([card(&todo)], &todo)
}

fn card(todo: &Todo) -> String {
    format!("{} {} {}", todo.id, format!("{:?}", todo.status).to_lowercase(), todo.text)
}

pub async fn tasks(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    shown(&boite.call::<TasksGet>(ThreadParams { thread_id: boite.thread()? }).await?)
}

pub async fn add_task(boite: Boite) -> Result<Said> {
    let text = boite.text(0, "task add needs a text")?;
    change(boite, Change::Add { text }).await
}

pub async fn start(boite: Boite) -> Result<Said> {
    let id = one(&boite)?;
    change(boite, Change::Start { id }).await
}

pub async fn done(boite: Boite) -> Result<Said> {
    let id = one(&boite)?;
    change(boite, Change::Done { id }).await
}

pub async fn remove(boite: Boite) -> Result<Said> {
    let id = one(&boite)?;
    change(boite, Change::Remove { id }).await
}

pub async fn clear(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    change(boite, Change::Clear).await
}

fn one(boite: &Boite) -> Result<String> {
    boite.no_more_than(1)?;
    Ok(boite.word(0, "a task id")?.into())
}

async fn change(boite: Boite, change: Change) -> Result<Said> {
    let thread_id = boite.thread()?;
    let asked = ChangeParams { thread_id, change };
    let now = match boite.ask::<TasksChange>(&asked).await {
        // An older core only takes the whole list.
        Err(problem) if problem.code == code::UNKNOWN_METHOD => {
            let tasks = changed(boite.call::<TasksGet>(ThreadParams { thread_id }).await?, asked.change);
            let tasks = tasks.map_err(|refused| refused.into_anyhow())?;
            boite.call::<TasksSet>(TasksParams { thread_id, tasks }).await?
        }
        now => now.map_err(|problem| anyhow!(problem.message))?,
    };
    shown(&now.tasks)
}

fn shown(tasks: &[Task]) -> Result<Said> {
    let line = |task: &Task| {
        let mark = match task.status {
            TaskStatus::Pending => "[ ]",
            TaskStatus::InProgress => "[>]",
            TaskStatus::Completed => "[x]",
        };
        format!("{} {mark} {}", task.id, task.text)
    };
    said(&tasks, tasks.iter().map(line).collect(), "tasks: none")
}

fn said(value: &impl Serialize, mut lines: Vec<String>, none: &str) -> Result<Said> {
    if lines.is_empty() {
        lines.push(none.into());
    }
    Said::new(lines, value)
}
