//! The cards of a project: a person writes them, and so do the agents of its conversations. An agent claims that one
//! is done, and only a person confirms it.

use crate::{
    error::{Error, Result, refuse},
    hub::To,
    order, plugins,
    router::Routes,
    store::{Db, Document, Tx},
    token,
};
use api::{
    AGENT, Audience, DONE, Done, Event, ProjectId, ThreadId,
    threads::Thread,
    todos::{Add, AddParams, List, Remove, RemoveParams, Todo, TodoStatus, Update, UpdateParams, Updated},
};

/// Characters of a card, and cards an agent may leave waiting.
const LONGEST: usize = 2000;
const WAITING: usize = 200;

impl Document for Vec<Todo> {
    const NAME: &'static str = "todos";
    type Id = ProjectId;
}

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(|view, asked| {
        let (_, mut todos) = cards(view, asked.thread_id)?;
        todos.retain(|todo| todo.thread_id.is_none_or(|thread| !view.hides(thread)));
        Ok(todos)
    });
    routes.write::<Add>(add);
    routes.write::<Update>(update);
    routes.write::<Remove>(remove);
}

/// The project of a conversation and its cards.
fn cards(db: &Db, thread: ThreadId) -> Result<(ProjectId, Vec<Todo>)> {
    let Some(project) = db.get::<Thread>(thread)?.project_id else {
        refuse!("todos belong to a project, and this conversation has none");
    };
    Ok((project, Vec::of(db, project)?))
}

/// Takes over the cards that a project had elsewhere, in the place of those that `moved` there.
pub fn take_over(tx: &mut Tx, project: ProjectId, todos: Vec<Todo>, moved: &[&str]) -> Result<()> {
    let mut all = Vec::<Todo>::of(tx, project)?;
    all.retain(|here| !moved.contains(&&*here.id) && todos.iter().all(|there| there.id != here.id));
    all.extend(todos.into_iter().map(|todo| Todo { project_id: project, ..todo }));
    put(tx, project, all)
}

/// The open ones first and the newest of each first, which is how everybody sees them.
fn put(tx: &mut Tx, project_id: ProjectId, mut todos: Vec<Todo>) -> Result<()> {
    order::by_key(&mut todos, |todo| (todo.status, std::cmp::Reverse(todo.created_at)));
    todos.put(tx, project_id)?;
    let updated = Updated { project_id, todos };
    // An agent hears of its own project, and of no other.
    let agents = tx.app.hub.lock().agents();
    for thread in agents {
        if tx.find::<Thread>(thread)?.is_some_and(|thread| thread.project_id == Some(project_id)) {
            tx.emit_to(To::Audience(Audience::Watchers(thread), AGENT, Updated::NAME), &updated);
        }
    }
    tx.emit_without(updated, |Updated { project_id, todos }, hidden| {
        let is_known = |todo: &&Todo| todo.thread_id.is_none_or(|thread| !hidden.contains(&thread));
        Updated { project_id: *project_id, todos: todos.iter().filter(is_known).cloned().collect() }
    });
    Ok(())
}

/// The cards that an incognito conversation wrote go with it.
pub fn forget(tx: &mut Tx, project: ProjectId, thread: ThreadId) -> Result<()> {
    let mut todos = Vec::<Todo>::of(tx, project)?;
    let known = todos.len();
    todos.retain(|todo| todo.thread_id != Some(thread));
    if todos.len() < known { put(tx, project, todos) } else { Ok(()) }
}

fn add(tx: &mut Tx, AddParams { thread_id, text }: AddParams) -> Result<Todo> {
    let (project_id, mut todos) = cards(tx, thread_id)?;
    let waiting = todos.iter().filter(|todo| todo.status != TodoStatus::Done).count();
    if is_agent(tx) && waiting >= WAITING {
        refuse!(
            "an agent adds a card only while the project holds fewer than {WAITING} open or claimed cards, this one \
             has {waiting}"
        );
    }
    let todo = Todo {
        id: token::id::<12>("todo_"),
        project_id,
        text: written(&text)?,
        status: TodoStatus::Open,
        thread_id: Some(thread_id),
        plugin: plugins::actor(tx),
        created_at: tx.now,
        updated_at: tx.now,
    };
    todos.insert(0, todo.clone());
    put(tx, project_id, todos)?;
    Ok(todo)
}

fn update(tx: &mut Tx, asked: UpdateParams) -> Result<Todo> {
    let (project, mut todos) = cards(tx, asked.thread_id)?;
    let Some(todo) = todos.iter_mut().find(|todo| todo.id == asked.todo_id) else {
        return Err(unknown(&asked.todo_id));
    };
    let status = match &asked.status {
        Some(said) => match said.read() {
            Ok(status) => Some(status),
            Err(_) => refuse!("a todo is open, claimed, done, not {}", said.text().trim_matches('"')),
        },
        None => None,
    };
    if is_agent(tx) {
        match (todo.status, status) {
            (_, Some(TodoStatus::Done)) => {
                refuse!("todos.update status done is the owner's: an agent claims a card, the user confirms it")
            }
            (TodoStatus::Done, _) => {
                refuse!("todo {} is done: only the user reopens a card they confirmed", todo.id)
            }
            (TodoStatus::Claimed, Some(TodoStatus::Claimed)) => refuse!("todo {} is already claimed", todo.id),
            _ => {}
        }
    }
    if let Some(text) = &asked.text {
        todo.text = written(text)?;
    }
    todo.status = status.unwrap_or(todo.status);
    (todo.plugin, todo.updated_at) = (plugins::actor(tx), tx.now);
    // A card of everybody stays one.
    if !tx.app.hub.lock().live().is_private(asked.thread_id) {
        todo.thread_id = Some(asked.thread_id);
    }
    let todo = todo.clone();
    put(tx, project, todos)?;
    Ok(todo)
}

fn remove(tx: &mut Tx, RemoveParams { thread_id, todo_id }: RemoveParams) -> Result<Done> {
    let (project, mut todos) = cards(tx, thread_id)?;
    let known = todos.len();
    todos.retain(|todo| todo.id != todo_id);
    if todos.len() == known {
        return Err(unknown(&todo_id));
    }
    put(tx, project, todos)?;
    Ok(DONE)
}

fn is_agent(tx: &Tx) -> bool {
    tx.caller.is_agent()
}

fn unknown(id: &str) -> Error {
    Error::Refused(format!("unknown todo {id}"))
}

fn written(text: &str) -> Result<String> {
    let text = text.trim();
    match text.chars().count() {
        0 => refuse!({ "field": "text", "expected": format!("1 to {LONGEST} characters") }, "a todo needs text"),
        long if long > LONGEST => refuse!(
            { "field": "text", "expected": format!("1 to {LONGEST} characters") },
            "a todo is at most {LONGEST} characters, this one is {long}"
        ),
        _ => Ok(text.into()),
    }
}
