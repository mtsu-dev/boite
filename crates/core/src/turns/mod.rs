//! Turns: a prompt, and the work it starts.
//!
//! A turn is queued, then [begins](begin) when its conversation is free, then [ends](ends::end). What an agent has to be
//! told waits in the journal ([`tell`]) until the [`session`] of its conversation hands it over.

mod alone;
mod compact;
mod ends;
mod pause;
mod restart;
mod resume;
mod run;
mod session;
mod switched;

pub use alone::{add as add_alone, begin_with, go_on, go_on_alone, note, read_letters, shown_last, stop_own, wake};
pub use compact::due as compact_if_full;
pub use pause::{Update, paused, unpause};
pub use restart::{abandon, recover};
pub use resume::{due, forget_limits, freed, last, lose_session, moved, take_up};
pub use run::Run;
pub use session::{Sessions, cut, review};

use crate::{
    App, agent,
    attachments::{for_agent, settle},
    background, checkpoints, drafts,
    error::{Result, log, refuse},
    goals, guide, messages, mochis, moves, origin,
    providers::{models, updates},
    pulls,
    router::Routes,
    secrets::pastes,
    snooze,
    store::{Db, Row, Tx},
    talk, tasks, team,
    threads::{self, UNTITLED},
    timers::{self, Timer},
    titles, wakes, workflows, worktrees,
};
use agents::{Command, Outcome, Prompt};
use api::{
    MessageId, ThreadId, Time, TurnId,
    composer::Choice,
    messages::{Attachment, Head, Kind, MessageState, Part, Role, SentFrom},
    scheduler::{self, Queued, Running, Schedule},
    threads::{Compact, Phase, Thread, ThreadParams, ThreadStatus, TitleSource, TitleState},
    turns::{
        CancelRetry, Execution, Operation, Recover, Resume, Start, StartParams, Started, Steer, SteerParams, Steered,
        Stop, StopParams, Stopped, Turn, TurnStatus,
    },
};
use ends::{Again, End, end};
use rusqlite::types::{FromSql, ToSql};
use std::{fmt::Display, time::Duration};

/// How long a client may repeat a request whose answer it lost: a phone may be put away for days.
pub const REPEATED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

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
    routes.write_after::<Start>(|app, asked| settle(app, &mut asked.attachments, &asked.attachment_ids), start);
    routes.write_after::<Steer>(|app, asked| settle(app, &mut asked.attachments, &[]), steer);
    routes.write::<Stop>(stop_one);
    routes.write::<Compact>(compact::compact);
    routes.write::<Recover>(resume::recover);
    routes.write::<Resume>(resume::resume);
    routes.write::<CancelRetry>(resume::cancel);
}

/// What runs and what waits, across every conversation.
pub fn schedule(db: &Db) -> Result<Schedule> {
    let mut schedule = Schedule::default();
    for turn in db.rows::<Turn>("WHERE status = 'queued' OR status = 'running' ORDER BY queued", [])? {
        let Turn { id: turn_id, thread_id, queued_at, started_at, queue_hold, .. } = turn;
        match started_at {
            Some(started_at) => schedule.running.push(Running { turn_id, thread_id, started_at }),
            None => {
                let position = schedule.queued.len();
                schedule.queued.push(Queued { turn_id, thread_id, position, queued_at, queue_hold });
            }
        }
    }
    Ok(schedule)
}

/// What every agent at work was started from.
pub fn programs(db: &Db) -> Result<Vec<String>> {
    db.all("SELECT data ->> '$.session.program' FROM runs", [], |row| row.get(0))
}

/// The conversations an agent works in: a turn runs that does not [stand still](pause), or something it left running.
pub fn working(db: &Db, provider: &str) -> Result<Vec<ThreadId>> {
    let sql = "SELECT thread FROM turns WHERE status = 'running' AND data ->> '$.execution.providerId' = ?1
        AND id NOT IN (SELECT value FROM documents, json_each(documents.data) WHERE documents.id = 'paused')
        UNION SELECT runs.id FROM runs JOIN threads ON threads.id = runs.id
        WHERE threads.data ->> 'providerId' = ?1 AND json_array_length(runs.data, '$.background') > 0";
    db.all(sql, [provider], |row| row.get(0))
}

