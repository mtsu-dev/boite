//! The cards that agents and the core put in a conversation, where nobody waits for the answer.

use super::{Held, answer, raise, settle};
use crate::{
    contacts,
    error::{Error, Result, log, refuse},
    messages::{self, Place},
    mochis, panel,
    store::{Db, Tx},
    team, threads, turns,
};
use api::{
    DONE, Done, MessageId, QuestionId, ThreadId, Time, TurnId,
    mails::AccessAsk,
    messages::{Head, MessageState, Part, Role},
    mochi_settings,
    questions::{AskAnswer, AskParams, Asked, DecisionAsk, Page, Question, QuestionAnswer, QuestionOption, SkipParams},
    settings::SettingAsk,
    threads::Thread,
    turns::Turn,
};
use rusqlite::Row;
use serde_json::json;

/// What a question has, whoever asks it.
#[derive(Default)]
pub struct Draw {
    pub text: String,
    pub options: Vec<QuestionOption>,
    pub allow_text: bool,
    pub multiple: bool,
    pub pressing: Option<bool>,
    pub setting: Option<SettingAsk>,
    pub agent_setting: Option<mochi_settings::Ask>,
    /// Its answer changes what a conversation runs on.
    pub model_switch: Option<bool>,
    pub open: Option<Page>,
    pub decision: Option<DecisionAsk>,
    pub mail_access: Option<AccessAsk>,
}

impl Draw {
    pub fn question(self, thread_id: ThreadId, turn_id: TurnId, created_at: Time) -> Question {
        let Self { text, options, allow_text, multiple, pressing, .. } = self;
        let Self { setting, agent_setting, model_switch, open, decision, mail_access, .. } = self;
        Question {
            id: QuestionId::new(),
            thread_id,
            turn_id,
            text,
            options,
            allow_text,
            multiple,
            r#async: None,
            pressing,
            setting,
            agent_setting,
            model_switch,
            open,
            decision,
            mail_access,
            created_at,
        }
    }
}

/// How the conversation shows a question that has no answer yet, and since when the agent waits for it.
pub fn part(asked: &Question, started_at: Option<Time>, finished_at: Option<Time>) -> Result<Part> {
    Ok(Part::Question {
        question_id: asked.id,
        text: asked.text.clone(),
        options: asked.options.clone(),
        allow_text: asked.allow_text,
        multiple: asked.multiple,
        answer: None,
        withdrawn: None,
        r#async: asked.r#async,
        started_at,
        finished_at,
        setting: asked.setting.as_ref().map(api::to_value).transpose()?,
        agent_setting: asked.agent_setting.as_ref().map(api::to_value).transpose()?,
        open: asked.open.clone(),
        decision: asked.decision.as_ref().map(api::to_value).transpose()?,
        mail_access: asked.mail_access.as_ref().map(api::to_value).transpose()?,
    })
}

/// An agent asks and works on.
pub fn ask(tx: &mut Tx, asked: AskParams) -> Result<AskAnswer> {
    ask_as(tx, asked, None)
}

pub fn ask_as(tx: &mut Tx, asked: AskParams, pressing: Option<bool>) -> Result<AskAnswer> {
    const LONGEST: usize = 2000;
    const MOST: usize = 12;
    let (text, thread_id) = (asked.text.trim().to_string(), asked.thread_id);
    if team::is_unattended(tx, thread_id)? {
        refuse!("Nobody reads this conversation to answer it. Say in your answer what you could not settle.");
    }
    if let Some(decision) = asked.decision.clone() {
        return Ok(AskAnswer { question_id: mochis::decide(tx, asked, decision)? });
    }
    if text.is_empty() || text.encode_utf16().count() > LONGEST {
        refuse!({ "field": "text" }, "text must hold 1 to {LONGEST} characters");
    }
    let is_label = |label: &String| !label.trim().is_empty() && label.encode_utf16().count() <= 200;
    if asked.options.len() > MOST || !asked.options.iter().all(is_label) {
        refuse!({ "field": "options" }, "options must be at most {MOST} labels of 1 to 200 characters");
    }
    if !asked.multiple.is_null() && !asked.multiple.is_boolean() {
        refuse!({ "field": "multiple" }, "multiple must be a boolean");
    }
    let option = |(index, label): (usize, String)| QuestionOption {
        id: (index + 1).to_string(),
        label: label.trim().into(),
        description: None,
    };
    let options: Vec<_> = asked.options.into_iter().enumerate().map(option).collect();
    let multiple = asked.multiple == true && options.len() > 1;
    let open = asked.open.map(page).transpose()?;
    let card = Draw { text, options, allow_text: true, multiple, pressing, open, ..Draw::default() };
    Ok(AskAnswer { question_id: draw(tx, thread_id, card)? })
}

