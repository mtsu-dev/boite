//! What an agent waits for a person to say: permissions and questions.

use crate::{
    error::Result,
    messages::{self, Place},
    router::Routes,
    store::{Row, Tx, View},
    threads, turns,
};
use agents::{About, Ask, Command, Reply};
use api::{
    DONE, Done, QuestionId, RequestId, ThreadId, TurnId,
    messages::{Decision, Part},
    permissions::{self, Permission, Requested, Resolved},
    questions::{self, Answered, Asked, Question, QuestionAnswer},
};
use serde::{Deserialize, Serialize};

/// A request as the clients see it, and all it takes to answer the agent.
#[derive(Serialize, Deserialize)]
struct Held<T> {
    #[serde(flatten)]
    asked: T,
    /// The agent's own name for it.
    ask: String,
    /// The part of the conversation that shows it.
    place: Place,
}

impl Row for Held<Permission> {
    const TABLE: &'static str = "permissions";
    const NAME: &'static str = "permission waiting";
    type Id = RequestId;

    fn id(&self) -> RequestId {
        self.asked.id
    }
}

impl Row for Held<Question> {
    const TABLE: &'static str = "questions";
    const NAME: &'static str = "question waiting";
    type Id = QuestionId;

    fn id(&self) -> QuestionId {
        self.asked.id
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<permissions::List>(|view, asked| permissions(view, asked.thread_id));
    routes.read::<questions::List>(|view, asked| questions(view, asked.thread_id));
    routes.write::<permissions::Answer>(|tx, given| {
        let held = tx.get::<Held<Permission>>(given.request_id)?;
        let reply = match given.decision {
            Decision::Allow => Reply::Allow { always: given.always },
            Decision::Deny => Reply::Deny,
        };
        turns::tell(tx, held.asked.thread_id, &Command::Answer { ask: held.ask.clone(), reply })?;
        decide(tx, &held, given.decision, false)?;
        threads::count_asks(tx, held.asked.thread_id)?;
        Ok(DONE)
    });
    routes.write::<questions::Answer>(|tx, given| answer(tx, given.question_id, Some(given.answer)));
    routes.write::<questions::Skip>(|tx, given| answer(tx, given.question_id, None));
}

pub fn permissions(view: &View, thread: Option<ThreadId>) -> Result<Vec<Permission>> {
    waiting::<Permission>(view, thread)
}

pub fn questions(view: &View, thread: Option<ThreadId>) -> Result<Vec<Question>> {
    waiting::<Question>(view, thread)
}

fn waiting<T>(view: &View, thread: Option<ThreadId>) -> Result<Vec<T>>
where
    Held<T>: Row,
{
    let held = match thread {
        Some(thread) => view.rows::<Held<T>>("WHERE thread = ?1 ORDER BY rowid", [thread])?,
        None => view.rows::<Held<T>>("ORDER BY rowid", [])?,
    };
    Ok(held.into_iter().map(|held| held.asked).collect())
}

/// An agent asks. Gives the part that shows it in the conversation, for `place`.
pub fn open(
    tx: &mut Tx,
    thread_id: ThreadId,
    turn_id: TurnId,
    place: Place,
    Ask { id: ask, about }: Ask,
) -> Result<Part> {
    let created_at = tx.now;
    Ok(match about {
        About::Permission { tool: tool_name, input, description } => {
            let id = RequestId::new();
            let asked =
                Permission { id, thread_id, turn_id, tool_name: tool_name.clone(), input, description, created_at };
            tx.emit(&Requested(asked.clone()));
            tx.put(&Held { asked, ask, place })?;
            Part::Permission { request_id: id, tool_name, decision: None, unanswered: None }
        }
        About::Question { text, options, allow_text, multiple } => {
            let id = QuestionId::new();
            let asked =
                Question { id, thread_id, turn_id, text, options, allow_text, multiple, r#async: None, created_at };
            tx.emit(&Asked(asked.clone()));
            tx.put(&Held { asked: asked.clone(), ask, place })?;
            let Question { text, options, .. } = asked;
            Part::Question { question_id: id, text, options, allow_text, multiple, answer: None, r#async: None }
        }
    })
}

/// The agent no longer waits: for the request it calls `ask`, or for anything when its turn is over.
pub fn withdraw(tx: &mut Tx, thread: ThreadId, ask: Option<&str>) -> Result<()> {
    let is_it = |held: &str| ask.is_none_or(|ask| ask == held);
    for held in tx.rows::<Held<Permission>>("WHERE thread = ?1", [thread])?.iter().filter(|held| is_it(&held.ask)) {
        decide(tx, held, Decision::Deny, true)?;
    }
    for held in tx.rows::<Held<Question>>("WHERE thread = ?1", [thread])?.iter().filter(|held| is_it(&held.ask)) {
        settle(tx, held, None)?;
    }
    Ok(())
}

fn decide(tx: &mut Tx, held: &Held<Permission>, given: Decision, alone: bool) -> Result<()> {
    let &Permission { id: request_id, thread_id, .. } = &held.asked;
    tx.remove::<Held<Permission>>(request_id)?;
    messages::edit(tx, held.place, |part| {
        if let Part::Permission { decision, unanswered, .. } = part {
            *decision = Some(given);
            *unanswered = alone.then_some(true);
        }
    })?;
    tx.emit(&Resolved { request_id, thread_id, decision: given });
    Ok(())
}

fn answer(tx: &mut Tx, question: QuestionId, given: Option<QuestionAnswer>) -> Result<Done> {
    let held = tx.get::<Held<Question>>(question)?;
    let reply = given.clone().map_or(Reply::Skipped, Reply::Answered);
    turns::tell(tx, held.asked.thread_id, &Command::Answer { ask: held.ask.clone(), reply })?;
    settle(tx, &held, given)?;
    threads::count_asks(tx, held.asked.thread_id)?;
    Ok(DONE)
}

fn settle(tx: &mut Tx, held: &Held<Question>, given: Option<QuestionAnswer>) -> Result<()> {
    let &Question { id: question_id, thread_id, .. } = &held.asked;
    tx.remove::<Held<Question>>(question_id)?;
    messages::edit(tx, held.place, |part| {
        if let Part::Question { answer, .. } = part {
            *answer = Some(given.clone());
        }
    })?;
    tx.emit(&Answered { question_id, thread_id, answer: given });
    Ok(())
}