/// Whether no agent works, for whoever has to end them all.
pub fn is_quiet(db: &Db) -> Result<bool> {
    let sql = "SELECT 1 FROM turns WHERE status = 'running'
        UNION SELECT 1 FROM runs WHERE json_array_length(data, '$.background') > 0";
    Ok(db.one::<i64>(sql, [])?.is_none())
}

/// Ends the processes of an agent that [is held](updates::is_held) and has nothing to do. Says how many there still are.
pub fn let_go(tx: &mut Tx, provider: &str) -> Result<usize> {
    let sql = "SELECT runs.id FROM runs JOIN threads ON threads.id = runs.id WHERE threads.data ->> 'providerId' = ?1";
    let open: Vec<ThreadId> = tx.all(sql, [provider], |row| row.get(0))?;
    open.iter().for_each(|thread| review(tx, *thread));
    Ok(open.len())
}

/// Begins what waited for an agent that was held.
pub fn begin_waiting(tx: &mut Tx) -> Result<()> {
    let waiting: Vec<ThreadId> =
        tx.all("SELECT DISTINCT thread FROM turns WHERE status = 'queued'", [], |row| row.get(0))?;
    waiting.into_iter().try_for_each(|thread| pump(tx, thread))
}

/// The turns of a conversation that are not over: the one that runs, then those that wait for it.
pub fn active(db: &Db, thread: ThreadId) -> Result<Vec<Turn>> {
    db.rows(
        "WHERE thread = ?1 AND (status = 'queued' OR status = 'running') ORDER BY status = 'queued', queued, rowid",
        [thread],
    )
}

pub fn start(tx: &mut Tx, asked: StartParams) -> Result<Turn> {
    let typed = asked.prompt.clone();
    let from = origin::here(tx);
    start_with(tx, asked, &typed, from)
}

/// The same for a prompt of which a person only `typed` a part. What an agent wrote in the rest may name a key that is
/// gone, which is no reason to refuse.
pub fn start_with(tx: &mut Tx, asked: StartParams, typed: &str, from: Option<SentFrom>) -> Result<Turn> {
    // Somebody is there.
    snooze::end(tx, asked.thread_id)?;
    talk::resumed(tx, asked.thread_id)?;
    say_as(tx, asked, typed, None, from)
}

/// A prompt that waited becomes a turn, which runs on what it was written for while the conversation keeps its account.
pub fn say_on(tx: &mut Tx, asked: StartParams, choice: Option<&Choice>, from: Option<SentFrom>) -> Result<Turn> {
    let typed = asked.prompt.clone();
    say_as(tx, asked, &typed, choice, from)
}

fn say_as(
    tx: &mut Tx,
    asked: StartParams,
    typed: &str,
    choice: Option<&Choice>,
    from: Option<SentFrom>,
) -> Result<Turn> {
    let request = asked.client_request_id.map(|request| request_in(asked.thread_id, &request));
    if let Some(turn) = made(tx, request.as_deref())? {
        return tx.get(turn);
    }
    let mut thread = tx.get::<Thread>(asked.thread_id)?;
    if let Some(choice) = choice.filter(|choice| choice.account_id == thread.account_id).cloned() {
        (thread.model, thread.effort, thread.speed) = (choice.model, choice.effort, choice.speed.flatten());
    }
    check(tx, &thread, asked.expected_selection_version)?;
    check_images(tx, &thread, &asked.attachments)?;
    let turn = new_turn(&thread, tx.now, None);
    threads::forget_rewound(tx, thread.id)?;
    self::asked(tx, thread.id, &asked.prompt)?;
    goals::prompted(tx, thread.id, &asked.prompt)?;
    pastes::send(tx, &thread, turn.id, typed)?;
    let mut parts = messages::sent(asked.prompt, asked.attachments);
    origin::sign(&mut parts, from);
    moves::said(tx, &thread)?;
    say(tx, &turn, Role::User, &parts)?;
    tx.put(&turn)?;
    remember(tx, request.as_deref(), turn.id)?;
    pump(tx, thread.id)?;
    tx.get(turn.id)
}

