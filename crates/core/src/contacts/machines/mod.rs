//! What the machines of one group tell each other of its contacts. The owner names one of them the home of the mochis:
//! the [Operator](super::operator) [lives there](home), the agents of the others [ask through it](relay), and one that
//! another machine still has is [put away](away).

mod away;
mod home;
mod relay;

pub use super::offer::Answer;
pub use away::{Live, put_away};
pub use home::{AWAY, COMING, elsewhere, lets_go, look, rested, settle, take_over};
pub use relay::{
    Relay, WITHDRAWN, Withdrawn, adopt, alias, as_ours, by_holder, cancel, home as through, late, leave, limit, part,
    tell_asker, tell_forward, wanted,
};

use super::{
    ask::is_off_there,
    check, handover, is_on,
    offer::{Batch, Of, Offer, Since},
    route::Asked,
};

use crate::{
    App,
    error::{Error, Result, log, refuse},
    group::{self, Member, ask, ask::Operation},
    store::Db,
};
use api::{
    Time,
    contacts::{Outcome, Request, Stage},
    is_false, none,
    talk::Contact,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How soon a machine is asked again that answered without doing what it was asked, at first and at most.
const SOON: i64 = 15_000;
const LATE: i64 = 5 * 60_000;
/// When an Operator that could not go to the home tries again.
const NEXT: i64 = 30_000;

/// All that one machine tells the home of the contacts, or hears from it, but what an agent [asks](Asked).
#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Hand {
    /// The Operator of that machine is on its way, unless one lives there already.
    Bot,
    /// Whether one lives there, and stays.
    Holds,
    /// The machine that was the home gives back what an agent of the other one asked.
    Reoffer { id: String },
    /// Nobody wants that any more.
    Withdraw { id: String },
    /// What became of a request.
    Answer {
        #[serde(deserialize_with = "api::apart")]
        request: Box<Request>,
        name: String,
        #[serde(default, deserialize_with = "api::apart")]
        threads: Vec<Contact>,
        #[serde(default, skip_serializing_if = "is_false")]
        own_end: bool,
    },
    /// The Operator chose who to ask.
    Forwarded { id: String, contact: String },
    /// A contact [goes](super::handing) there.
    #[serde(rename = "hand", deserialize_with = "api::apart")]
    Contact(Box<Offer>),
    /// What its owner and that of this machine wrote to each other.
    #[serde(deserialize_with = "api::apart")]
    Messages(Batch),
    /// The contact waits for the call of the new machine.
    Dial(Of),
    /// Its owner removed it.
    Cancel(Since),
    /// Whether it still is there, on its way.
    Pending(Since),
    #[serde(other)]
    Other,
}

/// How a request stands at the home. Without an `id` it is to be asked again.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filed {
    #[serde(default, skip_serializing_if = "none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    core_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    contact: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    stage: Option<Stage>,
    #[serde(default, skip_serializing_if = "none")]
    status: Option<Outcome>,
    #[serde(default, skip_serializing_if = "is_false")]
    retry: bool,
}

/// What another machine of the group said.
enum Said<T> {
    So(T),
    /// Its last word.
    No(String),
    /// Its owner turned the contacts off: it may say more once they are on again.
    Nothing,
}

async fn ask<O: Operation>(app: &'static App, member: &Member, body: &O::Body) -> Result<Said<O::Answer>> {
    const LIMIT: Duration = Duration::from_millis(3500);
    match ask::ask_within::<O>(app, member, body, LIMIT).await {
        Ok(answer) => Ok(Said::So(answer)),
        Err(Error::Refused(why)) if is_off_there(&why) => Ok(Said::Nothing),
        Err(Error::Refused(why)) => Ok(Said::No(why)),
        Err(error) => Err(error),
    }
}

/// The contacts went on or off.
pub fn switched(app: &'static App) {
    if let Err(error) = app.write(|tx| if is_on(tx) { settle(tx) } else { Ok(()) }) {
        log!("contacts: the machines of the group are not asked: {error:?}");
    }
}

