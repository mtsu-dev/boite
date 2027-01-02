//! Turns: a prompt, and the work it starts.
//!
//! A turn is queued, then [begins](begin) when its conversation is free, then [ends](ends::end). What an agent has to be
//! told waits in the journal ([`tell`]) until the [`session`] of its conversation hands it over.

mod after;
mod ahead;
mod alone;
mod asked;
mod begin;
mod check;
mod clock;
mod comeback;
mod compact;
mod copies;
mod ends;
mod full;
mod left;
mod limited;
mod live;
mod now;
mod pause;
mod picked;
mod requests;
mod resets;
mod restart;
mod resume;
mod run;
pub mod session;
mod stop;
mod switched;
mod warm;

pub use after::{Cause, TRIES, is_after_error, not_woken, was_accident};
use after::{review_loss, work_lost, work_replaced};
pub use ahead::{Ahead, came, changed, show};
pub use alone::{
    add as add_alone, begin_with, go_on, go_on_alone, note, read_letters, stop_own, take_up_rest, wake, woke,
};
pub use asked::start_first;
pub use begin::{begin_waiting, let_go, pump, says_loss};
use check::refuse_second;
pub use check::{check, check_images, refusal, sees};
pub use clock::{rest, stand};
pub use comeback::{Returning, since};
pub use compact::{MARGIN, due as compact_if_full, in_words, needs_list};
pub use copies::{Copies, close as close_copies, forget as forget_copy};
pub use ends::{Again, End};
pub use left::{Saved, Until, begin_anew, can_come_back, moves, session as session_of, take_over as sessions_left};
pub use limited::{forget_limits, freed, look_again, moved, reviewed};
pub use live::chosen;
pub use now::{
    active, has_running, is_free, is_quiet, is_upkeep, last, last_begun, last_call, last_own, last_work, left_running,
    moving, programs, running, schedule, shown_last, without, working,
};
pub use pause::{Update, paused, unpause};
pub use requests::{
    REPEATED, content, forget_requests, made, made_saying, remember, remember_in, remember_saying, request_in, reused,
};
pub use restart::{Arrival, UPDATED, came_in, leave, recover};
pub use resume::{due, forget_session, give_up, is_taken_up, lose_session, resume as resume_failed, stated, take_up};
pub use run::Run;
pub use session::prepared::{self, Prepared};
pub use session::{Sessions, cut, expel, lost, review};
pub use stop::{drop_queued, interrupt, is_stopping, make_way, stay, stop, stop_all, stop_background, stop_one};
pub use warm::{due as ping, is_ping};

use crate::{
    App, Caller, agent,
    attachments::{for_agent, refuse_named, settle},
    contacts,
    error::Result,
    goals, messages, moves, origin, references,
    router::Routes,
    secrets::pastes,
    snooze,
    store::{Row, Tx},
    talk, team,
    threads::{self, UNTITLED},
    titles,
};
use agents::{Command, Prompt};
use api::{
    MessageId, ThreadId, Time, TurnId,
    composer::Choice,
    messages::{Attachment, Head, MessageState, Part, Role, SentFrom},
    scheduler,
    threads::{Compact, Thread, ThreadStatus, TitleSource, TitleState},
    turns::{
        CancelRetry, Execution, Operation, Recover, Resume, Start, StartParams, Steer, SteerParams, Steered, Stop,
        Turn, TurnStatus,
    },
};
use begin::{opening, prepare, queue, started};
use serde_json::Value;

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
    routes.read::<scheduler::Get>(|view, _| Ok(without(&schedule(view)?, &view.live.hidden(view.caller))));
    let added = |app: &'static App, asked: &mut SteerParams| {
        refuse_named(app, asked.thread_id, &asked.attachments)?;
        settle(app, &mut asked.attachments, &[])?;
        contacts::check_files(app, asked.thread_id, &asked.attachments)
    };
    routes.write_after::<Start>(asked::ready, asked::start);
    routes.write_after::<Steer>(added, steer);
    routes.write::<Stop>(stop_one);
    routes.write::<Compact>(compact::compact);
    routes.write::<Recover>(resume::recover);
    routes.write::<Resume>(resume::resume);
    routes.write::<CancelRetry>(stop::cancel);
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
    say_as(tx, asked, typed, None, from)
}