/// A person asks for something. A conversation is called by the first of it until it has a name.
fn asked(tx: &mut Tx, thread: ThreadId, said: &str) -> Result<()> {
    let now = tx.now;
    let change = |thread: &mut Thread| {
        if thread.title_source == TitleSource::Prompt && thread.last_user_message_at.is_none() {
            if let Some(title) = titles::from_prompt(said).filter(|_| thread.title == UNTITLED) {
                thread.title = title;
            }
            thread.title_state.get_or_insert(TitleState { version: 1, needs_refinement: true });
        }
        thread.last_user_message_at = Some(now);
        thread.updated_at = now;
        if thread.status == ThreadStatus::Idle || thread.status == ThreadStatus::Error {
            thread.status = ThreadStatus::Queued;
        }
    };
    tx.edit(thread, change).map(drop)
}

/// Refuses a turn that could not run.
pub fn check(db: &Tx, thread: &Thread, seen: Option<u64>) -> Result<()> {
    // One that left is archived too, and nobody writes in it here if it is brought back.
    moves::refuse_locked(thread)?;
    if thread.archived {
        refuse!("This conversation is archived. Bring it back to write in it.");
    }
    if thread.council_id.is_some() {
        refuse!("a council's salon runs no agent; post to it through council.post");
    }
    if seen.is_some_and(|seen| seen != thread.selection_version) {
        refuse!("The account or the model of this conversation has just changed. Check them, then send it again.");
    }
    db.app.providers.get(&thread.provider_id)?.runnable().map(drop)
}

fn check_images(db: &Tx, thread: &Thread, sent: &[Attachment]) -> Result<()> {
    if sent.iter().any(|attachment| attachment.kind == Kind::Image)
        && let provider = db.app.providers.get(&thread.provider_id)?
        && let Some(blind) = models::blind(db, &provider, thread.account_id, thread.model.as_deref())?
    {
        refuse!("{blind} takes no images: send the prompt without them");
    }
    Ok(())
}

fn new_turn(thread: &Thread, now: Time, operation: Option<Operation>) -> Turn {
    Turn {
        id: TurnId::new(),
        thread_id: thread.id,
        status: TurnStatus::Queued,
        queued_at: now,
        started_at: None,
        finished_at: None,
        usage: None,
        error: None,
        checkpoint: None,
        quiet: None,
        switched: None,
        queue_hold: None,
        execution: Execution { operation, ..execution(thread) },
    }
}

/// What a prompt runs on when it is sent now.
pub fn execution(thread: &Thread) -> Execution {
    Execution {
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
        operation: None,
        automatic: None,
    }
}

/// Adds to the conversation what a turn is about: the words of a person, or of the core.
fn say(tx: &mut Tx, turn: &Turn, role: Role, parts: &[Part]) -> Result<i64> {
    say_at(tx, turn, role, parts, tx.now)
}

fn say_at(tx: &mut Tx, turn: &Turn, role: Role, parts: &[Part], created_at: Time) -> Result<i64> {
    let (thread_id, state) = (turn.thread_id, MessageState::Complete);
    let head = Head { id: MessageId::new(), thread_id, turn_id: turn.id, role, state, created_at };
    messages::add(tx, head, parts)
}

/// What was asked and answered elsewhere, and when.
pub struct Elsewhere {
    pub asked: (Time, Vec<Part>),
    pub answered: (Time, Vec<Part>),
    pub ended: Time,
}

