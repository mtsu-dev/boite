//! What the Operator shows its owner, who alone answers it. What a yes sets off is written on the card, whole, and
//! happens without another turn of the Operator. A card that closes without an answer hands its request back to it.

use super::{
    Operator,
    chat::catch_up,
    living, moved,
    settle::{self, Answer, connect, pending, settle},
    wake, why, work,
};
use crate::{
    App, asks,
    contacts::{
        Known, check,
        requests::{self, Kept, edit},
    },
    error::{Error, Result, log, refuse},
    projects,
    router::{Caller, Ctx},
    store::{Db, Tx},
    words::start,
};
use api::{
    QuestionId,
    contacts::{Decider, Direction, Near, NewWork, Plan, Request, Stage, WorkParams},
    questions::{QuestionAnswer, QuestionOption},
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const CARDS: &str = "contacts:cards";
/// How the options of a card are called, whatever they say.
pub const ACCEPT: &str = "accept";
pub const REFUSE: &str = "refuse";
pub const OPEN: &str = "yes";
pub const LEAVE: &str = "no";
/// Those that say yes.
pub const APPROVALS: [&str; 2] = [ACCEPT, OPEN];

/// What an open card is about, by the name of its question.
pub type Cards = BTreeMap<String, Card>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Card {
    /// Whether a project opens to the contact.
    Share { request_id: String, project_id: String },
    /// Whether what the request plans is done, or what it asks when it plans nothing.
    Owner { request_id: String },
    /// Whether work that the contact asked for in the chat starts. Once it `starts` the card is closed.
    Chat {
        work: WorkParams,
        #[serde(default)]
        starts: bool,
    },
}

impl Card {
    pub fn request(&self) -> Option<&str> {
        match self {
            Self::Share { request_id, .. } | Self::Owner { request_id } => Some(request_id),
            Self::Chat { .. } => None,
        }
    }
}

pub fn all(db: &Db) -> Result<Cards> {
    db.document(CARDS)
}

pub fn keep(tx: &mut Tx, cards: &Cards) -> Result<()> {
    tx.put_document(CARDS, cards)
}

/// Puts a card in the conversation of the Operator. Its request waits for the owner from here on.
pub fn draw(
    tx: &mut Tx,
    operator: Operator,
    card: Card,
    text: String,
    options: [(&str, String); 2],
) -> Result<QuestionId> {
    let options = options.map(|(id, label)| QuestionOption { id: id.into(), label, description: None }).into();
    let question = asks::draw(tx, operator.thread, asks::Draw { text, options, ..asks::Draw::default() })?;
    let mut cards = all(tx)?;
    if let Some(request) = card.request() {
        edit(tx, request, |request| request.shown.stage = Some(Stage::Owner))?;
    }
    cards.insert(question.to_string(), card);
    keep(tx, &cards)?;
    Ok(question)
}

/// Whether nobody but the owner answers a question: no other mochi does.
pub fn is_card(db: &Db, question: QuestionId) -> Result<bool> {
    Ok(all(db)?.contains_key(&question.to_string()))
}

/// What the owner reads of a plan: all that a new conversation is given, for a yes starts all of it.
pub fn plan_line(request: &Request, plan: &Plan) -> String {
    match plan {
        Plan::Connect { thread, project } => {
            let place = project.as_ref().map(|name| format!(" in {name}")).unwrap_or_default();
            format!(
                "its thread {} and {}{place} may write to each other",
                json!(request.from.title),
                json!(thread.title)
            )
        }
        Plan::Start { project, brief, .. } => {
            format!("a new thread starts in {} with the request above and this brief:\n{brief}", project.name)
        }
    }
}

/// The plan that puts who asked in touch with a conversation here.
pub fn to_connect(db: &Db, thread: &Thread) -> Result<Plan> {
    let project = projects::of(db, thread)?.map(|project| start(&project.name, 200));
    Ok(Plan::Connect { thread: Near { thread_id: thread.id.into(), title: start(&thread.title, 200) }, project })
}

/// The owner is asked about the one conversation that a request names, before the Operator has to look at it.
pub fn propose(tx: &mut Tx, known: &Known, request: &Request, thread: &Thread) -> Result<()> {
    let Some(operator) = living(tx)? else { refuse!("There is no Contacts mochi any more.") };
    let plan = to_connect(tx, thread)?;
    let line = plan_line(request, &plan);
    let text = format!("{} asks: {}\n\nIt named this thread. If you accept, {line}.", known.name, request.text);
    let options = [(ACCEPT, "Accept".into()), (REFUSE, "Refuse".into())];
    draw(tx, operator, Card::Owner { request_id: request.id.clone() }, text, options)?;
    edit(tx, &request.id, |request| request.shown.plan = Some(plan)).map(drop)
}

/// A request is over: nobody has to answer what was asked of the owner about it.
pub fn withdraw(tx: &mut Tx, request: &str) -> Result<()> {
    close(tx, |card| card.request() == Some(request))
}

/// The same of a plan alone, for another one takes its place or it is done: an earlier card shows what is not so any
/// more.
pub fn withdraw_plan(tx: &mut Tx, request: &str) -> Result<()> {
    close(tx, |card| matches!(card, Card::Owner { request_id } if request_id == request))
}

/// The chat with a contact goes to another machine: what a card asks the owner of it here is asked there. Gives the
/// messages that those were about.
pub fn part(tx: &mut Tx, contact: &str) -> Result<Vec<i64>> {
    let about = |card: &Card| match card {
        Card::Chat { work, starts: false } if work.core_id == contact => Some(work.mention),
        _ => None,
    };
    let mentions = all(tx)?.values().filter_map(about).collect();
    close(tx, |card| about(card).is_some())?;
    Ok(mentions)
}

fn close(tx: &mut Tx, is_one: impl Fn(&Card) -> bool) -> Result<()> {
    let (over, left): (Cards, Cards) = all(tx)?.into_iter().partition(|(_, card)| is_one(card));
    if over.is_empty() {
        return Ok(());
    }
    // Before they close, or each would hand its request back.
    keep(tx, &left)?;
    over.keys().filter_map(|id| id.parse().ok()).try_for_each(|question| asks::take_back(tx, question))
}

/// A question closed, with what the owner chose or with nothing. The request moves on before the Operator reads it.
pub fn closed(tx: &mut Tx, question: QuestionId, given: Option<&QuestionAnswer>) -> Result<()> {
    let mut cards = all(tx)?;
    let Some(card) = cards.remove(&question.to_string()) else { return Ok(()) };
    keep(tx, &cards)?;
    let chosen = given.and_then(|given| given.option_ids.first()).map(String::as_str);
    let request = card.request().map(str::to_string);
    match answered(tx, question, card, chosen) {
        Err(Error::Internal(error)) => Err(Error::Internal(error)),
        Err(error) => {
            log!("contacts: what the owner said on card {question} did nothing: {}", why(&error));
            request.map_or(Ok(()), |request| hand_back(tx, &request))
        }
        Ok(()) => Ok(()),
    }
}

/// The Operator has a request again, if it still waits.
fn hand_back(tx: &mut Tx, request: &str) -> Result<()> {
    if pending(tx, request, Direction::In).is_ok() {
        edit(tx, request, |request| request.shown.stage = Some(Stage::Bot))?;
    }
    Ok(())
}

fn answered(tx: &mut Tx, question: QuestionId, card: Card, chosen: Option<&str>) -> Result<()> {
    match (card, chosen) {
        (Card::Share { request_id, project_id }, Some(OPEN)) => {
            settle(tx, &request_id, Decider::Owner, Answer::Opened(project_id)).map(drop)
        }
        (Card::Owner { request_id }, Some(REFUSE)) => {
            settle(tx, &request_id, Decider::Owner, Answer::Refused(DECLINED.into())).map(drop)
        }
        (Card::Owner { request_id }, Some(ACCEPT)) => {
            check(tx)?;
            let Some(plan) = pending(tx, &request_id, Direction::In)?.shown.plan else {
                return allow(tx, &request_id).map(drop);
            };
            if let Next::Starts(work) = carry_out(tx, &request_id, plan)? {
                tx.then(move |app| start_later(app, request_id, *work));
            }
            Ok(())
        }
        (Card::Chat { work, .. }, chosen) => work::decided(tx, question, work, chosen),
        (Card::Share { request_id, .. } | Card::Owner { request_id }, _) => hand_back(tx, &request_id),
    }
}

/// What a contact reads when its owner said no and nothing more.
pub const DECLINED: &str = "The owner declined this request.";

/// What the owner said yes to is done, or takes a while.
enum Next {
    Done(Box<Request>),
    Starts(Box<NewWork>),
}

fn carry_out(tx: &mut Tx, id: &str, plan: Plan) -> Result<Next> {
    let settled = match plan {
        Plan::Connect { thread, .. } => match connect(tx, id, &thread.thread_id, Decider::Owner) {
            Err(Error::Internal(error)) => return Err(Error::Internal(error)),
            Err(error) => failed(tx, id, &error)?,
            Ok(settled) => settled,
        },
        // It has a plan, waits for the owner, and no card asks about it: that is how one that starts is told, after the
        // core stopped too.
        Plan::Start { project, brief, model, effort, worktree } => {
            return Ok(Next::Starts(Box::new(NewWork { project: project.id, brief, model, effort, worktree })));
        }
    };
    Ok(Next::Done(Box::new(settled)))
}

/// The owner says yes in the app to a request that the Operator has.
pub async fn accept(ctx: Ctx, id: String) -> Result<Request> {
    let next = ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        check(tx)?;
        let request = pending(tx, &id, Direction::In)?.shown;
        let Some(plan) = request.plan.clone() else {
            let allowed = allow(tx, &id)?;
            withdraw_plan(tx, &id)?;
            let text = format!(
                "The owner accepted request {id} from {}: settle it with boite contacts connect or start, without \
                 asking them again.",
                request.contact
            );
            wake(tx, format!("contacts-approved-{id}"), &text)?;
            return Ok(Next::Done(Box::new(allowed)));
        };
        if starts(tx, &request)? {
            refuse!({ "field": "id" }, "id: what {id} asks for is starting already");
        }
        withdraw_plan(tx, &id)?;
        edit(tx, &id, |request| request.shown.stage = Some(Stage::Owner))?;
        carry_out(tx, &id, plan)
    })?;
    match next {
        Next::Done(request) => Ok(*request),
        Next::Starts(work) => begin(ctx.app, &id, *work).await,
    }
}

