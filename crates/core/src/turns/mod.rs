//! Turns: a prompt, and the work it starts.
//!
//! A turn is queued, then [begins](begin) when its conversation is free, then [ends](finish). What an agent has to be
//! told waits in the journal ([`tell`]) until the [`session`] of its conversation hands it over.

mod run;
mod session;

pub use session::{Sessions, abandon, cut, recover, review};

use crate::{
    asks,
    error::{Result, refuse},
    messages,
    router::Routes,
    store::{Db, Row, Tx},
    threads,
    timers::{self, Timer},
};
use agents::{Command, Prompt};
use api::{
    Audience, MessageId, ThreadId, Time, TurnId,
    messages::{Attachment, Head, MessageState, Role},
    scheduler::{self, Queued, Running, Schedule},
    threads::{Phase, Thread, ThreadStatus, TitleSource},
    turns::{
        Execution, Finished, Start, StartParams, Started, Steer, SteerParams, Steered, Stop, StopParams, Stopped, Turn,
        TurnStatus, Usage,
    },
};
use std::time::Duration;

/// How long a client may repeat a request whose answer it lost.
const REPEATED: Duration = Duration::from_secs(24 * 60 * 60);

impl Row for Turn {
    const TABLE: &'static str = "turns";
    const NAME: &'static str = "turn";
    type Id = TurnId;

    fn id(&self) -> TurnId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.schedule_changed();
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<scheduler::Get>(|view, _| schedule(view));
    routes.write::<Start>(start);
    routes.write::<Steer>(steer);
    routes.write::<Stop>(|tx, StopParams { thread_id, expected_turn_id }| {
        let turn =
            active(tx, thread_id)?.into_iter().find(|turn| expected_turn_id.is_none_or(|expected| expected == turn.id));
        turn.as_ref().map(|turn| stop(tx, turn)).transpose()?;
        Ok(Stopped { stopped: turn.is_some() })
    });
}

/// What runs and what waits, across every conversation.
pub fn schedule(db: &Db) -> Result<Schedule> {
    let mut schedule = Schedule::default();
    for turn in db.rows::<Turn>("WHERE status = 'queued' OR status = 'running' ORDER BY queued", [])? {
        let Turn { id: turn_id, thread_id, queued_at, started_at, .. } = turn;
        match started_at {
            Some(started_at) => schedule.running.push(Running { turn_id, thread_id, started_at }),
            None => {
                let position = schedule.queued.len();
                schedule.queued.push(Queued { turn_id, thread_id, position, queued_at });
            }
        }
    }
    Ok(schedule)
}

/// The turns of a conversation that are not over: the one that runs, then those that wait for it.
fn active(db: &Db, thread: ThreadId) -> Result<Vec<Turn>> {
    db.rows(
        "WHERE thread = ?1 AND (status = 'queued' OR status = 'running') ORDER BY status = 'queued', queued, rowid",
        [thread],
    )
}

pub fn start(tx: &mut Tx, asked: StartParams) -> Result<Turn> {
    if let Some(turn) = made(tx, asked.client_request_id.as_deref())? {
        return tx.get(turn);
    }
    let thread = tx.get::<Thread>(asked.thread_id)?;
    if thread.archived {
        refuse!("This conversation is archived. Bring it back to write in it.");
    }
    if asked.expected_selection_version.is_some_and(|seen| seen != thread.selection_version) {
        refuse!("The account or the model of this conversation has just changed. Check them, then send it again.");
    }
    tx.app.providers.get(&thread.provider_id)?.runnable()?;

    let turn = Turn {
        id: TurnId::new(),
        thread_id: thread.id,
        status: TurnStatus::Queued,
        queued_at: tx.now,
        started_at: None,
        finished_at: None,
        usage: None,
        error: None,
        checkpoint: None,
        execution: Execution {
            provider_id: thread.provider_id.clone(),
            account_id: thread.account_id,
            model: thread.model.clone(),
            effort: thread.effort.clone(),
            speed: thread.speed.clone(),
            permission_mode: thread.permission_mode,
            session_id: thread.session_id.clone(),
            session_generation: thread.session_generation,
            selection_version: thread.selection_version,
            effective_model: None,
        },
    };
    let title = if thread.title_source == TitleSource::Prompt && thread.last_user_message_at.is_none() {
        threads::title(&asked.prompt)
    } else {
        None
    };
    threads::forget_rewound(tx, thread.id)?;
    say(tx, &turn, asked.prompt, asked.attachments)?;
    tx.put(&turn)?;
    let now = tx.now;
    tx.edit(thread.id, |thread: &mut Thread| {
        thread.title = title.unwrap_or(std::mem::take(&mut thread.title));
        thread.last_user_message_at = Some(now);
        thread.updated_at = now;
        if thread.status == ThreadStatus::Idle || thread.status == ThreadStatus::Error {
            thread.status = ThreadStatus::Queued;
        }
    })?;
    remember(tx, asked.client_request_id.as_deref(), turn.id)?;
    pump(tx, thread.id)?;
    tx.get(turn.id)
}

/// Adds a person's message to the conversation.
fn say(tx: &mut Tx, turn: &Turn, text: String, attachments: Vec<Attachment>) -> Result<()> {
    let state = MessageState::Complete;
    let head = Head {
        id: MessageId::new(),
        thread_id: turn.thread_id,
        turn_id: turn.id,
        role: Role::User,
        state,
        created_at: tx.now,
    };
    messages::add(tx, head, &messages::sent(text, attachments)).map(drop)
}