/// A turn that is over before it began.
pub fn add_done(tx: &mut Tx, thread: &Thread, Elsewhere { asked, answered, ended }: &Elsewhere) -> Result<()> {
    let new = new_turn(thread, asked.0, None);
    let turn = Turn { status: TurnStatus::Done, started_at: Some(asked.0), finished_at: Some(*ended), ..new };
    say_at(tx, &turn, Role::User, &asked.1, asked.0)?;
    if !answered.1.is_empty() {
        say_at(tx, &turn, Role::Assistant, &answered.1, answered.0)?;
    }
    tx.put(&turn)
}

/// What a request is remembered by when a client names it for one conversation. Another may have one of the same name.
pub fn request_in(thread: impl Display, request: &str) -> String {
    format!("{thread}/{request}")
}

/// A turn that was had elsewhere.
pub fn add_past(tx: &mut Tx, thread: &Thread, id: TurnId, began: Time, ended: Time) -> Result<()> {
    let new = new_turn(thread, began, None);
    tx.put(&Turn { id, status: TurnStatus::Done, started_at: Some(began), finished_at: Some(ended), ..new })
}

/// The turn a request already made, when a client that lost the answer repeats it.
pub fn made<T: FromSql>(db: &Db, request: Option<&str>) -> Result<Option<T>> {
    db.one("SELECT made FROM requests WHERE id = ?1", [request])
}

pub fn remember(tx: &mut Tx, request: Option<&str>, made: impl ToSql) -> Result<()> {
    let Some(request) = request else { return Ok(()) };
    let now = tx.now;
    if tx.one::<i64>("SELECT 1 FROM requests LIMIT 1", [])?.is_none() {
        timers::set(tx, &Timer::Requests, now + REPEATED)?;
    }
    tx.execute("INSERT INTO requests (id, made, at) VALUES (?1, ?2, ?3)", (request, made, now)).map(drop)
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
    let request = request_in(asked.thread_id, &asked.client_request_id);
    if made::<TurnId>(tx, Some(&request))?.is_some() {
        return Ok(Steered { accepted: true });
    }
    let turn = tx.get::<Turn>(asked.turn_id)?;
    if turn.status != TurnStatus::Running {
        return Ok(Steered { accepted: false });
    }
    let from = origin::here(tx);
    say_in(tx, &turn, asked.prompt, asked.attachments, from)?;
    remember(tx, Some(&request), turn.id)?;
    Ok(Steered { accepted: true })
}

/// Adds what a person says to a turn that runs.
pub fn say_in(
    tx: &mut Tx,
    turn: &Turn,
    prompt: String,
    attachments: Vec<Attachment>,
    from: Option<SentFrom>,
) -> Result<()> {
    let thread = tx.get(turn.thread_id)?;
    check_images(tx, &thread, &attachments)?;
    pastes::send(tx, &thread, turn.id, &prompt)?;
    pastes::lend(tx, thread.id, turn.id)?;
    let mut parts = messages::sent(prompt, attachments);
    origin::sign(&mut parts, from);
    let message = say(tx, turn, Role::User, &parts)?;
    add(tx, turn.thread_id, message)
}

/// Has the agent hear in its turn what a person says in this message.
fn add(tx: &mut Tx, thread: ThreadId, message: i64) -> Result<()> {
    let (text, attachments) = messages::said(tx, message)?;
    let attachments = for_agent(tx.app, tx, attachments)?;
    tell(tx, thread, &Command::Steer(Prompt { text, attachments, added: Some(message) }))
}

pub fn stop_one(tx: &mut Tx, StopParams { thread_id, expected_turn_id }: StopParams) -> Result<Stopped> {
    mochis::stopped(tx, thread_id)?;
    let turns = active(tx, thread_id)?;
    if let Some(turn) = turns.iter().find(|turn| expected_turn_id.is_none_or(|expected| expected == turn.id)) {
        wakes::forget(tx, thread_id)?;
        team::stopped(tx, thread_id)?;
        talk::stopped(tx, thread_id)?;
        pulls::stop(tx, thread_id)?;
        stop(tx, turn)?;
        return Ok(Stopped { stopped: true });
    }
    let team = turns.is_empty() && team::stopped(tx, thread_id)?;
    let rest = turns.is_empty() && expected_turn_id.is_none() && stop_rest(tx, thread_id)?;
    Ok(Stopped { stopped: team || rest })
}