/// A prompt that waited becomes a turn, which runs on [what it was written for](picked).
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
    let request = asked.client_request_id.as_ref().map(|request| request_in(asked.thread_id, request));
    let said = content(&asked.prompt, &asked.attachments, &asked.preview_references);
    if let Some(turn) = made_saying(tx, request.as_deref(), &said)? {
        return tx.get(turn);
    }
    talk::resumed(tx, asked.thread_id)?;
    let turn = put_prompt(tx, asked, typed, choice, from)?;
    remember_saying(tx, request.as_deref(), turn.id, Some(&said))?;
    // As it was sent: an event says that it began.
    let sent = tx.get(turn.id)?;
    pump(tx, turn.thread_id)?;
    Ok(sent)
}

/// A turn that waits, with its prompt.
fn put_prompt(
    tx: &mut Tx,
    asked: StartParams,
    typed: &str,
    choice: Option<&Choice>,
    from: Option<SentFrom>,
) -> Result<Turn> {
    let references = references::read(&asked.preview_references, &asked.prompt)?;
    team::back(tx, asked.thread_id)?;
    let mut thread = tx.get::<Thread>(asked.thread_id)?;
    if let Some(choice) = choice {
        picked::be_on(tx, &mut thread, choice.clone())?;
    }
    check(tx, &thread, asked.expected_selection_version)?;
    check_images(tx, &thread, &asked.attachments)?;
    let mut turn = new_turn(&thread, tx.now, None);
    turn.execution.frozen_selection = choice.map(|_| true);
    threads::forget_rewound(tx, thread.id)?;
    self::asked(tx, thread.id, &asked.prompt)?;
    goals::prompted(tx, thread.id, &asked.prompt)?;
    pastes::send(tx, &thread, turn.id, typed)?;
    let mut parts = messages::sent(asked.prompt, asked.attachments);
    references::attach(&mut parts, &references)?;
    origin::sign(tx, &mut parts, from);
    moves::said(tx, &thread)?;
    say(tx, &turn, Role::User, &parts)?;
    queue(tx, &turn)?;
    Ok(turn)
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
        waited: None,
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
        frozen_selection: None,
        started_on: None,
        effective_model: None,
        operation: None,
        automatic: None,
        defer_notification: None,
        opens_request: None,
        background_recovery: None,
        queued_input_session: None,
        queued_input_interrupted: None,
        check_failed: None,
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

/// A turn that was had elsewhere.
pub fn add_past(tx: &mut Tx, thread: &Thread, id: TurnId, began: Time, ended: Time) -> Result<()> {
    let new = new_turn(thread, began, None);
    tx.put(&Turn { id, status: TurnStatus::Done, started_at: Some(began), finished_at: Some(ended), ..new })
}

fn steer(tx: &mut Tx, asked: SteerParams) -> Result<Steered> {
    requests::check_request(&asked.client_request_id)?;
    let request = request_in(asked.thread_id, &asked.client_request_id);
    let said = format!("steer {}", content(&asked.prompt, &asked.attachments, &asked.preview_references));
    if made_saying::<TurnId>(tx, Some(&request), &said)?.is_some() {
        return Ok(Steered { accepted: true });
    }
    let thread = tx.get::<Thread>(asked.thread_id)?;
    check(tx, &thread, asked.expected_selection_version)?;
    let turn = tx.get::<Turn>(asked.turn_id)?;
    // What a person chose since is for the next one, and so is what they say.
    let is_for_it = !is_upkeep(&turn) && turn.execution.selection_version == thread.selection_version;
    if turn.status != TurnStatus::Running || !is_for_it {
        return Ok(Steered { accepted: false });
    }
    moves::said(tx, &thread)?;
    let from = origin::here(tx);
    say_in(tx, &turn, asked.prompt, asked.attachments, &asked.preview_references, from)?;
    remember_saying(tx, Some(&request), turn.id, Some(&said))?;
    Ok(Steered { accepted: true })
}

/// Adds what a person says to a turn that runs.
pub fn say_in(
    tx: &mut Tx,
    turn: &Turn,
    prompt: String,
    attachments: Vec<Attachment>,
    references: &[Value],
    from: Option<SentFrom>,
) -> Result<()> {
    let typed = prompt.clone();
    say_in_as(tx, turn, prompt, &typed, attachments, references, from)
}

/// The same for what a person only `typed` a part of.
pub fn say_in_as(
    tx: &mut Tx,
    turn: &Turn,
    prompt: String,
    typed: &str,
    attachments: Vec<Attachment>,
    references: &[Value],
    from: Option<SentFrom>,
) -> Result<()> {
    let message = say_added(tx, turn, prompt, typed, attachments, references, from)?;
    add(tx, turn.thread_id, message)
}

/// What a person adds to a turn, as the parts of a message.
fn added(
    tx: &mut Tx,
    turn: &Turn,
    prompt: String,
    typed: &str,
    attachments: Vec<Attachment>,
    references: &[Value],
) -> Result<Vec<Part>> {
    let references = references::read(references, &prompt)?;
    let thread = tx.get::<Thread>(turn.thread_id)?;
    // The turn stays on its model, whatever the conversation is on since.
    let Execution { provider_id, account_id, model, .. } = turn.execution.clone();
    check_images(tx, &Thread { provider_id, account_id, model, ..thread.clone() }, &attachments)?;
    pastes::send(tx, &thread, turn.id, typed)?;
    pastes::lend(tx, thread.id, turn.id)?;
    let mut parts = messages::sent(prompt, attachments);
    references::attach(&mut parts, &references)?;
    Ok(parts)
}

/// Has the agent hear in its turn what a person says, under a mark. It is no message before the agent has read it.
pub fn add_unsaid(
    tx: &mut Tx,
    turn: &Turn,
    prompt: String,
    attachments: Vec<Attachment>,
    references: &[Value],
    from: Option<&SentFrom>,
    mark: i64,
) -> Result<()> {
    let typed = prompt.clone();
    let parts = added(tx, turn, prompt, &typed, attachments.clone(), references)?;
    let text = parts.into_iter().filter_map(|part| if let Part::Text(text) = part { Some(text.text) } else { None });
    tell_added(tx, turn.thread_id, text.collect(), attachments, from, mark, true)
}

/// Says in a turn what a person added to it. Its agent has it already, or is told next.
pub fn say_added(
    tx: &mut Tx,
    turn: &Turn,
    prompt: String,
    typed: &str,
    attachments: Vec<Attachment>,
    references: &[Value],
    from: Option<SentFrom>,
) -> Result<i64> {
    let mut parts = added(tx, turn, prompt, typed, attachments, references)?;
    let (thread, now) = (tx.get::<Thread>(turn.thread_id)?, tx.now);
    origin::sign(tx, &mut parts, from);
    let message = say(tx, turn, Role::User, &parts)?;
    // The lists have a conversation where its person last wrote in it.
    snooze::end(tx, thread.id)?;
    tx.edit(thread.id, |thread: &mut Thread| (thread.last_user_message_at, thread.updated_at) = (Some(now), now))?;
    agent::moved(tx, thread.id, false)?;
    if !matches!(tx.caller, Caller::Plugin(_)) {
        talk::resumed(tx, thread.id)?;
    }
    Ok(message)
}

/// Has the agent hear in its turn what a person says in this message.
fn add(tx: &mut Tx, thread: ThreadId, message: i64) -> Result<()> {
    let is_user = messages::head(tx, message)?.role == Role::User;
    let (text, attachments) = messages::said(tx, message)?;
    let from = origin::script_of(tx, message)?;
    tell_added(tx, thread, text, attachments, from.as_ref(), message, is_user)
}

fn tell_added(
    tx: &mut Tx,
    thread: ThreadId,
    text: String,
    files: Vec<Attachment>,
    from: Option<&SentFrom>,
    mark: i64,
    is_user: bool,
) -> Result<()> {
    let text = origin::told(from, messages::expanded(tx, thread, text)?);
    let attachments = for_agent(tx.app, tx, files)?;
    let prompt = Prompt { text, attachments, added: Some(mark), is_user, ..Prompt::default() };
    tell(tx, thread, &Command::Steer(prompt))
}

/// Among what an agent has yet to be told, the word that is for its process: once its turn is over, that goes with all
/// it left running. What comes after it is for the next one.
const LEAVE: &str = r#""Leave""#;

/// Leaves something for the agent of a conversation. It is told as soon as this is true, however often the core stops.
pub fn tell(tx: &mut Tx, thread: ThreadId, command: &Command) -> Result<()> {
    put(tx, thread, &serde_json::to_string(command)?)
}

fn put(tx: &mut Tx, thread: ThreadId, told: &str) -> Result<()> {
    tx.execute("INSERT INTO commands (thread, data) VALUES (?1, ?2)", (thread, told))?;
    tx.then(move |app| session::wake(app, thread));
    Ok(())
}