/// Tells another machine all that waits for it of the contacts.
pub async fn hand_over(app: &'static App, member: &Member) -> Result<()> {
    if !app.read(|view| Ok(is_on(view)))? {
        return Ok(());
    }
    home::meet(app, member).await?;
    relay::hand_over(app, member).await
}

/// When a machine is to be told again of what still waits for it.
pub fn again(db: &Db, app: &App, member: &str) -> Result<Option<Time>> {
    if !is_on(db) {
        return Ok(None);
    }
    let now = Time::now();
    let asks = relay::since(db, app, member)?.map(|since| (now.0 - since.0).clamp(SOON, LATE));
    let moves = home::waits(db, member)?.then_some(NEXT);
    Ok(asks.into_iter().chain(moves).min().map(|wait| Time(now.0 + wait)))
}

/// Another machine of the group has something to say of the contacts.
pub async fn hear(app: &'static App, from: Member, hand: Hand) -> Result<Answer> {
    use Hand::{Cancel, Contact, Dial, Messages, Other, Pending};
    if matches!(hand, Contact(_) | Messages(_) | Dial(_) | Cancel(_) | Pending(_) | Other) {
        return handover::hear(app, from, hand).await;
    }
    let done = Answer { ok: true, ..Answer::default() };
    app.write(|tx| {
        check(tx)?;
        match hand {
            Hand::Bot => home::coming(tx, &from).map(|bot| Answer { bot: Some(bot), ..Answer::default() }),
            Hand::Holds => away::holds(tx).map(|bot| Answer { bot: Some(bot), ..Answer::default() }),
            Hand::Reoffer { id } => relay::taken_back(tx, &from, &id).map(|()| done),
            Hand::Withdraw { id } => relay::withdrawn(tx, &from, &id).map(|()| done),
            Hand::Forwarded { id, contact } => relay::forwarded(tx, &from, &id, &contact).map(|()| done),
            Hand::Answer { request, name, threads, own_end } => {
                let said = relay::Ended { name, threads, own_end };
                if !relay::heard_from(tx, &from, &request, &said)? {
                    relay::answered(tx, *request, &said)?;
                }
                Ok(done)
            }
            Contact(_) | Messages(_) | Dial(_) | Cancel(_) | Pending(_) | Other => Ok(Answer::default()),
        }
    })
}

/// An agent of another machine asks through this one.
pub fn filed(app: &'static App, from: &Member, asked: Asked) -> Result<Filed> {
    app.write(|tx| {
        check(tx)?;
        relay::file(tx, from, asked)
    })
}

/// The home has this one ask a contact that it is linked to.
pub fn sent_for(app: &'static App, from: &Member, asked: Asked) -> Result<Filed> {
    app.write(|tx| {
        check(tx)?;
        relay::send_for(tx, from, asked)
    })
}

/// The group of this machine, and the home of its mochis when the owner named one.
#[derive(Clone, PartialEq)]
struct Stand {
    group: String,
    home: Option<String>,
    /// Grows each time another machine is named.
    rev: u64,
}

fn stand(db: &Db) -> Result<Option<Stand>> {
    Ok(group::roster(db)?.map(|roster| Stand {
        group: roster.id,
        home: roster.bots_home.map(|home| home.0),
        rev: roster.bots_home_rev.unwrap_or_default(),
    }))
}

fn home_id(db: &Db) -> Result<Option<String>> {
    Ok(stand(db)?.and_then(|stand| stand.home))
}

/// Whether the mochis of the group live here.
pub fn is_home(db: &Db, app: &App) -> Result<bool> {
    Ok(home_id(db)?.as_ref() == Some(&app.keys.id))
}

/// The machines of the group but this one.
fn others(db: &Db, app: &App) -> Result<Vec<String>> {
    Ok(group::others(db, app)?.into_iter().map(|member| member.card.core_id).collect())
}

/// Refuses what only the home may say.
fn check_home(db: &Db, from: &Member) -> Result<()> {
    if home_id(db)?.as_ref() == Some(&from.card.core_id) {
        return Ok(());
    }
    refuse!("contact.hand: only the group's Mochis host reports a forward")
}
