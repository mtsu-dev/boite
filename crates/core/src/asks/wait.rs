//! An agent asks and waits, in one command, for the answer. It goes to that command alone, or to the agent as a message
//! where the command is gone.

use super::{Said, cards, say};
use crate::{
    App,
    error::{Result, log, refuse},
    hub::ClientId,
    router::Ctx,
    turns,
};
use api::{
    QuestionId,
    questions::{AskAndWaitParams, AskAnswer, WaitState, Waited},
    talk::WAIT,
};
use std::{collections::HashMap, time::Duration};

/// The questions that a command waits for.
pub type Awaited = HashMap<QuestionId, Place>;

pub struct Place {
    client: ClientId,
    /// What became of the question, and that the command has yet to take.
    came: Option<Came>,
}

/// What became of a question.
pub enum Came {
    Answer(Said),
    /// Nobody answers it any more.
    Closed,
}

/// While it is there, the answer to the question goes to the command.
struct Seat {
    app: &'static App,
    question: QuestionId,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let left = self.app.awaited.lock().remove(&self.question).and_then(|place| place.came);
        // What came as the command gave up is a message like any other answer.
        if let Some(came) = left {
            tell(self.app, came);
        }
    }
}

/// Whether a command waits for the answer. One that was killed leaves its place only later.
pub fn is_awaited(app: &App, question: QuestionId) -> bool {
    let client = app.awaited.lock().get(&question).map(|place| place.client);
    client.is_some_and(|client| app.hub.lock().knows(client))
}

/// Gives the command what became of its question.
pub fn give(app: &'static App, question: QuestionId, came: Came) {
    if let Some(place) = app.awaited.lock().get_mut(&question) {
        place.came = Some(came);
        return app.stirred.ring();
    }
    // It gave up since.
    tell(app, came);
}

fn tell(app: &'static App, came: Came) {
    let Came::Answer(said) = came else { return };
    let thread = said.thread_id;
    let Err(error) = app.write(|tx| say(tx, said)) else { return };
    log!("the answer to {thread}: {error:?}");
    // Its card looks answered.
    let line = format!("Your answer did not reach the agent: {}", error.problem().message);
    if let Err(error) = app.write(|tx| turns::note(tx, thread, line.into())) {
        log!("the note of it: {error:?}");
    }
}

/// Asks, and gives the answer if it comes in time. The command has its place from the change that asks on: nobody can
/// answer before.
pub async fn ask(ctx: Ctx, AskAndWaitParams { asked, timeout_ms }: AskAndWaitParams) -> Result<Waited> {
    if timeout_ms > WAIT {
        refuse!("timeoutMs: expected 0 to {WAIT}");
    }
    if asked.decision.is_some() {
        refuse!("decision: its answer is a message, which no command waits for");
    }
    let mut asks = None;
    ctx.app.write(|tx| {
        let AskAnswer { question_id: question } = cards::ask_as(tx, asked, Some(true))?;
        ctx.app.awaited.lock().insert(question, Place { client: ctx.client, came: None });
        asks = Some(Seat { app: ctx.app, question });
        Ok(())
    })?;
    let Some(seat) = asks else { refuse!("the question was not asked") };
    let read = ctx.app.stirred.watch(Duration::from_millis(timeout_ms), || {
        // Whoever left is told nothing: the answer is a message then.
        if !ctx.app.hub.lock().knows(ctx.client) {
            return Ok((None, true));
        }
        let came = ctx.app.awaited.lock().get_mut(&seat.question).and_then(|place| place.came.take());
        let is_over = came.is_some();
        Ok((came, is_over))
    });
    let (state, text) = match read.await?.0 {
        Some(Came::Answer(said)) => (WaitState::Answered, Some(said.read())),
        Some(Came::Closed) => (WaitState::Skipped, None),
        None => (WaitState::Waiting, None),
    };
    Ok(Waited { question_id: seat.question, state, text })
}