/// The turn a request already made, when a client that lost the answer repeats it.
pub fn made(db: &Db, request: Option<&str>) -> Result<Option<TurnId>> {
    db.one("SELECT made FROM requests WHERE id = ?1", [request])
}

fn remember(tx: &mut Tx, request: Option<&str>, turn: TurnId) -> Result<()> {
    let Some(request) = request else { return Ok(()) };
    let now = tx.now;
    if tx.one::<i64>("SELECT 1 FROM requests LIMIT 1", [])?.is_none() {
        timers::set(tx, &Timer::Requests, now + REPEATED)?;
    }
    tx.execute("INSERT INTO requests (id, made, at) VALUES (?1, ?2, ?3)", (request, turn, now)).map(drop)
}

/// Forgets the requests nobody will repeat any more.
pub fn forget_requests(tx: &mut Tx) -> Result<()> {
    let old = Time(tx.now.0 - REPEATED.as_millis() as i64);
    tx.execute("DELETE FROM requests WHERE at <= ?1", [old])?;
    match tx.one::<Time>("SELECT at FROM requests ORDER BY at LIMIT 1", [])? {
        Some(oldest) => timers::set(tx, &Timer::Requests, oldest + REPEATED),
        None => Ok(()),
    }
}

fn steer(tx: &mut Tx, asked: SteerParams) -> Result<Steered> {
    if made(tx, Some(&asked.client_request_id))?.is_some() {
        return Ok(Steered { accepted: true });
    }
    let turn = tx.get::<Turn>(asked.turn_id)?;
    if turn.status != TurnStatus::Running {
        return Ok(Steered { accepted: false });
    }
    let prompt = Prompt { text: asked.prompt.clone(), attachments: asked.attachments.clone() };
    say(tx, &turn, asked.prompt, asked.attachments)?;
    remember(tx, Some(&asked.client_request_id), turn.id)?;
    tell(tx, turn.thread_id, &Command::Steer(prompt))?;
    Ok(Steered { accepted: true })
}

/// Ends a turn that waits, or asks the agent of one that runs to end it.
fn stop(tx: &mut Tx, turn: &Turn) -> Result<()> {
    // Until somebody has its prompt, there is no agent to ask.
    let untold = "SELECT 1 FROM commands WHERE thread = ?1 AND data LIKE '{\"Prompt\"%'";
    if turn.status == TurnStatus::Queued || tx.one::<i64>(untold, [turn.thread_id])?.is_some() {
        return finish(tx, turn.id, TurnStatus::Stopped, None, None);
    }
    tell(tx, turn.thread_id, &Command::Interrupt)
}

pub fn stop_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    // The ones that wait first, or the end of the one that runs would start them.
    active(tx, thread)?.iter().rev().try_for_each(|turn| stop(tx, turn))
}

/// Leaves something for the agent of a conversation. It is told as soon as this is true, however often the core stops.
pub fn tell(tx: &mut Tx, thread: ThreadId, command: &Command) -> Result<()> {
    tx.execute("INSERT INTO commands (thread, data) VALUES (?1, ?2)", (thread, serde_json::to_string(command)?))?;
    tx.then(move |app| session::wake(app, thread));
    Ok(())
}

/// Begins the next turn of a conversation, unless one still runs.
fn pump(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    match active(tx, thread)?.first() {
        Some(turn) if turn.status == TurnStatus::Queued => begin(tx, turn.id),
        _ => Ok(()),
    }
}

fn begin(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let now = tx.now;
    let turn = tx.edit(turn, |turn: &mut Turn| {
        turn.status = TurnStatus::Running;
        turn.started_at = Some(now);
    })?;
    tx.edit(turn.thread_id, |thread: &mut Thread| {
        thread.status = ThreadStatus::Running;
        thread.running_since = Some(now);
    })?;
    tx.emit(&Started(turn.clone()));
    run::progress(tx, turn.thread_id, turn.id, Phase::Starting, None, now);
    let prompt = messages::prompt(tx, turn.id)?;
    tell(tx, turn.thread_id, &Command::Prompt(prompt))
}

/// A turn is over, and its conversation is free for the next one.
fn finish(tx: &mut Tx, turn: TurnId, status: TurnStatus, error: Option<String>, usage: Option<Usage>) -> Result<()> {
    let now = tx.now;
    let turn = tx.edit(turn, |turn: &mut Turn| {
        turn.status = status;
        turn.finished_at = Some(now);
        turn.error = error;
        turn.usage = usage;
    })?;
    let thread = turn.thread_id;
    if turn.started_at.is_some() {
        asks::withdraw(tx, thread, None)?;
        messages::close(
            tx,
            turn.id,
            if status == TurnStatus::Error { MessageState::Error } else { MessageState::Complete },
        )?;
        // What it had yet to be told was about this turn.
        tx.execute("DELETE FROM commands WHERE thread = ?1", [thread])?;
        tx.live(move |live| live.clear(thread));
    }
    tx.emit(&Finished(turn));

    let rest = active(tx, thread)?;
    let seen = tx.app.hub.lock().is_watched(Audience::Watchers(thread));
    tx.edit(thread, |thread: &mut Thread| {
        thread.updated_at = now;
        if rest.first().is_some_and(|turn| turn.status == TurnStatus::Running) {
            return;
        }
        thread.status = match status {
            _ if !rest.is_empty() => ThreadStatus::Queued,
            TurnStatus::Error => ThreadStatus::Error,
            _ => ThreadStatus::Idle,
        };
        thread.running_since = None;
        thread.open_questions = 0;
        thread.unread = !seen;
    })?;
    pump(tx, thread)
}