/// The Operator may do what a request asks without a word of its owner.
fn allow(tx: &mut Tx, id: &str) -> Result<Request> {
    let request = edit(tx, id, |request| {
        (request.shown.stage, request.shown.approved) = (Some(Stage::Bot), Some(true));
    })?;
    request.map_or_else(|| pending(tx, id, Direction::In), Ok)?.view(tx)
}

/// Whether the conversation that the owner said yes to is on its way.
fn starts(db: &Db, request: &Request) -> Result<bool> {
    let is_about = |card: &Card| card.request() == Some(&request.id);
    Ok(request.stage == Some(Stage::Owner)
        && matches!(request.plan, Some(Plan::Start { .. }))
        && !all(db)?.values().any(is_about))
}

/// Starts the conversation of a plan. When that fails, the request is the Operator's again and it hears why.
async fn begin(app: &'static App, id: &str, work: NewWork) -> Result<Request> {
    let ctx = Ctx { app, caller: Caller::Core, client: 0 };
    let error = match settle::start(ctx, id.into(), work, Decider::Owner).await {
        Ok(started) => return Ok(started.request),
        Err(error) => error,
    };
    // It ended with this core, which is no failure of the plan: the next one [starts it](resume).
    if app.ending.borrow().is_some() {
        return Err(error);
    }
    if app.read(|view| check(view)).is_err() {
        app.write(|tx| hand_back(tx, id))?;
        return Err(error);
    }
    app.write(|tx| failed(tx, id, &error))
}

