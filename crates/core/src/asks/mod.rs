//! What an agent waits for a person to say: permissions and questions.

mod cards;

pub use cards::{Draw, agreed, answer_alone, draw, take_back};

use crate::{
    agent,
    error::{Result, refuse},
    messages::{self, Place},
    mochis, push,
    router::Routes,
    settings::asked,
    store::{Db, Row, Tx},
    team, threads, turns,
};
use agents::{About, Ask, Command, Reply};
use api::{
    DONE, Done, QuestionId, RequestId, ThreadId, TurnId,
    messages::{Decision, Part},
    panel::Surface,
    permissions::{self, Permission, Requested, Resolved},
    questions::{self, Answered, Asked, Page, Question, QuestionAnswer, QuestionOption},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// What a command asks before it does something as root. It is no tool of an agent.
const ROOT: &str = "RootCommand";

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
        if given.always && given.decision == Decision::Deny {
            refuse!("always goes with allow: a deny is never remembered");
        }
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
    routes.write::<questions::Ask>(cards::ask);
    routes.write::<questions::Answer>(|tx, given| {
        check(&tx.get::<Held<Question>>(given.question_id)?.asked, &given.answer)?;
        answer(tx, given.question_id, Some(given.answer))
    });
    routes.write::<questions::Skip>(|tx, given| answer(tx, given.question_id, None));
}

/// Refuses an answer that says nothing to what was asked.
fn check(asked: &Question, given: &QuestionAnswer) -> Result<()> {
    let Question { options, setting, agent_setting, decision, .. } = asked;
    let (chosen, is_silent) = (&given.option_ids, given.text.as_deref().unwrap_or_default().is_empty());
    if !options.iter().any(|option| *chosen == [&*option.id]) {
        if setting.is_some() || agent_setting.is_some() {
            refuse!("What becomes of a setting is not said here: change it, or refuse to.");
        }
        if decision.is_some() {
            refuse!("A decision is answered with Go or Not yet.");
        }
    }
    if chosen.iter().any(|id| options.iter().all(|option| option.id != *id)) {
        refuse!("the question does not offer these options");
    }
    if chosen.len() > 1 && !asked.multiple {
        refuse!("the question takes one option");
    }
    if !is_silent && !asked.allow_text {
        refuse!("the question takes no free text");
    }
    if chosen.is_empty() && is_silent {
        refuse!("an answer needs an option or some text");
    }
    Ok(())
}

pub fn permissions(db: &Db, thread: Option<ThreadId>) -> Result<Vec<Permission>> {
    waiting::<Permission>(db, thread)
}

/// One that still waits.
pub fn permission(db: &Db, id: RequestId) -> Result<Option<Permission>> {
    Ok(db.find::<Held<Permission>>(id)?.map(|held| held.asked))
}

pub fn questions(db: &Db, thread: Option<ThreadId>) -> Result<Vec<Question>> {
    waiting::<Question>(db, thread)
}

/// What a question of a conversation, which still waits, has a person look at: its page, or what a decision is about.
pub fn shown_by(db: &Db, thread: ThreadId, id: QuestionId) -> Result<Surface> {
    let asked = db.find::<Held<Question>>(id)?.map(|held| held.asked).filter(|asked| asked.thread_id == thread);
    let shown = asked.and_then(|Question { open, decision, .. }| {
        let page = open.map(|Page { url }| Surface::Browser { url, artifact: None });
        page.or_else(|| decision?.review)
    });
    let Some(shown) = shown else { refuse!("questions.openPage: {id} is not a pending question with a page") };
    Ok(shown)
}

fn waiting<T>(db: &Db, thread: Option<ThreadId>) -> Result<Vec<T>>
where
    Held<T>: Row,
{
    let held = match thread {
        Some(thread) => db.rows::<Held<T>>("WHERE thread = ?1 ORDER BY rowid", [thread])?,
        None => db.rows::<Held<T>>("ORDER BY rowid", [])?,
    };
    Ok(held.into_iter().map(|held| held.asked).collect())
}

