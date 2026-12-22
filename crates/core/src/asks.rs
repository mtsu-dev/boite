//! What an agent waits for a person to say: permissions and questions.

use crate::{
    agent,
    error::{Result, refuse},
    messages::{self, Place},
    mochis, panel, push,
    router::Routes,
    settings::asked,
    store::{Db, Row, Tx},
    team, threads, turns,
};
use agents::{About, Ask, Command, Reply};
use api::{
    DONE, Done, MessageId, QuestionId, RequestId, ThreadId, Time, TurnId,
    messages::{Decision, Head, MessageState, Part, Role},
    mochi_settings,
    panel::Surface,
    permissions::{self, Permission, Requested, Resolved},
    questions::{
        self, Answered, AskAnswer, AskParams, Asked, DecisionAsk, Page, Question, QuestionAnswer, QuestionOption,
    },
    settings::SettingAsk,
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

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
    routes.write::<questions::Ask>(ask);
    routes.write::<questions::Answer>(|tx, given| {
        let Question { options, setting, agent_setting, decision, .. } =
            tx.get::<Held<Question>>(given.question_id)?.asked;
        let chosen = &given.answer.option_ids;
        if !options.iter().any(|option| *chosen == [&*option.id]) {
            if setting.is_some() || agent_setting.is_some() {
                refuse!("What becomes of a setting is not said here: change it, or refuse to.");
            }
            if decision.is_some() {
                refuse!("A decision is answered with Go or Not yet.");
            }
        }
        answer(tx, given.question_id, Some(given.answer))
    });
    routes.write::<questions::Skip>(|tx, given| answer(tx, given.question_id, None));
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

/// An agent asks. Gives the part that shows it in the conversation, for `place`.
pub fn open(
    tx: &mut Tx,
    thread_id: ThreadId,
    turn_id: TurnId,
    place: Place,
    Ask { id: ask, about }: Ask,
) -> Result<Part> {
    let created_at = tx.now;
    if team::is_unattended(tx, thread_id)? {
        let (reply, part) = refused(about, created_at);
        turns::tell(tx, thread_id, &Command::Answer { ask, reply })?;
        return Ok(part);
    }
    Ok(match about {
        About::Permission { tool: tool_name, input, description } => {
            let id = RequestId::new();
            let asked =
                Permission { id, thread_id, turn_id, tool_name: tool_name.clone(), input, description, created_at };
            tx.emit(&Requested(asked.clone()));
            push::permission(tx, &asked)?;
            team::permission(tx, thread_id, id)?;
            mochis::wants_permission(tx, &asked)?;
            tx.put(&Held { asked, ask, place })?;
            let started_at = Some(created_at);
            Part::Permission {
                request_id: id,
                tool_name,
                decision: None,
                unanswered: None,
                started_at,
                finished_at: None,
            }
        }
        About::Question { text, options, allow_text, multiple } => {
            let id = QuestionId::new();
            let asked = Question {
                id,
                thread_id,
                turn_id,
                text,
                options,
                allow_text,
                multiple,
                r#async: None,
                setting: None,
                agent_setting: None,
                model_switch: None,
                open: None,
                decision: None,
                created_at,
            };
            tx.emit(&Asked(asked.clone()));
            push::question(tx, &asked)?;
            team::asked(tx, &asked)?;
            mochis::asked(tx, &asked)?;
            tx.put(&Held { asked: asked.clone(), ask, place })?;
            let Question { text, options, .. } = asked;
            Part::Question {
                question_id: id,
                text,
                options,
                allow_text,
                multiple,
                answer: None,
                r#async: None,
                started_at: Some(created_at),
                finished_at: None,
                setting: None,
                agent_setting: None,
                open: None,
                decision: None,
            }
        }
    })
}

/// What becomes of a request that nobody will see: it is refused at once.
fn refused(about: About, now: Time) -> (Reply, Part) {
    let (started_at, finished_at) = (Some(now), Some(now));
    match about {
        About::Permission { tool: tool_name, .. } => {
            let (request_id, decision, unanswered) = (RequestId::new(), Some(Decision::Deny), Some(true));
            let part = Part::Permission { request_id, tool_name, decision, unanswered, started_at, finished_at };
            (Reply::Deny, part)
        }
        About::Question { text, options, allow_text, multiple } => {
            let (question_id, answer, r#async, setting) = (QuestionId::new(), None, None, None);
            let part = Part::Question {
                question_id,
                text,
                options,
                allow_text,
                multiple,
                answer,
                r#async,
                started_at,
                finished_at,
                setting,
                agent_setting: None,
                open: None,
                decision: None,
            };
            (Reply::Skipped, part)
        }
    }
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
    tx.emit(&Resolved { request_id, thread_id, decision: given });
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
        let asked = serde_json::from_value(json!({ "threadId": thread_id, "prompt": prompt }))?;
        turns::start_with(tx, asked, &typed, None)?;
    }
    threads::count_asks(tx, held.asked.thread_id)?;
    Ok(DONE)
}

/// The core answers for the person, who did what the question is about. A conversation that takes no prompt now is not
/// told.
pub fn answer_alone(tx: &mut Tx, question: QuestionId, given: QuestionAnswer) -> Result<()> {
    let held = tx.get::<Held<Question>>(question)?;
    let thread = held.asked.thread_id;
    if turns::check(tx, &tx.get(thread)?, None).is_ok() {
        return answer(tx, question, Some(given)).map(drop);
    }
    settle(tx, &held, Some(given))?;
    threads::count_asks(tx, thread)
}

/// What a person chose and wrote, as a sentence for the agent.
fn words(options: &[QuestionOption], answer: QuestionAnswer) -> String {
    let chosen =
        options.iter().filter(|option| answer.option_ids.contains(&option.id)).map(|option| option.label.clone());
    chosen.chain(answer.text).collect::<Vec<_>>().join(", ")
}

/// An agent asks and works on.
fn ask(tx: &mut Tx, asked: AskParams) -> Result<AskAnswer> {
    const LONGEST: usize = 4000;
    let (text, thread_id) = (asked.text.trim().to_string(), asked.thread_id);
    if team::is_unattended(tx, thread_id)? {
        refuse!("Nobody reads this conversation to answer it. Say in your answer what you could not settle.");
    }
    if let Some(decision) = asked.decision.clone() {
        return Ok(AskAnswer { question_id: mochis::decide(tx, asked, decision)? });
    }
    if text.is_empty() || text.chars().count() > LONGEST {
        refuse!("A question has 1 to {LONGEST} characters.");
    }
    let option = |(index, label): (usize, String)| QuestionOption {
        id: (index + 1).to_string(),
        label: label.trim().into(),
        description: None,
    };
    let options: Vec<_> = asked.options.into_iter().enumerate().map(option).collect();
    let multiple = asked.multiple && options.len() > 1;
    let open = asked.open.map(page).transpose()?;
    let question_id = draw(tx, thread_id, Draw { text, options, allow_text: true, multiple, open, ..Draw::default() })?;
    Ok(AskAnswer { question_id })
}

/// A page that a card may open.
fn page(url: String) -> Result<Page> {
    if !panel::is_web(&url) {
        refuse!("open: expected an http:// or https:// address, got {url}");
    }
    let host = url.split("://").nth(1).and_then(|rest| rest.split(['/', '?', '#']).next());
    if host.is_some_and(|host| host.contains('@')) {
        refuse!("open: an address with a user name or password in it is refused");
    }
    Ok(Page { url })
}

/// What a card of an agent that works on has.
#[derive(Default)]
pub struct Draw {
    pub text: String,
    pub options: Vec<QuestionOption>,
    pub allow_text: bool,
    pub multiple: bool,
    pub setting: Option<SettingAsk>,
    pub agent_setting: Option<mochi_settings::Ask>,
    /// Its answer changes what a conversation runs on.
    pub model_switch: Option<bool>,
    pub open: Option<Page>,
    pub decision: Option<DecisionAsk>,
}

/// Puts a card in a message of its own, in the turn that runs or under the last one.
pub fn draw(tx: &mut Tx, thread_id: ThreadId, card: Draw) -> Result<QuestionId> {
    if tx.get::<Thread>(thread_id)?.archived {
        refuse!("This conversation is archived: nobody would see the question.");
    }
    let last =
        "SELECT id FROM turns WHERE thread = ?1 ORDER BY status = 'running' DESC, queued DESC, rowid DESC LIMIT 1";
    let Some(turn_id) = tx.one::<TurnId>(last, [thread_id])? else { refuse!("Nothing was said here yet.") };
    let Draw { text, options, allow_text, multiple, setting, agent_setting, model_switch, open, decision } = card;
    let (id, r#async, created_at) = (QuestionId::new(), Some(true), tx.now);
    let question = Question {
        id,
        thread_id,
        turn_id,
        text,
        options,
        allow_text,
        multiple,
        r#async,
        setting,
        agent_setting,
        model_switch,
        open: open.clone(),
        decision,
        created_at,
    };
    let part = Part::Question {
        question_id: id,
        text: question.text.clone(),
        options: question.options.clone(),
        allow_text,
        multiple,
        answer: None,
        r#async,
        started_at: None,
        finished_at: None,
        setting: question.setting.as_ref().map(serde_json::to_value).transpose()?,
        agent_setting: question.agent_setting.as_ref().map(serde_json::to_value).transpose()?,
        open,
        decision: question.decision.as_ref().map(serde_json::to_value).transpose()?,
    };
    let head = Head {
        id: MessageId::new(),
        thread_id,
        turn_id,
        role: Role::Assistant,
        state: MessageState::Complete,
        created_at,
    };
    let place = Place { message: messages::add(tx, head, &[part])?, index: 0 };
    tx.emit(&Asked(question.clone()));
    push::question(tx, &question)?;
    // Its parent cannot answer those.
    if !question.is_for_owner() {
        team::asked(tx, &question)?;
    }
    mochis::asked(tx, &question)?;
    tx.put(&Held { asked: question, ask: String::new(), place })?;
    threads::count_asks(tx, thread_id)?;
    Ok(id)
}

/// What a question was about is settled without its answer.
pub fn take_back(tx: &mut Tx, question: QuestionId) -> Result<()> {
    let Some(held) = tx.find::<Held<Question>>(question)? else { return Ok(()) };
    settle(tx, &held, None)?;
    threads::count_asks(tx, held.asked.thread_id)
}

/// The person agreed with what a card of this conversation proposes: doing it, and telling the agent, is for the caller.
pub fn agreed(tx: &mut Tx, thread: ThreadId, question: QuestionId) -> Result<Option<SettingAsk>> {
    let held = tx.get::<Held<Question>>(question)?;
    if held.asked.thread_id != thread {
        refuse!("This card is not one of that conversation.");
    }
    settle(tx, &held, Some(QuestionAnswer { option_ids: vec!["applied".into()], ..QuestionAnswer::default() }))?;
    threads::count_asks(tx, thread)?;
    Ok(held.asked.setting)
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
