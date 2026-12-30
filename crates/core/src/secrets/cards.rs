//! The cards on which an agent asks a person for a key.
//!
//! A card is a part of the conversation, and a wait of whoever asked: it closes with an answer, when its time is over,
//! with its turn, and when nobody waits for it any more.

use super::{
    MINUTE, check_link, held, keep, set_timer,
    uses::{LARGEST, Value},
    wrong,
};
use crate::{
    error::{Error, Result, refuse},
    messages::{self, Place},
    push,
    router::Ctx,
    snooze,
    store::{Db, Row, Tx},
    threads, turns, words,
};
use api::{
    DONE, Done, Time,
    messages::Part,
    secrets::{
        AnswerParams, AskAnswer, AskParams, CardId, CardStatus, Lifetime, Requested, Resolved, SecretHeld, SecretRef,
        SecretRequest, Storage,
    },
    threads::Thread,
    turns::Turn,
};
use rusqlite::Params;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// How long a card waits when its agent does not say, and the longest it may, in minutes.
const PATIENCE: u32 = 10;
const LONGEST: u32 = 60;
/// How many cards are remembered after their answer, for an agent that asks for one again.
const REMEMBERED: u32 = 200;

/// A card. Its row outlives its answer, for an agent that asks for it again.
#[derive(Serialize, Deserialize)]
pub struct Card {
    #[serde(flatten)]
    pub request: SecretRequest,
    /// What the person chose, and until when that is.
    given: Option<(Lifetime, Option<Time>)>,
    /// The part of the conversation that shows it.
    place: Place,
}

impl Row for Card {
    const TABLE: &'static str = "secret_requests";
    const NAME: &'static str = "card for a key";
    type Id = CardId;

    fn id(&self) -> CardId {
        self.request.id.clone()
    }
}

/// Opens a card, and waits until it closes. One that nobody waits for any more closes by itself.
pub async fn ask(ctx: Ctx, asked: AskParams) -> Result<AskAnswer> {
    let app = ctx.app;
    let left = app.hub.lock().departure(ctx.client);
    let id = app.write(|tx| open(tx, asked))?;
    let (answer, is_last) = app.secrets.cards.wait(app, id.clone(), left, |view| outcome(view, &id)).await?;
    if let Some(answer) = answer {
        return Ok(answer);
    }
    if is_last {
        app.write(|tx| close_all(tx, CardStatus::Cancelled, "id = ?1", [id.to_string()]))?;
    }
    refuse!("secrets.ask: the connection closed before the card was answered");
}

