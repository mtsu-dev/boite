//! The cards on which an agent asks a person for a key.
//!
//! A card is a part of the conversation, and a wait of whoever asked: it closes with an answer, when its time is over,
//! with its turn, and when nobody waits for it any more.

use super::{MINUTE, check_link, held, keep, set_timer, uses::Value};
use crate::{
    error::{Error, Result, refuse},
    messages::{self, Place},
    push,
    router::Ctx,
    snooze,
    store::{Db, Row, Tx},
    threads,
};
use api::{
    DONE, Done, MessageId, RequestId, Time, TurnId,
    messages::{Head, MessageState, Part, Role},
    secrets::{
        AnswerParams, AskAnswer, AskParams, CardStatus, Lifetime, Requested, Resolved, SecretHeld, SecretRef,
        SecretRequest, Storage,
    },
    threads::Thread,
};
use rusqlite::Params;
use serde::{Deserialize, Serialize};
use std::pin::pin;

/// How long a card waits when its agent does not say, and the longest it may, in minutes.
const PATIENCE: u32 = 10;
const LONGEST: u32 = 60;

/// A card. Its row outlives its answer until the turn is over, for an agent that asks for it again.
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
    type Id = RequestId;

    fn id(&self) -> RequestId {
        self.request.id
    }
}

/// Opens a card, and waits until it closes. One that nobody waits for any more closes by itself.
pub async fn ask(ctx: Ctx, asked: AskParams) -> Result<AskAnswer> {
    let app = ctx.app;
    let mut left = pin!(app.hub.lock().departure(ctx.client));
    let id = app.write(|tx| open(tx, asked))?;
    app.secrets.waiting.lock().push(id);
    let answer = loop {
        let mut closed = pin!(app.secrets.closed.notified());
        closed.as_mut().enable();
        match app.read(|view| outcome(view, id)) {
            Ok(None) => {}
            answer => break answer,
        }
        tokio::select! {
            () = closed => {}
            () = &mut left => break Ok(None),
        }
    };
    let is_last = {
        let mut waiting = app.secrets.waiting.lock();
        let own = waiting.iter().position(|card| *card == id);
        own.map(|own| waiting.swap_remove(own));
        !waiting.contains(&id)
    };
    if let Some(answer) = answer? {
        return Ok(answer);
    }
    if is_last {
        app.write(|tx| close_all(tx, CardStatus::Cancelled, "id = ?1", [id]))?;
    }
    refuse!("Whoever asked for this key is gone.");
}

/// How a card closed, or `None` while it waits. One that is not there went with its turn.
fn outcome(db: &Db, id: RequestId) -> Result<Option<AskAnswer>> {
    let (outcome, r#ref, given) = match db.find::<Card>(id)? {
        Some(Card { request, given, .. }) => (request.status, request.r#ref, given),
        None => (CardStatus::Cancelled, None, None),
    };
    let (lifetime, expires_at) = given.unzip();
    let answer = AskAnswer { request_id: id, outcome, r#ref, storage: Storage::Memory, lifetime, expires_at };
    Ok(Some(answer).filter(|answer| answer.outcome != CardStatus::Pending))
}

fn check(name: String, reason: &str, minutes: u32) -> Result<(String, String, u32)> {
    let (is_letter, reason) = (|c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_', reason.trim());
    if !name.starts_with(|c: char| c.is_ascii_uppercase()) || name.len() > 64 || !name.chars().all(is_letter) {
        refuse!("The name of a key takes capitals, digits and _, starts with a capital and has at most 64 of them.");
    }
    if reason.is_empty() || reason.chars().count() > 500 {
        refuse!("The reason has 1 to 500 characters.");
    }
    if !(1..=LONGEST).contains(&minutes) {
        refuse!("A card waits 1 to {LONGEST} minutes.");
    }
    Ok((name, reason.into(), minutes))
}

fn open(tx: &mut Tx, asked: AskParams) -> Result<RequestId> {
    let (thread_id, id) = (asked.thread_id, asked.request_id.unwrap_or_else(RequestId::new));
    if let Some(card) = tx.find::<Card>(id)? {
        if card.request.thread_id != thread_id {
            refuse!("Another conversation asked with this id.");
        }
        return Ok(id);
    }
    if tx.get::<Thread>(thread_id)?.archived {
        refuse!("This conversation is archived: nobody would see the card.");
    }
    let (name, reason, minutes) = check(asked.name, &asked.reason, asked.timeout_minutes.unwrap_or(PATIENCE))?;
    let running = "SELECT id FROM turns WHERE thread = ?1 AND status = 'running'";
    let Some(turn_id) = tx.one::<TurnId>(running, [thread_id])? else {
        refuse!("A key is asked for while a turn runs.");
    };
    let placeholder: String = asked.placeholder.unwrap_or_default().trim().chars().take(200).collect();
    let request = SecretRequest {
        id,
        thread_id,
        turn_id,
        name,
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
    let (role, state) = (Role::Assistant, MessageState::Complete);
    let head = Head { id: MessageId::new(), thread_id, turn_id, role, state, created_at: tx.now };
    let place = Place { message: messages::add(tx, head, &[part])?, index: 0 };
    tx.emit(&Requested(request.clone()));
    push::secret(tx, &request)?;
    tx.put(&Card { request, given: None, place })?;
    threads::count_asks(tx, thread_id)?;
    snooze::end(tx, thread_id)?;
    set_timer(tx)?;
    Ok(id)
}

pub fn answer(tx: &mut Tx, answer: AnswerParams) -> Result<Done> {
    let thread_id = answer.thread_id;
    let is_it = |card: &Card| card.request.thread_id == thread_id && card.request.status == CardStatus::Pending;
    let Some(card) = tx.find::<Card>(answer.request_id)?.filter(is_it) else {
        return Err(Error::NotFound("This card was already answered, or it is closed.".into()));
    };
    if answer.declined {
        close(tx, card, CardStatus::Declined, None)?;
    } else {
        check_link(tx.app, tx.client)?;
        if card.request.expires_at <= tx.now {
            refuse!("This card waited too long and is closed.");
        }
        let Some(typed) = answer.value else {
            return Err(Error::Invalid("secrets.answer: it takes a value, or that it is declined".into()));
        };
        let value = Value::new(typed)?;
        let SecretRequest { turn_id, ref name, .. } = card.request;
        let held = held(SecretRef::new(""), card.request.id, thread_id, name, answer.lifetime, tx.now);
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
    let SecretRequest { id: request_id, thread_id, .. } = card.request;
    tx.emit(&Resolved { request_id, thread_id, status: now, r#ref: own, lifetime: given });
    tx.put(&card)?;
    tx.then(|app| app.secrets.closed.notify_waiters());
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
