//! What an agent waits for a person to say: permissions and questions.

pub mod always;
mod cards;
mod given;
pub mod own;
pub mod root;
mod wait;

pub use cards::{Draw, answer_alone, asked, draw, take_back, take_over};
pub use own::allowed;
pub use wait::Awaited;

use crate::{
    Caller, agent, contacts,
    error::{Error, Result, refuse},
    hub::To,
    messages::{self, Place},
    mochis, origin, push,
    router::Routes,
    secrets::pastes,
    settings::{self, asked},
    snooze,
    store::{Db, Row, Tx},
    team, threads, turns,
};
use agents::{About, Ask, Command, Reply};
use always::Grant;
use api::{
    Audience, DONE, Done, Event, QuestionId, RequestId, ThreadId, TurnId,
    messages::{Decision, Part, SentFrom},
    panel::Surface,
    permissions::{self, Permission, Requested, Resolved, Scope},
    questions::{self, Answered, Asked, Page, Question, QuestionAnswer, QuestionOption},
    threads::{PermissionMode, Thread},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use wait::Came;

/// A request as the clients see it, and all it takes to answer the agent.
#[derive(Serialize, Deserialize)]
struct Held<T> {
    #[serde(flatten)]
    asked: T,
    /// The agent's own name for it.
    ask: String,
    /// The part of the conversation that shows it.
    place: Place,
    /// The file that a call reaches.
    #[serde(default)]
    path: Option<PathBuf>,
    /// The system asks, for a [command](root) that an agent wants run as root. No agent can say so.
    #[serde(default)]
    is_root: bool,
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
    routes.read::<permissions::List>(|view, asked| {
        let mut all = permissions(view, asked.thread_id)?;
        all.retain(|asked| !view.hides(asked.thread_id));
        Ok(all)
    });
    routes.read::<questions::List>(|view, asked| {
        let mut all = questions(view, asked.thread_id)?;
        all.retain(|asked| !view.hides(asked.thread_id));
        Ok(all)
    });
    routes.write::<permissions::Answer>(|tx, given| {
        if given.always && given.decision == Decision::Deny {
            refuse!("always goes with allow: a deny is never remembered");
        }
        let held = tx.get::<Held<Permission>>(given.request_id)?;
        if given.always && held.is_root {
            return Err(Error::Invalid("a root command is allowed once: always is refused for it".into()));
        }
        if held.is_root && given.decision == Decision::Allow {
            // One that has the token of the owner or of a device is known by its hello alone.
            let is_plugin = matches!(tx.caller, Caller::Plugin(_))
                || tx.client.is_some_and(|client| tx.app.hub.lock().is_of_plugin(client));
            if is_plugin || origin::is_doubtful(tx) {
                let who = if is_plugin { "plugin" } else { "script" };
                refuse!(
                    "a {who} does not allow a root command: allow it on its card in Boite, or with boite allow in a \
                     terminal"
                );
            }
        }
        let rule = if given.always { Some(rule(&held.asked, given.scope)?) } else { None };
        grant(tx, &held, given.decision)?;
        if let Some(rule) = rule {
            for_good(tx, held.asked.thread_id, rule)?;
        }
        threads::count_asks(tx, held.asked.thread_id)?;
        Ok(DONE)
    });
    routes.write::<questions::Ask>(cards::ask);
    routes.call::<questions::AskAndWait, _>(wait::ask);
    routes.write_after::<questions::Answer>(given::keep_files, given::answer);
    routes.write::<questions::Withdraw>(cards::withdraw);
    routes.write::<questions::Skip>(|tx, given| {
        given::named(tx, given.thread_id, given.question_id)?;
        answer(tx, given.question_id, None)
    });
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
        About::Permission { tool: tool_name, input, description, path } => {
            let thread = tx.get::<Thread>(thread_id)?;
            let path = path.filter(|path| !path.trim().is_empty()).map(|path| Path::new(&thread.cwd).join(path));
            let (id, folder) = (RequestId::new(), path.as_deref().and_then(always::offered));
            let asked = Permission { id, thread_id, turn_id, tool_name, input, description, created_at: now, folder };
            let is_allowed = !is_refused && always::covers(tx, &thread, &asked, path.as_deref())?;
            let decision = if is_allowed { Some(Decision::Allow) } else { is_refused.then_some(Decision::Deny) };
            let part = Part::Permission {
                request_id: id,
                tool_name: asked.tool_name.clone(),
                decision,
                unanswered: is_refused.then_some(true),
                by_script: None,
                started_at: Some(now),
                finished_at: decision.map(|_| now),
            };
            if decision.is_none() {
                request(tx, Held { asked, ask: ask.clone(), place, path, is_root: false })?;
            }
            (part, decision.map(reply))
        }
        About::Question { text, options, allow_text, multiple, waits } => {
            let card = Draw { text, options, allow_text, multiple, ..Draw::default() };
            let asked = card.question(thread_id, turn_id, now);
            if is_refused {
                (cards::part(&asked, Some(now), finished_at)?, Some(Reply::Skipped))
            } else if waits || is_for_another(tx, thread_id)? || !settings::settings(tx)?.async_questions {
                let part = cards::part(&asked, Some(now), None)?;
                raise(tx, Held { asked, ask: ask.clone(), place, path: None, is_root: false })?;
                (part, None)
            } else {
                let asked = Question { r#async: Some(true), pressing: Some(true), ..asked };
                let part = cards::part(&asked, None, None)?;
                raise(tx, Held { asked, ask: String::new(), place, path: None, is_root: false })?;
                (part, Some(Reply::Later))
            }
        }
    };
    if let Some(reply) = reply {
        turns::tell(tx, thread_id, &Command::Answer { ask, reply })?;
    }
    Ok(part)
}

/// The windows that show what a conversation asks: where it is open, or its parent, which is where a person meets a
/// subagent.
fn hearers<E: Event>(db: &Db, id: ThreadId) -> Result<To> {
    let parent = db.find::<Thread>(id)?.and_then(|thread| thread.parent_thread_id);
    let family = parent.map_or(Audience::Watchers(id), |parent| Audience::Family(id, parent));
    Ok(To::Audience(family, E::HEARERS, E::NAME))
}

/// The same for a question. The page of a mochi shows those of its conversation, and does not open that.
fn hearers_of_question<E: Event>(db: &Db, id: ThreadId) -> Result<To> {
    let is_mochi = db.find::<Thread>(id)?.is_some_and(|thread| thread.agent_session_id.is_some());
    if is_mochi { Ok(To::Audience(Audience::Everyone, E::HEARERS, E::NAME)) } else { hearers::<E>(db, id) }
}

/// Whoever may answer hears of it, and it waits from here on.
fn request(tx: &mut Tx, held: Held<Permission>) -> Result<()> {
    let asked = &held.asked;
    tx.emit_to(hearers::<Requested>(tx, asked.thread_id)?, &Requested(asked.clone()));
    push::permission(tx, asked)?;
    team::permission(tx, asked.thread_id, asked.id)?;
    mochis::wants_permission(tx, asked)?;
    snooze::end(tx, asked.thread_id)?;
    tx.put(&held)
}

/// The same for a question.
fn raise(tx: &mut Tx, held: Held<Question>) -> Result<()> {
    let asked = &held.asked;
    tx.emit_to(hearers_of_question::<Asked>(tx, asked.thread_id)?, &Asked(asked.clone()));
    push::question(tx, asked)?;
    // Its parent cannot answer those.
    if !asked.is_for_owner() {
        team::asked(tx, asked)?;
    }
    mochis::asked(tx, asked)?;
    snooze::end(tx, asked.thread_id)?;
    tx.put(&held)
}

fn reply(given: Decision) -> Reply {
    match given {
        Decision::Allow => Reply::Allow { always: false },
        Decision::Deny => Reply::Deny,
    }
}

/// Whoever asked is told, and the conversation shows it.
fn grant(tx: &mut Tx, held: &Held<Permission>, given: Decision) -> Result<()> {
    if held.is_root {
        crate::root::answer(tx, &held.ask, given == Decision::Allow);
    } else if !own::is_own(held) {
        turns::tell(tx, held.asked.thread_id, &Command::Answer { ask: held.ask.clone(), reply: reply(given) })?;
    }
    decide(tx, held, given, false)
}

fn rule(asked: &Permission, scope: Option<Scope>) -> Result<Grant> {
    let folder = asked.folder.as_deref().filter(|_| scope == Some(Scope::Folder));
    if scope == Some(Scope::Folder) && folder.is_none() {
        let told = format!("scope 'folder' needs a request with a folder: request {} has no folder field", asked.id);
        return Err(Error::Invalid(told));
    }
    Ok(Grant::of(asked, folder))
}

/// From here on, and for what waits already.
fn for_good(tx: &mut Tx, thread: ThreadId, rule: Grant) -> Result<()> {
    for held in tx.rows::<Held<Permission>>("WHERE thread = ?1", [thread])? {
        if !held.is_root && rule.covers(&held.asked, held.path.as_deref()) {
            grant(tx, &held, Decision::Allow)?;
        }
    }
    let thread = tx.get::<Thread>(thread)?;
    always::remember(tx, &thread, rule)
}

/// The agent no longer waits: for the request it calls `ask`, or for anything when its turn is over.
pub fn withdraw(tx: &mut Tx, thread: ThreadId, ask: Option<&str>) -> Result<()> {
    let is_it = |held: &str| ask.is_none_or(|ask| ask == held);
    let permissions = tx.rows::<Held<Permission>>("WHERE thread = ?1", [thread])?;
    for held in permissions.iter().filter(|held| ask.is_none() || !held.is_root && is_it(&held.ask)) {
        if held.is_root {
            crate::root::answer(tx, &held.ask, false);
        }
        decide(tx, held, Decision::Deny, true)?;
    }
    // A question nobody waits for stays open after the turn.
    let waited = "WHERE thread = ?1 AND NOT coalesce(data ->> 'async', 0)";
    for held in tx.rows::<Held<Question>>(waited, [thread])?.iter().filter(|held| is_it(&held.ask)) {
        settle(tx, held, None)?;
    }
    Ok(())
}

/// The agent goes on with what it asked, by a rule of its own.
pub fn granted(tx: &mut Tx, thread: ThreadId, ask: &str) -> Result<()> {
    for held in tx.rows::<Held<Permission>>("WHERE thread = ?1", [thread])? {
        if !held.is_root && held.ask == ask {
            decide(tx, &held, Decision::Allow, false)?;
        }
    }
    Ok(())
}

/// A conversation has another mode: what waits for a permission that this mode gives or refuses by itself no longer does.
/// Its questions stay, and so do what [Boite asks](own) and a command that asks for the rights of the machine's owner.
pub fn settle_by_mode(tx: &mut Tx, thread: ThreadId, mode: PermissionMode) -> Result<()> {
    let given = match mode {
        PermissionMode::BypassPermissions | PermissionMode::Yolo => Decision::Allow,
        PermissionMode::Plan | PermissionMode::DontAsk => Decision::Deny,
        PermissionMode::Default | PermissionMode::AcceptEdits => return Ok(()),
    };
    let waiting = tx.rows::<Held<Permission>>("WHERE thread = ?1", [thread])?;
    for held in waiting.iter().filter(|held| !held.is_root && !own::is_own(held)) {
        grant(tx, held, given)?;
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
    let (left, is_script) = (alone.then_some(true), (!alone && origin::script(tx).is_some()).then_some(true));
    messages::edit(tx, held.place, |part| {
        if let Part::Permission { decision, unanswered, by_script, finished_at, .. } = part {
            (*decision, *finished_at) = (Some(given), Some(now));
            (*unanswered, *by_script) = (left, is_script);
        }
    })?;
    let done = Resolved { request_id, thread_id, decision: given, unanswered: left, by_script: is_script };
    tx.emit_to(hearers::<Resolved>(tx, thread_id)?, &done);
    if own::is_own(held) {
        own::tell(tx, request_id, (!alone).then_some(given));
    }
    Ok(())
}

/// Whether another agent waits for what comes of this turn: that of a subagent, whose questions close with it, the first
/// one of a conversation that an agent started, or one that an outside agent asked of a mochi. An answer that came later
/// would be too late for it.
fn is_for_another(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(team::is_child(db, &db.get(thread)?)?
        || agent::is_awaited(db, thread)?
        || mochis::remote::is_awaited(db, thread)?)
}

pub fn answer(tx: &mut Tx, question: QuestionId, given: Option<QuestionAnswer>) -> Result<Done> {
    told(tx, question, given.clone(), given)
}

/// The answers to a card that only a person gives: what they say yes to is done at once, or kept as their word.
fn approvals(db: &Db, asked: &Question) -> Result<&'static [&'static str]> {
    Ok(if asked.decision.is_some() {
        &["go"]
    } else if asked.model_switch.is_some() {
        &["once", "allow"]
    } else if contacts::is_card(db, asked.id)? {
        &contacts::APPROVALS
    } else {
        &[]
    })
}

/// The conversation keeps `given`, and `told` goes to the agent.
fn told(
    tx: &mut Tx,
    question: QuestionId,
    given: Option<QuestionAnswer>,
    told: Option<QuestionAnswer>,
) -> Result<Done> {
    let held = tx.get::<Held<Question>>(question)?;
    let typed = given.as_ref().and_then(|answer| answer.text.clone()).unwrap_or_default();
    let from = origin::script(tx);
    if let Some(answer) = given.as_ref().filter(|_| origin::is_doubtful(tx)) {
        let yes = approvals(tx, &held.asked)?;
        if answer.option_ids.iter().any(|id| yes.contains(&id.as_str())) {
            refuse!(
                "a script does not approve this card: only the user does, in Boite or with boite answer in a terminal"
            );
        }
    }
    let signed = |answer| QuestionAnswer { by_script: from.is_some().then_some(true), ..answer };
    let (given, told) = (given.map(signed), told.map(signed));
    settle(tx, &held, given)?;
    if held.asked.model_switch.is_some() {
        agent::answered(tx, &held.asked, told)?;
    } else if held.asked.r#async.is_none() {
        let reply = told.map_or(Reply::Skipped, Reply::Answered);
        turns::tell(tx, held.asked.thread_id, &Command::Answer { ask: held.ask.clone(), reply })?;
    } else if let Some(answer) = told {
        let thread_id = held.asked.thread_id;
        let words = match &held.asked {
            Question { setting: Some(setting), .. } => asked::words(setting, &answer),
            Question { agent_setting: Some(setting), .. } => mochis::outcome(tx, thread_id, setting, &answer)?,
            Question { decision: Some(decision), .. } => mochis::decided(tx, thread_id, question, decision, &answer)?,
            Question { mail_access: Some(_), .. } => mochis::mail::accessed(&answer),
            Question { options, .. } => words(options, answer),
        };
        // Only a person gives theirs.
        if words.eq_ignore_ascii_case("go") && from.is_none() {
            mochis::said_go(tx, thread_id)?;
        }
        let is_of_settings = held.asked.is_of_settings();
        let said = Said { thread_id, question: held.asked.text, words, typed, from };
        let turn = if wait::is_awaited(tx.app, question) { turns::running(tx, thread_id)? } else { None };
        // A command can outlive its turn, and nobody reads what it prints then.
        if let Some(turn) = turn.filter(|turn| turn.id == held.asked.turn_id) {
            let thread = tx.get::<Thread>(thread_id)?;
            pastes::send(tx, &thread, turn.id, &said.typed)?;
            pastes::lend(tx, thread_id, turn.id)?;
            tx.then(move |app| wait::give(app, question, Came::Answer(said)));
        } else if !(is_of_settings && team::has_ended(tx, thread_id)?) {
            say(tx, said)?;
        }
    }
    threads::count_asks(tx, held.asked.thread_id)?;
    Ok(DONE)
}