fn start_later(app: &'static App, id: String, work: NewWork) {
    host::task::spawn(async move {
        if let Err(error) = begin(app, &id, work).await {
            log!("contacts: request {id}: {}", why(&error));
        }
    });
}

/// A plan does not hold any more: its conversation is put away, or its project is gone.
fn failed(tx: &mut Tx, id: &str, error: &Error) -> Result<Request> {
    let contact = pending(tx, id, Direction::In)?.shown.contact;
    log!("contacts: the plan of request {id} did not run: {error:?}");
    let allowed = allow(tx, id)?;
    edit(tx, id, |request| request.shown.plan = None)?;
    let text = format!(
        "The owner accepted request {id} from {contact}, but your plan did not run: {}. Settle it another way with \
         boite contacts connect or start, without asking them again.",
        why(error)
    );
    wake(tx, format!("contacts-plan-{id}-{}", tx.now.0), &text)?;
    Ok(Request { plan: None, ..allowed })
}

/// The core starts. What was starting when it stopped starts again, and what waits for a card that is not there is the
/// Operator's.
pub fn resume(tx: &mut Tx) -> Result<()> {
    moved(tx)?;
    if living(tx)?.is_none() {
        return Ok(());
    }
    catch_up(tx)?;
    let cards = all(tx)?;
    let is_lost = |one: &Kept| {
        one.shown.stage == Some(Stage::Owner) && !cards.values().any(|card| card.request() == Some(&one.shown.id))
    };
    for Kept { shown, .. } in requests::all(tx)?.into_iter().filter(is_lost) {
        match shown.plan {
            Some(Plan::Start { project, brief, model, effort, worktree }) => {
                let work = NewWork { project: project.id, brief, model, effort, worktree };
                tx.then(move |app| start_later(app, shown.id, work));
            }
            _ => hand_back(tx, &shown.id)?,
        }
    }
    for (question, card) in cards {
        if let Card::Chat { work, starts: true } = card {
            tx.then(move |app| work::start_later(app, question, work));
        }
    }
    Ok(())
}
