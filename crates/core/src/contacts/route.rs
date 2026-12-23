//! A conversation here writes to a contact that another machine of the group is linked to, and that has nothing of this
//! one. That machine keeps a [mailbox](super::mailboxes) for it: the contact reads who writes, and answers there.

use super::{Known, ask::why_off, carry, copies::Through, elsewhere, machines, mail, operations::Deliver};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{self, Member, ask, ask::Operation},
};
use api::{
    DONE, Time,
    contacts::{Target, Want},
    letters::{Correspondent, Letter, LetterStatus},
    none,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::value::{RawValue, to_raw_value};

/// What two machines of a group say of the contacts of one of them, as every version of Boite says it. Which of these
/// it comes with depends on the action.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Asked {
    pub action: String,
    /// The conversation that asks.
    #[serde(skip_serializing_if = "none")]
    pub from: Option<Correspondent>,
    #[serde(skip_serializing_if = "none")]
    pub core_id: Option<String>,
    #[serde(skip_serializing_if = "none")]
    pub operation: Option<String>,
    #[serde(skip_serializing_if = "none")]
    pub payload: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "none")]
    pub letter: Option<Letter>,
    /// Only how it stands is asked for.
    #[serde(skip_serializing_if = "none")]
    pub receipt: Option<bool>,
    #[serde(skip_serializing_if = "none")]
    pub id: Option<String>,
    /// When the contact came in at the machine that is linked to it. One that was removed and came back is another.
    #[serde(skip_serializing_if = "none")]
    pub admission: Option<Time>,
    /// What an agent asks through the home of the mochis, and whom, as it says it.
    #[serde(skip_serializing_if = "none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "none")]
    pub contact: Option<String>,
    #[serde(skip_serializing_if = "none")]
    pub target: Option<Aim>,
    #[serde(skip_serializing_if = "none")]
    pub want: Option<Want>,
    #[serde(skip_serializing_if = "none")]
    pub git_remote: Option<String>,
}

/// A conversation of the contact.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Aim {
    /// As an agent names it to the home: `<contact>/<id>`.
    Named(String),
    /// As the home names it to the machine that is linked to the contact.
    Known(Target),
}

/// The contact is away, and the machine that is linked to it does not wait for it.
#[derive(Default, Serialize, Deserialize)]
pub struct Later {
    #[serde(default)]
    pub retry: bool,
}

/// Something of what came with an action, which has to be there.
pub fn needed<T>(what: Option<T>, field: &str) -> Result<T> {
    what.ok_or_else(|| Error::Invalid(format!("route.{field}: expected one")))
}

/// Asks for what `through` says of the contact that has been one since then.
pub async fn ask(
    app: &'static App,
    known: &Known,
    through: &Through,
    since: Time,
    operation: &str,
    payload: Box<RawValue>,
) -> Result<Box<RawValue>> {
    let letter = if operation == Deliver::NAME { Some(parsed::<Letter>(&payload)?) } else { None };
    let writes = letter.as_ref().and_then(|letter| letter.from.thread_id.thread());
    let Some(thread) = writes.or(through.asks) else { refuse!("{operation}: no conversation asks for that") };
    let (member, from) = app.read(|view| {
        let from = mail::card(view, app, &view.get(thread)?)?;
        Ok((group::member(view, &through.machine)?, from))
    })?;
    let asked = Asked { from: Some(from), admission: Some(since), ..Asked::default() };
    let is_letter = letter.is_some();
    let asked = if let Some(letter) = letter {
        // The machine may keep what the contact said of it instead of the letter: it cannot carry that one again.
        let receipt = Some(letter.status != LetterStatus::Queued);
        Asked { action: "deliver".into(), letter: Some(letter), receipt, ..asked }
    } else {
        let (core_id, operation) = (Some(known.core_id.clone()), Some(operation.into()));
        Asked { action: "lookup".into(), core_id, operation, payload: Some(payload), ..asked }
    };
    let said = ask::ask::<ask::Route>(app, &member, &asked).await?;
    if is_letter && serde_json::from_str::<Later>(said.get()).is_ok_and(|later| later.retry) {
        return Err(Error::Unavailable(format!("{} does not answer {}", known.name, member.card.name)));
    }
    Ok(said)
}

fn parsed<T: DeserializeOwned>(payload: &RawValue) -> Result<T> {
    serde_json::from_str(payload.get()).map_err(|error| Error::Invalid(format!("letter: {error}")))
}

/// Another machine of the group asks for a contact of this one, or brings what a contact of its own answers.
pub async fn hear(app: &'static App, from: Member, asked: Asked) -> Result<Box<RawValue>> {
    match asked.action.as_str() {
        "contacts" => carry::offered(app, &from, asked),
        "lookup" => carry::lookup(app, &from, asked).await,
        "deliver" => carry::deliver(app, &from, asked).await,
        "return" => back(app, &from, asked).await,
        // What it says of its contacts has that too.
        "revoke" => Ok(to_raw_value(&DONE)?),
        "host-ask" => Ok(to_raw_value(&machines::filed(app, &from, asked)?)?),
        "held-ask" => Ok(to_raw_value(&machines::sent_for(app, &from, asked)?)?),
        "ask" => refuse!("route.ask: this machine has no mochi that asks contacts for others"),
        _ => refuse!("route.action: expected contacts, lookup, ask, host-ask, held-ask, deliver or return"),
    }
}

/// What a contact answers to a conversation here.
async fn back(app: &'static App, from: &Member, asked: Asked) -> Result<Box<RawValue>> {
    let (letter, since) = (needed(asked.letter, "letter")?, needed(asked.admission, "admission")?);
    if let Some(why) = why_off(app) {
        refuse!("{why}");
    }
    let known = app.read(|view| elsewhere::of(view, &from.card.core_id, &letter.from.core_id, since))?;
    let Some(known) = known else { refuse!("route: no matching initiating conversation") };
    Ok(to_raw_value(&mail::receive(app, known, letter).await?)?)
}
