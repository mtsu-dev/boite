//! The cards on which a person is asked whether an agent may look at a program.
//!
//! A card is a part of the conversation. Two captures of one kind and one program share it, and another kind never does:
//! who allowed a picture did not allow a live view. It closes with an answer, when its time is over, when its
//! conversation is put away, and when nobody waits for it any more.

use super::{allowlist, apps, key, process};
use crate::{
    App, artifacts,
    error::{Error, Result, refuse},
    messages::{self, Place},
    push,
    router::Ctx,
    snooze,
    store::{Db, Tx},
    team,
    threads::count_asks,
};
use api::{
    DONE, Done, MessageId, RequestId, ThreadId, Time,
    messages::{Head, MessageState, Part, Role},
    threads::Thread,
    windows::{AllowedApp, Answer, Ask, CaptureKind, ConsentParams, PATIENCE},
};
use host::windows::Window;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::sleep;

/// A card that is waited for. The journal keeps it until nobody does.
#[derive(Serialize, Deserialize)]
struct Card {
    ask: Ask,
    place: Place,
}

/// Those of a conversation.
fn document(thread: ThreadId) -> String {
    format!("window-cards/{thread}")
}

/// Asks a person, and waits for the answer. Gives whether the project allows the program from now on.
pub async fn ask(ctx: Ctx, thread: &Thread, window: &Window, kind: CaptureKind) -> Result<bool> {
    let (app, name) = (ctx.app, process(window));
    let left = app.hub.lock().departure(ctx.client);
    let Ask { request_id, expires_at, .. } = app.write(|tx| open(tx, thread, window, kind))?;
    let patience = Duration::from_millis((expires_at.0 - Time::now().0).max(0).unsigned_abs());
    let end = async {
        tokio::select! {
            () = left => {}
            () = sleep(patience) => {}
        }
    };
    let outcome = |db: &Db| match find(db, thread.id, request_id)? {
        // It went with its conversation.
        None => Ok(Some(Answer::Expired)),
        Some(card) => Ok(card.ask.answer),
    };
    let (answer, is_last) = app.windows.cards.wait(app, request_id, end, |view| outcome(view)).await?;
    if is_last {
        app.write(|tx| forget(tx, thread.id, request_id))?;
    }
    match answer {
        Some(Answer::Once) => Ok(false),
        Some(Answer::Always) => Ok(thread.project_id.is_some()),
        Some(Answer::Refuse) => refuse!("The person refused: {name} is not to be looked at."),
        Some(Answer::Expired) | None => refuse!("Nobody answered whether {name} may be looked at."),
    }
}

fn find(db: &Db, thread: ThreadId, id: RequestId) -> Result<Option<Card>> {
    let cards: Vec<Card> = db.document(&document(thread))?;
    Ok(cards.into_iter().find(|card| card.ask.request_id == id))
}

/// How many cards wait for the person.
pub fn waiting(db: &Db, thread: ThreadId) -> Result<usize> {
    let cards: Vec<Card> = db.document(&document(thread))?;
    Ok(cards.iter().filter(|card| card.ask.answer.is_none()).count())
}

/// Opens a card, or joins the one that asks the same already.
fn open(tx: &mut Tx, thread: &Thread, window: &Window, kind: CaptureKind) -> Result<Ask> {
    let mut cards: Vec<Card> = tx.document(&document(thread.id))?;
    let asks_it = |ask: &Ask| ask.answer.is_none() && ask.kind == kind && key(&ask.path) == key(&window.path);
    if let Some(card) = cards.iter().find(|card| asks_it(&card.ask)) {
        return Ok(card.ask.clone());
    }
    if team::is_unattended(tx, thread.id)? {
        refuse!("Nobody reads this conversation, so nobody can allow {} in it.", process(window));
    }
    let ask = Ask {
        request_id: RequestId::new(),
        kind,
        process: process(window),
        path: window.path.clone(),
        expires_at: tx.now + PATIENCE,
        answer: None,
    };
    let turn_id = artifacts::last_turn(tx, thread.id)?;
    let (role, state) = (Role::Assistant, MessageState::Complete);
    let head = Head { id: MessageId::new(), thread_id: thread.id, turn_id, role, state, created_at: tx.now };
    let place = Place { message: messages::add(tx, head, &[Part::WindowConsent(ask.clone())])?, index: 0 };
    push::capture(tx, thread.id, &ask)?;
    snooze::end(tx, thread.id)?;
    cards.push(Card { ask: ask.clone(), place });
    tx.put_document(&document(thread.id), &cards)?;
    count_asks(tx, thread.id)?;
    Ok(ask)
}

pub fn answer(tx: &mut Tx, asked: ConsentParams) -> Result<Done> {
    let ConsentParams { thread_id, request_id, answer } = asked;
    if answer == Answer::Expired {
        return Err(Error::Invalid("windows.consent: the answer is once, always or refuse".into()));
    }
    let Some(card) = find(tx, thread_id, request_id)?.filter(|card| card.ask.answer.is_none()) else {
        refuse!("This card is closed. The agent asks again if it still has to see the window.");
    };
    if let (Answer::Always, Some(project)) = (answer, tx.get::<Thread>(thread_id)?.project_id) {
        let (Ask { path, process, .. }, mut apps) = (card.ask, apps(tx, project)?);
        if !apps.iter().any(|app| key(&app.path) == key(&path)) {
            apps.push(AllowedApp { path, process, added_at: tx.now });
            tx.put_document(&allowlist(project), &apps)?;
        }
    }
    close(tx, thread_id, answer, |ask| ask.request_id == request_id)?;
    Ok(DONE)
}

/// Writes on the cards that still wait how it went, and tells whoever waits for them.
fn close(tx: &mut Tx, thread: ThreadId, now: Answer, which: impl Fn(&Ask) -> bool) -> Result<()> {
    let mut cards: Vec<Card> = tx.document(&document(thread))?;
    for card in cards.iter_mut().filter(|card| card.ask.answer.is_none() && which(&card.ask)) {
        card.ask.answer = Some(now);
        messages::edit(tx, card.place, |part| *part = Part::WindowConsent(card.ask.clone()))?;
    }
    if !cards.is_empty() {
        tx.put_document(&document(thread), &cards)?;
        count_asks(tx, thread)?;
        tx.then(|app| app.windows.cards.ring());
    }
    Ok(())
}

/// Nobody waits for a card any more.
fn forget(tx: &mut Tx, thread: ThreadId, id: RequestId) -> Result<()> {
    close(tx, thread, Answer::Expired, |ask| ask.request_id == id)?;
    let mut cards: Vec<Card> = tx.document(&document(thread))?;
    cards.retain(|card| card.ask.request_id != id);
    if cards.is_empty() {
        return tx.execute("DELETE FROM documents WHERE id = ?1", [document(thread)]).map(drop);
    }
    tx.put_document(&document(thread), &cards)
}

pub fn close_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    close(tx, thread, Answer::Expired, |_| true)
}

/// The agents that waited are gone with the core they asked.
pub fn recover(app: &'static App) -> Result<()> {
    app.write(|tx| {
        let threads = "SELECT substr(id, 14) FROM documents WHERE id LIKE 'window-cards/%'";
        for thread in tx.all(threads, [], |row| row.get(0))? {
            close_all(tx, thread)?;
        }
        tx.execute("DELETE FROM documents WHERE id LIKE 'window-cards/%'", []).map(drop)
    })
}