/// Ends a turn, or has the agent that works on it do so.
pub fn stop(tx: &mut Tx, turn: &Turn) -> Result<()> {
    pause::forget(tx, turn.id)?;
    let at_work = "SELECT 1 FROM runs WHERE id = ?1 AND data ->> 'turn' = ?2";
    if tx.one::<i64>(at_work, (turn.thread_id, turn.id))?.is_some() {
        return tell(tx, turn.thread_id, &Command::Interrupt);
    }
    tx.edit(turn.thread_id, |thread: &mut Thread| thread.retry = None)?;
    end(tx, turn.id, End::Said(Outcome::Stopped), None)
}

/// Ends what goes on in a conversation without a turn.
fn stop_rest(tx: &mut Tx, thread: ThreadId) -> Result<bool> {
    let Thread { background_work, wake, .. } = tx.get(thread)?;
    let (watched, woken) = (pulls::stop(tx, thread)?, wakes::forget(tx, thread)?);
    if background_work.is_some() {
        tell(tx, thread, &Command::Interrupt)?;
    }
    if wake.is_some() {
        tx.edit(thread, |thread: &mut Thread| thread.wake = None)?;
    }
    goals::stopped(tx, thread)?;
    let cancelled = resume::cancel(tx, ThreadParams { thread_id: thread })?.cancelled;
    Ok(cancelled || watched || woken || background_work.is_some() || wake.is_some())
}

/// Stops the turn that runs, for a prompt that does not wait for it, and gives up what was planned instead of one. What
/// the agent left running goes on.
pub fn make_way(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(Thread { status, retry, .. }) = tx.find(thread)? else { return Ok(()) };
    match active(tx, thread)?.first() {
        // A person has something to answer first.
        _ if status == ThreadStatus::Waiting => Ok(()),
        Some(turn) if turn.status == TurnStatus::Running => stop(tx, turn),
        None if retry.is_some() => tx.edit(thread, |thread: &mut Thread| thread.retry = None).map(drop),
        _ => Ok(()),
    }
}

pub fn stop_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    drafts::pause(tx, thread)?;
    pulls::stop(tx, thread)?;
    // Nobody is left to say these to, and no turn is to be made of them.
    tx.execute("DELETE FROM commands WHERE thread = ?1 AND data LIKE '{\"Steer\"%'", [thread])?;
    // The ones that wait first, or the end of the one that runs would start them.
    active(tx, thread)?.iter().rev().try_for_each(|turn| stop(tx, turn))?;
    stop_rest(tx, thread).map(drop)
}

/// Leaves something for the agent of a conversation. It is told as soon as this is true, however often the core stops.
pub fn tell(tx: &mut Tx, thread: ThreadId, command: &Command) -> Result<()> {
    tx.execute("INSERT INTO commands (thread, data) VALUES (?1, ?2)", (thread, serde_json::to_string(command)?))?;
    tx.then(move |app| session::wake(app, thread));
    Ok(())
}

pub fn has_running(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(active(db, thread)?.iter().any(|turn| turn.status == TurnStatus::Running))
}

/// Whether nothing runs in a conversation, nor waits to.
pub fn is_free(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(active(db, thread)?.is_empty())
}

/// Begins the next turn of a conversation, unless one still runs, or its agent or Boite is being updated. When there is
/// none, what a person queued makes one.
pub fn pump(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if tx.app.update.is_near() || moves::is_held(tx, thread)? {
        return Ok(());
    }
    let turns = active(tx, thread)?;
    match turns.iter().find(|turn| turn.queue_hold.is_none()) {
        Some(turn) if turn.status == TurnStatus::Queued && !updates::is_held(tx.app, &turn.execution.provider_id) => {
            begin(tx, turn.id)
        }
        None if turns.is_empty() => drafts::next(tx, thread),
        _ => Ok(()),
    }
}