/// A page that a card may open.
fn page(url: String) -> Result<Page> {
    if !panel::is_web(&url) {
        refuse!("open: expected a page, http or https, got {url}");
    }
    if panel::has_login(&url) {
        refuse!("open: an address with a user name or password in it is refused");
    }
    Ok(Page { url })
}

/// Puts a card in a message of its own, in the turn that runs or under the last one.
pub fn draw(tx: &mut Tx, thread_id: ThreadId, card: Draw) -> Result<QuestionId> {
    if tx.get::<Thread>(thread_id)?.archived {
        return Err(Error::Because("cannot ask on an archived thread".into(), json!({ "threadId": thread_id })));
    }
    let Some(Turn { id: turn_id, .. }) = turns::shown_last(tx, thread_id)? else {
        let why = "the thread has no turn to ask in yet";
        return Err(Error::Because(why.into(), json!({ "threadId": thread_id })));
    };
    let created_at = tx.now;
    let asked = Question { r#async: Some(true), ..card.question(thread_id, turn_id, created_at) };
    let id = asked.id;
    let head = Head {
        id: MessageId::new(),
        thread_id,
        turn_id,
        role: Role::Assistant,
        state: MessageState::Complete,
        created_at,
    };
    let place = Place { message: messages::add(tx, head, &[part(&asked, None, None)?])?, index: 0 };
    raise(tx, Held { asked, ask: String::new(), place, path: None, is_root: false })?;
    threads::count_asks(tx, thread_id)?;
    Ok(id)
}

/// A question that an older Boite had open, in a conversation whose words are here. It waits where it is drawn, and says
/// nothing again: whoever has to know heard of it there.
pub fn take_over(tx: &mut Tx, asked: Question) -> Result<()> {
    let sql = "SELECT message, idx FROM parts WHERE head ->> 'questionId' = ?2
        AND message IN (SELECT seq FROM messages WHERE turn = ?1)";
    let place = |row: &Row| Ok(Place { message: row.get(0)?, index: row.get::<_, i64>(1)? as usize });
    let Some(place) = tx.all(sql, (asked.turn_id, asked.id), place)?.pop() else {
        // Nobody can answer what no message shows, and nothing waits for it.
        log!("import: question {} of {} stays there: no message shows it", asked.id, asked.thread_id);
        return contacts::card_closed(tx, asked.id, None);
    };
    messages::edit(tx, place, |part| {
        if let Part::Question { answer, .. } = part {
            *answer = None;
        }
    })?;
    let thread = asked.thread_id;
    tx.emit_to(super::hearers_of_question::<Asked>(tx, thread)?, &Asked(asked.clone()));
    tx.put(&Held { asked, ask: String::new(), place, path: None, is_root: false })?;
    threads::count_asks(tx, thread)
}

/// What a question was about is settled without its answer.
pub fn take_back(tx: &mut Tx, question: QuestionId) -> Result<()> {
    let Some(held) = tx.find::<Held<Question>>(question)? else { return Ok(()) };
    settle(tx, &held, None)?;
    threads::count_asks(tx, held.asked.thread_id)
}

/// An agent takes back a card that it asked. It knows, so nothing is said to it, and the conversation shows who closed it.
pub fn withdraw(tx: &mut Tx, asked: SkipParams) -> Result<Done> {
    let SkipParams { thread_id, question_id: id } = asked;
    let held = tx.find::<Held<Question>>(id)?.filter(|held| held.asked.thread_id == thread_id);
    let Some(held) = held else {
        refuse!({ "questionId": id }, "no question {id} waits in this conversation; boite ask list has those that do");
    };
    let Question { r#async, setting, agent_setting, model_switch, mail_access, decision, .. } = &held.asked;
    let is_of_mail = mail_access.is_some() || decision.as_ref().is_some_and(|decision| decision.mail.is_some());
    let is_of_core = setting.is_some() || agent_setting.is_some() || model_switch.is_some() || is_of_mail;
    if r#async.is_none() || is_of_core || contacts::is_card(tx, id)? {
        refuse!({ "questionId": id }, "question {id} is not a card of boite ask: only the user closes it");
    }
    settle(tx, &held, None)?;
    messages::edit(tx, held.place, |part| {
        if let Part::Question { withdrawn, .. } = part {
            *withdrawn = Some(true);
        }
    })?;
    threads::count_asks(tx, thread_id)?;
    Ok(DONE)
}

/// What a card that waits in this conversation asks for.
pub fn asked(db: &Db, thread: ThreadId, question: QuestionId) -> Result<Option<SettingAsk>> {
    let held = db.find::<Held<Question>>(question)?.filter(|held| held.asked.thread_id == thread);
    Ok(held.and_then(|held| held.asked.setting))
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
