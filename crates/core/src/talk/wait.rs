//! An agent waits, in a command, for what another writes to it.

use super::{config, seen, signed};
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
    letters::{End, Letter, LetterStatus, Mode},
    talk::{Arrived, Seen, WAIT, WaitParams},
    threads::Thread,
};
use std::time::Duration;

/// A conversation whose agent waits in a command, and for whose letters if not for any.
pub type Waiting = (ThreadId, Option<End>);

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
        letter.to.thread_id == *reader && from.as_ref().is_none_or(|from| *from == letter.from.thread_id)
    };
    app.waiting.lock().iter().any(is_for)
}

pub async fn wait(ctx: Ctx, asked: WaitParams) -> Result<Arrived> {
    let WaitParams { thread_id, from, timeout_ms } = asked;
    if timeout_ms > WAIT {
        refuse!("timeoutMs: expected 0 to {WAIT}");
    }
    let from = from.map(|from| from.thread_id);
    ctx.app.read(|view| may_wait(view, thread_id))?;
    ctx.app.waiting.lock().push((thread_id, from.clone()));
    let _seat = Seat { app: ctx.app, waiting: (thread_id, from.clone()) };
    let read = ctx.app.stirred.watch(Duration::from_millis(timeout_ms), || {
        // Whoever left is told nothing, so that nothing counts as read.
        if !ctx.app.hub.lock().knows(ctx.client) {
            return Ok((vec![], true));
        }
        let letters = claim(ctx.app, thread_id, from.as_ref())?;
        let is_any = !letters.is_empty();
        Ok((letters, is_any))
    });
    let sign = |seen: Seen| Seen { letter: signed(ctx.app, seen.letter), ..seen };
    Ok(Arrived { letters: read.await?.0.into_iter().map(sign).collect() })
}

fn may_wait(db: &Db, thread: ThreadId) -> Result<()> {
    if db.get::<Thread>(thread)?.archived || config(db, thread)?.mode == Mode::Off {
        refuse!("recipient is unavailable or coordination is disabled");
    }
    Ok(())
}

/// The letters of others that wait, which count as read from here on.
fn claim(app: &'static App, reader: ThreadId, from: Option<&End>) -> Result<Vec<Seen>> {
    app.write(|tx| {
        let reader = tx.get::<Thread>(reader)?;
        let mut letters = letters::ready(tx, &reader)?;
        letters.retain(|letter| !letters::is_family(letter) && from.is_none_or(|from| *from == letter.from.thread_id));
        letters.truncate(letters::AT_ONCE);
        letters::deliver(tx, &reader, &letters)?;
        let read = |letter| seen(tx, &reader, Letter { status: LetterStatus::Delivered, ..letter });
        letters.into_iter().map(read).collect()
    })
}