fn begin(tx: &mut Tx, turn: TurnId) -> Result<()> {
    let turn = started(tx, turn)?;
    pastes::lend(tx, turn.thread_id, turn.id)?;
    run::progress(tx, turn.thread_id, turn.id, Phase::Starting, None, tx.now);
    let mut command = opening(tx, &turn)?;
    if let Command::Prompt(prompt) = &mut command
        && let Some(lost) = background::take_loss(tx, turn.thread_id)?
    {
        prompt.text = format!("{lost}\n\n{}", prompt.text);
    }
    let held = "INSERT INTO commands (thread, data, held) VALUES (?1, ?2, ?3)";
    tx.execute(held, (turn.thread_id, serde_json::to_string(&command)?, turn.id))?;
    tx.then(move |app| prepare(app, turn.thread_id, turn.id));
    Ok(())
}

/// Makes what a prompt is held for: a folder to work in, and a copy of its files as they are. Then it is told.
fn prepare(app: &'static App, thread: ThreadId, turn: TurnId) {
    tokio::spawn(async move {
        let ready = worktrees::ready(app, thread, Some(turn)).await;
        if let Ok(thread) = &ready {
            checkpoints::before(app, thread, turn).await;
        }
        let told = app.write(|tx| match ready {
            Ok(_) => tx.execute("UPDATE commands SET held = NULL WHERE held = ?1", [turn]).map(drop),
            Err(error) if tx.find::<Turn>(turn)?.is_some_and(|turn| turn.status == TurnStatus::Running) => {
                end(tx, turn, End::Cut { why: error.problem().message, again: Again::IfAsked }, None)
            }
            // Somebody stopped it meanwhile.
            Err(_) => Ok(()),
        });
        if let Err(error) = told {
            log!("turn {turn}: {error:?}");
        }
        session::wake(app, thread);
    });
}

fn started(tx: &mut Tx, turn: TurnId) -> Result<Turn> {
    let now = tx.now;
    let switched = switched::since(tx, &tx.get(turn)?)?;
    let turn = tx.edit(turn, |turn: &mut Turn| {
        turn.status = TurnStatus::Running;
        turn.started_at = Some(now);
        turn.switched = switched;
    })?;
    tx.edit(turn.thread_id, |thread: &mut Thread| {
        thread.status = ThreadStatus::Running;
        thread.running_since = Some(now);
        thread.agent_done_at = None;
        // Making room says nothing of the task.
        if turn.execution.operation != Some(Operation::Compact) {
            thread.background_wait = None;
        }
    })?;
    if turn.execution.operation != Some(Operation::Compact) {
        workflows::taken_up(tx, &turn)?;
    }
    resume::begun(tx, &turn)?;
    agent::moved(tx, turn.thread_id)?;
    tasks::suggest(tx, turn.thread_id, None)?;
    mochis::began(tx, turn.thread_id)?;
    tx.emit(&Started(turn.clone()));
    Ok(turn)
}

/// What the agent of a turn is told first.
fn opening(tx: &mut Tx, turn: &Turn) -> Result<Command> {
    if turn.execution.operation == Some(Operation::Compact) {
        return Ok(Command::Compact);
    }
    moves::begun(tx, turn)?;
    let (said, attachments) = messages::prompt(tx, turn.id)?;
    // A command of the agent has to come first.
    let guide = if said.starts_with('/') { String::new() } else { guide::before_prompt(tx, turn)? };
    let text = guide + &mochis::before_prompt(tx, turn)? + &said;
    Ok(Command::Prompt(Prompt { text, attachments: for_agent(tx.app, tx, attachments)?, added: None }))
}