/// An answer on its way to an agent that did not wait for it.
pub struct Said {
    thread_id: ThreadId,
    question: String,
    words: String,
    /// What the person wrote of it themselves.
    typed: String,
    from: Option<SentFrom>,
}

impl Said {
    /// What a command that waited for it prints.
    fn read(self) -> String {
        origin::told(self.from.as_ref(), self.words)
    }
}

/// The agent hears it in its turn, or as the next prompt.
fn say(tx: &mut Tx, Said { thread_id, question, words, typed, from }: Said) -> Result<()> {
    let prompt = format!("> {question}\n\n{words}");
    if let Some(turn) = turns::running(tx, thread_id)? {
        turns::say_in_as(tx, &turn, prompt, &typed, vec![], &[], from)?;
    } else {
        let asked = api::from_value(&json!({ "threadId": thread_id, "prompt": prompt }))?;
        turns::start_with(tx, asked, &typed, from)?;
    }
    Ok(())
}

/// What a person chose, then on a line of its own what they wrote, for the agent.
fn words(options: &[QuestionOption], answer: QuestionAnswer) -> String {
    let label = options.iter().map(|option| (option.id.as_str(), option.label.as_str())).collect::<HashMap<_, _>>();
    let chosen = answer.option_ids.iter().map(|id| label.get(&**id).copied().unwrap_or(id));
    let chosen = chosen.collect::<Vec<_>>().join(", ");
    [chosen, answer.text.unwrap_or_default()].into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Nobody answers in a conversation that goes away, nor what an agent asked in a turn that was taken out.
pub fn close_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    close(tx, thread, |_| true)
}

