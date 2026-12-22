//! An agent waits, in a command, for what another writes to it.

use super::{config, seen};
use crate::{
    App,
    error::{Result, refuse},
    letters,
    router::Ctx,
    store::Db,
    turns,
};
use api::{
    ThreadId,
    letters::{HERE, Letter, LetterStatus, Mode},
    talk::{Arrived, WAIT, WaitParams},
    threads::Thread,
};
use std::{pin::pin, time::Duration};
use tokio::time::{Instant, timeout_at};

/// A conversation whose agent waits in a command, and for whose letters if not for any.
pub type Waiting = (ThreadId, Option<ThreadId>);

/// While it is there, what the command waits for is not put in the turn of the agent as well.
struct Seat {
    app: &'static App,
    waiting: Waiting,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut all = self.app.waiting.lock();
        if let Some(at) = all.iter().position(|one| *one == self.waiting) {
            all.swap_remove(at);
        }
        drop(all);
        // What came as the command gave up is read like any other letter.
        if let Err(error) = self.app.write(|tx| turns::read_letters(tx, self.waiting.0)) {
            crate::error::log!("letters of {}: {error:?}", self.waiting.0);
        }
    }
}

/// Whether a command waits for this letter.
pub fn is_awaited(app: &App, letter: &Letter) -> bool {
    let is_for = |(reader, from): &Waiting| {
        *reader == letter.to.thread_id && from.is_none_or(|from| from == letter.from.thread_id)
    };
    app.waiting.lock().iter().any(is_for)
}

pub async fn wait(ctx: Ctx, asked: WaitParams) -> Result<Arrived> {
    let WaitParams { thread_id, from, timeout_ms } = asked;
    if timeout_ms > WAIT {
        refuse!("timeoutMs: expected 0 to {WAIT}");
    }
    if from.as_ref().is_some_and(|from| from.core_id != HERE) {
        refuse!("destination machine is not trusted for coordination");
    }
    let from = from.map(|from| from.thread_id);
    ctx.app.read(|view| may_wait(view, thread_id))?;
    ctx.app.waiting.lock().push((thread_id, from));
    let _seat = Seat { app: ctx.app, waiting: (thread_id, from) };
    let end = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        // Before looking, or what happens in between would be missed.
        let mut stirred = pin!(ctx.app.stirred.notified());
        stirred.as_mut().enable();
        if !ctx.app.hub.lock().knows(ctx.client) {
            return Ok(Arrived { letters: vec![] });
        }
        let letters = claim(ctx.app, thread_id, from)?;
        if !letters.letters.is_empty() || timeout_at(end, stirred).await.is_err() {
            return Ok(letters);
        }
    }
}

fn may_wait(db: &Db, thread: ThreadId) -> Result<()> {
    if db.get::<Thread>(thread)?.archived || config(db, thread)?.mode == Mode::Off {
        refuse!("recipient is unavailable or coordination is disabled");
    }
    Ok(())
}

/// The letters of others that wait, which count as read from here on.
fn claim(app: &'static App, reader: ThreadId, from: Option<ThreadId>) -> Result<Arrived> {
    app.write(|tx| {
        let reader = tx.get::<Thread>(reader)?;
        let mut letters = letters::ready(tx, &reader)?;
        letters.retain(|letter| !letters::is_family(letter) && from.is_none_or(|from| from == letter.from.thread_id));
        letters::deliver(tx, &reader, &letters)?;
        let read = |letter| seen(tx, &reader, Letter { status: LetterStatus::Delivered, ..letter });
        Ok(Arrived { letters: letters.into_iter().map(read).collect::<Result<_>>()? })
    })
}