/// An agent asks. Gives the part that shows it in the conversation, for `place`. Where nobody would see it, it is refused
/// at once.
pub fn open(
    tx: &mut Tx,
    thread_id: ThreadId,
    turn_id: TurnId,
    place: Place,
    Ask { id: ask, about }: Ask,
) -> Result<Part> {
    let now = tx.now;
    let is_refused = team::is_unattended(tx, thread_id)?;
    let finished_at = is_refused.then_some(now);
    let (part, reply) = match about {
        About::Permission { tool: tool_name, input, description } => {
            let id = RequestId::new();
            let part = Part::Permission {
                request_id: id,
                tool_name: tool_name.clone(),
                decision: is_refused.then_some(Decision::Deny),
                unanswered: is_refused.then_some(true),
                started_at: Some(now),
                finished_at,
            };
            if !is_refused {
                let asked = Permission { id, thread_id, turn_id, tool_name, input, description, created_at: now };
                request(tx, Held { asked, ask: ask.clone(), place })?;
            }
            (part, Reply::Deny)
        }
        About::Question { text, options, allow_text, multiple } => {
            let card = Draw { text, options, allow_text, multiple, ..Draw::default() };
            let asked = card.question(thread_id, turn_id, now);
            let part = cards::part(&asked, Some(now), finished_at)?;
            if !is_refused {
                raise(tx, Held { asked, ask: ask.clone(), place })?;
            }
            (part, Reply::Skipped)
        }
    };
    if is_refused {
        turns::tell(tx, thread_id, &Command::Answer { ask, reply })?;
    }
    Ok(part)
}

/// Whoever may answer hears of it, and it waits from here on.
fn request(tx: &mut Tx, held: Held<Permission>) -> Result<()> {
    let asked = &held.asked;
    tx.emit(&Requested(asked.clone()));
    push::permission(tx, asked)?;
    team::permission(tx, asked.thread_id, asked.id)?;
    mochis::wants_permission(tx, asked)?;
    tx.put(&held)
}

/// The same for a question.
fn raise(tx: &mut Tx, held: Held<Question>) -> Result<()> {
    let asked = &held.asked;
    tx.emit(&Asked(asked.clone()));
    push::question(tx, asked)?;
    // Its parent cannot answer those.
    if !asked.is_for_owner() {
        team::asked(tx, asked)?;
    }
    mochis::asked(tx, asked)?;
    tx.put(&held)
}

/// The agent no longer waits: for the request it calls `ask`, or for anything when its turn is over.
pub fn withdraw(tx: &mut Tx, thread: ThreadId, ask: Option<&str>) -> Result<()> {
    let is_it = |held: &str| ask.is_none_or(|ask| ask == held);
    for held in tx.rows::<Held<Permission>>("WHERE thread = ?1", [thread])?.iter().filter(|held| is_it(&held.ask)) {
        decide(tx, held, Decision::Deny, true)?;
    }
    // A question nobody waits for stays open after the turn.
    let waited = "WHERE thread = ?1 AND NOT coalesce(data ->> 'async', 0)";
    for held in tx.rows::<Held<Question>>(waited, [thread])?.iter().filter(|held| is_it(&held.ask)) {
        settle(tx, held, None)?;
    }
    Ok(())
}

/// The mode that a person just chose answers what waits. What a command asks to do as root is still for them.
pub fn settle_all(tx: &mut Tx, thread: ThreadId, allows: bool) -> Result<()> {
    let (decision, reply) =
        if allows { (Decision::Allow, Reply::Allow { always: false }) } else { (Decision::Deny, Reply::Deny) };
    for held in tx.rows::<Held<Permission>>("WHERE thread = ?1", [thread])? {
        if held.asked.tool_name != ROOT {
            turns::tell(tx, thread, &Command::Answer { ask: held.ask.clone(), reply: reply.clone() })?;
            decide(tx, &held, decision, false)?;
        }
    }
    threads::count_asks(tx, thread)
}