/// A subagent ended: nobody reads what it asked. What it asked of a setting is still for a person to settle.
pub fn close_questions(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    close(tx, thread, |asked| !asked.is_of_settings())
}

fn close(tx: &mut Tx, thread: ThreadId, is_over: impl Fn(&Question) -> bool) -> Result<()> {
    let mut open = tx.rows::<Held<Question>>("WHERE thread = ?1", [thread])?;
    open.retain(|held| is_over(&held.asked));
    open.iter().try_for_each(|held| settle(tx, held, None))?;
    if open.is_empty() { Ok(()) } else { threads::count_asks(tx, thread) }
}

fn settle(tx: &mut Tx, held: &Held<Question>, given: Option<QuestionAnswer>) -> Result<()> {
    let &Question { id: question_id, thread_id, .. } = &held.asked;
    tx.remove::<Held<Question>>(question_id)?;
    team::closed(tx, thread_id, question_id)?;
    mochis::answered(tx, &question_id.to_string())?;
    contacts::card_closed(tx, question_id, given.as_ref())?;
    if given.is_none() && wait::is_awaited(tx.app, question_id) {
        tx.then(move |app| wait::give(app, question_id, Came::Closed));
    }
    // Or that change would wait for a card that is not there, and keep any other one out.
    if held.asked.model_switch.is_some() && given.is_none() {
        agent::answered(tx, &held.asked, None)?;
    }
    let now = tx.now;
    messages::edit(tx, held.place, |part| {
        if let Part::Question { answer, started_at, finished_at, .. } = part {
            (*answer, *finished_at) = (Some(given.clone()), started_at.map(|_| now));
        }
    })?;
    let to = hearers_of_question::<Answered>(tx, thread_id)?;
    tx.emit_to(to, &Answered { question_id, thread_id, answer: given });
    Ok(())
}