/// How a card closed, or `None` while it waits. One that is not there went with its conversation.
fn outcome(db: &Db, id: &CardId) -> Result<Option<AskAnswer>> {
    let (outcome, r#ref, given) = match db.find::<Card>(id.clone())? {
        Some(Card { request, given, .. }) => (request.status, request.r#ref, given),
        None => (CardStatus::Cancelled, None, None),
    };
    let (lifetime, expires_at) = given.unzip();
    let answer = AskAnswer { request_id: id.clone(), outcome, r#ref, storage: Storage::Memory, lifetime, expires_at };
    Ok(Some(answer).filter(|answer| answer.outcome != CardStatus::Pending))
}

/// Gives the reason and the minutes of a card, if it is one that may be shown.
fn check(asked: &AskParams) -> Result<(&str, u32)> {
    let is_letter = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
    let AskParams { name, reason, .. } = asked;
    if !name.starts_with(|c: char| c.is_ascii_uppercase()) || name.len() > 64 || !name.chars().all(is_letter) {
        let why = "expected capitals, digits and _, starting with a letter, at most 64 characters";
        return Err(wrong("name", "^[A-Z][A-Z0-9_]{0,63}$", why));
    }
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(wrong("reason", "1..500 characters", "expected 1 to 500 characters"));
    }
    let minutes = asked.timeout_minutes.unwrap_or(PATIENCE);
    if !(1..=LONGEST).contains(&minutes) {
        return Err(wrong("timeoutMinutes", format!("1..{LONGEST}"), format!("expected 1 to {LONGEST}")));
    }
    if asked.replace {
        return Err(wrong("replace", false, "project secrets are no longer supported"));
    }
    Ok((reason, minutes))
}

fn open(tx: &mut Tx, asked: AskParams) -> Result<CardId> {
    let thread_id = asked.thread_id;
    if tx.get::<Thread>(thread_id)?.archived {
        refuse!(
            { "threadId": thread_id, "field": "archived", "expected": false },
            "cannot ask for a secret on an archived conversation"
        );
    }
    let (reason, minutes) = check(&asked)?;
    let reason = reason.to_string();
    let id = asked.request_id.unwrap_or_else(CardId::new);
    if let Some(card) = tx.find::<Card>(id.clone())? {
        if card.request.thread_id != thread_id {
            return Err(wrong("requestId", "a fresh id", "already used by another conversation"));
        }
        return Ok(id);
    }
    let Some(Turn { id: turn_id, .. }) = turns::running(tx, thread_id)? else {
        refuse!({ "threadId": thread_id }, "a secret card opens only while a turn runs");
    };
    let placeholder = words::start(asked.placeholder.unwrap_or_default().trim(), 200);
    let request = SecretRequest {
        id: id.clone(),
        thread_id,
        turn_id,
        name: asked.name,
        reason,
        placeholder: Some(placeholder).filter(|placeholder| !placeholder.is_empty()),
        status: CardStatus::Pending,
        r#ref: None,
        expires_at: tx.now + MINUTE * minutes,
        created_at: tx.now,
    };
    let part = Part::SecretRequest {
        request_id: id.to_string(),
        name: request.name.clone(),
        reason: request.reason.clone(),
        placeholder: request.placeholder.clone(),
        status: request.status,
        r#ref: None,
        expires_at: Some(request.expires_at),
        lifetime: None,
    };
    let place = messages::card(tx, thread_id, turn_id, part)?;
    tx.emit(&Requested(request.clone()));
    push::secret(tx, &request)?;
    tx.put(&Card { request, given: None, place })?;
    let old = "DELETE FROM secret_requests WHERE data ->> 'status' <> 'pending' AND rowid <=
        (SELECT rowid FROM secret_requests ORDER BY rowid DESC LIMIT 1 OFFSET ?1)";
    tx.execute(old, [REMEMBERED])?;
    threads::count_asks(tx, thread_id)?;
    snooze::end(tx, thread_id)?;
    set_timer(tx)?;
    Ok(id)
}

pub fn answer(tx: &mut Tx, answer: AnswerParams) -> Result<Done> {
    let AnswerParams { thread_id, request_id, .. } = answer;
    let is_it = |card: &Card| card.request.thread_id == thread_id && card.request.status == CardStatus::Pending;
    let Some(card) = tx.find::<Card>(request_id.clone())?.filter(is_it) else {
        let which = json!({
            "says": "secret-answered", "requestId": request_id, "field": "requestId", "expected": "an open card"
        });
        return Err(Error::Gone("this secret card was already answered or closed".into(), which));
    };
    if answer.declined {
        close(tx, card, CardStatus::Declined, None)?;
    } else {
        let link = "secrets.answer: a value does not travel in plain outside a private network; answer from the PC or over HTTPS";
        check_link(tx.app, tx.client, link)?;
        if answer.keep {
            return Err(wrong("keep", false, "Secret Drop is temporary and cannot keep project secrets"));
        }
        if card.request.expires_at <= tx.now {
            return Err(wrong("requestId", "an open card", "this secret card expired"));
        }
        let Some(typed) = answer.value else { return Err(wrong("value", "a string", "expected text")) };
        let limits = |start: &str| format!("{start}1 to {LARGEST} bytes");
        let value = Value::new(typed).ok_or_else(|| wrong("value", limits(""), limits("expected ")))?;
        let SecretRequest { turn_id, ref name, .. } = card.request;
        let held = held(SecretRef::new(""), request_id, thread_id, name, answer.lifetime, tx.now);
        close(tx, card, CardStatus::Saved, Some(&held))?;
        // Last: what fails before leaves nothing.
        keep(tx, turn_id, held, value);
        set_timer(tx)?;
    }
    threads::count_asks(tx, thread_id)?;
    Ok(DONE)
}

/// Writes on a card how it went, and tells whoever waits for it.
fn close(tx: &mut Tx, mut card: Card, now: CardStatus, held: Option<&SecretHeld>) -> Result<()> {
    let own = held.map(|held| held.r#ref.clone());
    card.request.status = now;
    card.request.r#ref.clone_from(&own);
    card.given = held.map(|held| (held.lifetime, held.expires_at));
    let given = held.map(|held| held.lifetime);
    messages::edit(tx, card.place, |part| {
        if let Part::SecretRequest { status, r#ref, lifetime, .. } = part {
            (*status, *r#ref, *lifetime) = (now, own.as_ref().map(ToString::to_string), given);
        }
    })?;
    let SecretRequest { id: request_id, thread_id, .. } = card.request.clone();
    tx.emit(&Resolved { request_id, thread_id, status: now, r#ref: own, lifetime: given });
    tx.put(&card)?;
    tx.then(|app| app.secrets.cards.ring());
    Ok(())
}

/// The cards that wait.
pub fn cards(db: &Db, filter: &str, params: impl Params) -> Result<Vec<Card>> {
    db.rows(&format!("WHERE data ->> 'status' = 'pending' AND {filter} ORDER BY rowid"), params)
}

/// The same for those of this filter, which nobody answered.
pub fn close_all(tx: &mut Tx, now: CardStatus, filter: &str, params: impl Params) -> Result<()> {
    for card in cards(tx, filter, params)? {
        let thread = card.request.thread_id;
        close(tx, card, now, None)?;
        threads::count_asks(tx, thread)?;
    }
    Ok(())
}