/// An agent asks and works on: it hears the answer in its turn, or as the next prompt.
pub fn mention(tx: &mut Tx, thread: ThreadId, text: String, options: Vec<QuestionOption>) -> Result<()> {
    if !team::is_unattended(tx, thread)? {
        draw(tx, thread, Draw { text, options, allow_text: true, ..Draw::default() })?;
    }
    Ok(())
}

fn decide(tx: &mut Tx, held: &Held<Permission>, given: Decision, alone: bool) -> Result<()> {
    let &Permission { id: request_id, thread_id, .. } = &held.asked;
    tx.remove::<Held<Permission>>(request_id)?;
    team::closed(tx, thread_id, request_id)?;
    mochis::answered(tx, &request_id.to_string())?;
    let now = tx.now;
    messages::edit(tx, held.place, |part| {
        if let Part::Permission { decision, unanswered, finished_at, .. } = part {
            (*decision, *finished_at) = (Some(given), Some(now));
            *unanswered = alone.then_some(true);
        }
    })?;
    tx.emit(&Resolved { request_id, thread_id, decision: given, unanswered: alone.then_some(true) });
    Ok(())
}

pub fn answer(tx: &mut Tx, question: QuestionId, given: Option<QuestionAnswer>) -> Result<Done> {
    let held = tx.get::<Held<Question>>(question)?;
    settle(tx, &held, given.clone())?;
    if held.asked.model_switch.is_some() {
        agent::answered(tx, &held.asked, given)?;
    } else if held.asked.r#async.is_none() {
        let reply = given.map_or(Reply::Skipped, Reply::Answered);
        turns::tell(tx, held.asked.thread_id, &Command::Answer { ask: held.ask.clone(), reply })?;
    } else if let Some(answer) = given {
        let typed = answer.text.clone().unwrap_or_default();
        let thread_id = held.asked.thread_id;
        let words = match &held.asked {
            Question { setting: Some(setting), .. } => asked::words(setting, &answer),
            Question { agent_setting: Some(setting), .. } => mochis::outcome(tx, thread_id, setting, &answer)?,
            Question { decision: Some(decision), .. } => mochis::decided(tx, thread_id, question, decision, &answer)?,
            Question { options, .. } => words(options, answer),
        };
        if words.eq_ignore_ascii_case("go") {
            mochis::said_go(tx, thread_id)?;
        }
        let prompt = format!("> {}\n\n{words}", held.asked.text);
        if let Some(turn) = turns::running(tx, thread_id)? {
            turns::say_in_as(tx, &turn, prompt, &typed, vec![], None)?;
        } else {
            let asked = serde_json::from_value(json!({ "threadId": thread_id, "prompt": prompt }))?;
            turns::start_with(tx, asked, &typed, None)?;
        }
    }
    threads::count_asks(tx, held.asked.thread_id)?;
    Ok(DONE)
}

/// What a person chose and wrote, as a sentence for the agent.
fn words(options: &[QuestionOption], answer: QuestionAnswer) -> String {
    let chosen =
        options.iter().filter(|option| answer.option_ids.contains(&option.id)).map(|option| option.label.clone());
    chosen.chain(answer.text).collect::<Vec<_>>().join(", ")
}

/// Nobody answers in a conversation that goes away.
pub fn close_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.rows::<Held<Question>>("WHERE thread = ?1", [thread])?.iter().try_for_each(|held| settle(tx, held, None))
}

fn settle(tx: &mut Tx, held: &Held<Question>, given: Option<QuestionAnswer>) -> Result<()> {
    let &Question { id: question_id, thread_id, .. } = &held.asked;
    tx.remove::<Held<Question>>(question_id)?;
    team::closed(tx, thread_id, question_id)?;
    mochis::answered(tx, &question_id.to_string())?;
    let now = tx.now;
    messages::edit(tx, held.place, |part| {
        if let Part::Question { answer, started_at, finished_at, .. } = part {
            (*answer, *finished_at) = (Some(given.clone()), started_at.map(|_| now));
        }
    })?;
    tx.emit(&Answered { question_id, thread_id, answer: given });
    Ok(())
}
