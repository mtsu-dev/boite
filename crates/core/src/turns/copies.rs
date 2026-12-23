//! Compacting a conversation while it goes on, if the settings ask for that: its agent compacts a copy of it, and the
//! conversation takes the copy when it would have been compacted itself.
//!
//! A copy is taken as a turn ends near the limit, between two requests of one whose agent [stands](agents::Stand) there,
//! or when the conversation [is due](super::compact::due) and has none. It ends where that one stood. What is said after
//! it is put at its end, or told with the next prompt. The turn that reaches the limit goes on in it. Only this core knows
//! of a copy: the next one takes another.

mod file;

use super::{
    compact::{near, tokens},
    is_upkeep, last_own, left,
    run::Run,
    session, tell,
};
use crate::{
    App,
    ask::Apart,
    error::{Result, log, refuse},
    guide,
    logs::story,
    messages::{self, Place, Since},
    mochis,
    providers::codex,
    settings::{compaction, limit, settings},
    store::Tx,
};
use agents::{Command, Event, Outcome, Prompt, Protocol, Stand};
use api::{
    AccountId, MessageId, ThreadId, TurnId,
    accounts::Account,
    branches::Checkpoint,
    logs::Level,
    messages::{Head, MessageState, Part, Role, Trigger},
    settings::CompactionPolicy,
    threads::{Context, Thread},
    turns::{Operation, Turn, TurnStatus},
};
use file::{join, remove};
use parking_lot::Mutex;
use serde_json::json;
use std::{collections::HashMap, mem::take, path::PathBuf, time::Duration};
use tokio::{select, sync::oneshot, time::timeout};

/// How long a summary may take.
const PATIENCE: Duration = Duration::from_secs(300);
/// How many copies may fail in a row before the conversation is only compacted in a turn.
const TRIES: u32 = 2;
/// How much may have been said after a copy that nobody knows the size of, in tokens.
const TAIL: u64 = 30_000;
/// What an agent is told that goes on in the middle of a turn, and before it when its copy has all that was said.
const GO_ON: &str = "Continue the current task.";
const WHOLE: &str = "Your context was compacted ahead of time: the summary above covers this conversation up to a point, \
    and what happened after that point follows as it happened.\n\n";

#[derive(Default)]
pub struct Copies {
    known: Mutex<HashMap<ThreadId, Known>>,
    /// Those that do the same by themselves, as [one of them](Event::SumsUpEarly) said.
    early: Mutex<Vec<Protocol>>,
}

#[derive(Default)]
struct Known {
    copy: Option<Copy>,
    failures: u32,
    /// How full the conversation was as its last turn ended, and how much that turn had added.
    full: Option<u64>,
    grew: u64,
}

struct Copy {
    of: Source,
    from: Point,
    made: Option<Made>,
    /// The turn that reached the limit stops for it, there and so full.
    taken: Option<(String, u64)>,
    /// Whoever makes it stops when this is dropped.
    _wanted: oneshot::Sender<()>,
}

/// What a copy is of. A conversation that is anything else by now cannot take it.
#[derive(Clone, PartialEq)]
struct Source {
    session: String,
    generation: u64,
    protocol: Protocol,
    account: AccountId,
    model: Option<String>,
    cwd: String,
    rules: CompactionPolicy,
}

/// Where a copy ends.
#[derive(Clone)]
struct Point {
    turn: TurnId,
    /// Where in the messages of the turn, if it was not over.
    place: Option<Place>,
    entry: String,
    /// How full the conversation was there.
    full: u64,
}

/// The copy once it is compacted.
struct Made {
    session: String,
    /// The file it is in, where Boite knows that of its agent.
    file: Option<PathBuf>,
    tokens: Option<u64>,
    window: Option<u64>,
}

/// A turn is over. Near its limit, a conversation has a copy of it compacted from here on.
pub fn consider(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let Some(of) = source(tx, &thread)? else {
        forget(tx, thread.id);
        return Ok(());
    };
    let full = tokens(&thread).unwrap_or_default();
    let is_near = limit(&of.rules).is_some_and(|limit| full >= near(limit));
    let has_one = {
        let mut all = tx.app.copies.known.lock();
        let known = all.entry(thread.id).or_default();
        known.grew = known.full.map_or(0, |before| full.saturating_sub(before));
        known.full = Some(full);
        // What its person stopped is not to go on out of their sight.
        let is_unwanted = |copy: &mut Copy| turn.status != TurnStatus::Done && copy.made.is_none();
        drop(known.copy.take_if(is_unwanted));
        known.copy.is_some()
    };
    if is_near && !has_one {
        start(tx, &thread, of)?;
    }
    Ok(())
}

/// What the agent of a turn does that stands between two requests.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    GoesOn,
    /// The copy is not ready yet. Its bell rings once it is.
    Waits,
    /// It ends here, and the turn [goes on](go_on) in the copy.
    Swaps,
}

/// The agent of a turn stands between two requests. Near its limit, the conversation has a copy of it compacted from
/// there on. At the limit, the turn goes on in the copy.
pub fn step(tx: &mut Tx, run: &Run, turn: &Turn, stand: Stand) -> Result<Step> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let is_its = run.generation == thread.session_generation && turn.execution.account_id == thread.account_id;
    if !is_its || is_upkeep(turn) || turn.execution.operation == Some(Operation::Background) {
        return Ok(Step::GoesOn);
    }
    let Some(of) = source(tx, &thread)? else {
        forget(tx, thread.id);
        return Ok(Step::GoesOn);
    };
    let Some(limit) = limit(&of.rules) else { return Ok(Step::GoesOn) };
    let full = if stand.sums_up { stand.tokens.max(limit) } else { stand.tokens };
    // What it left running would go with its process.
    let is_full = full >= limit;
    let is_bound = is_full && thread.background_work.is_some();
    let (step, has_one, gone) = {
        let mut all = tx.app.copies.known.lock();
        let known = all.entry(thread.id).or_default();
        let has_no_use = |copy: &mut Copy| {
            let made = copy.made.as_ref().filter(|_| is_full);
            let is_large = |made: &Made| !has_room(Some(limit), made.tokens, full.saturating_sub(copy.from.full));
            is_bound || copy.of != of || full < copy.from.full || made.is_some_and(is_large)
        };
        let gone = known.copy.take_if(has_no_use);
        let step = match &mut known.copy {
            Some(copy) if is_full && copy.made.is_some() => {
                copy.taken = Some((stand.entry.clone(), full));
                Step::Swaps
            }
            Some(_) if is_full => Step::Waits,
            _ => Step::GoesOn,
        };
        (step, known.copy.is_some(), gone)
    };
    tx.then(move |_| gone.map_or((), let_go));
    if !has_one && !is_full && full >= near(limit) {
        begin(tx, &thread, of, Point { turn: turn.id, place: run.place(), entry: stand.entry, full });
    }
    Ok(step)
}

/// The agent of a turn stopped for the copy. The turn goes on there, or where it was if the copy is none any more.
pub fn go_on(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let thread = tx.get::<Thread>(turn.thread_id)?;
    let now = source(tx, &thread)?;
    let copy = tx.app.copies.known.lock().get_mut(&thread.id).and_then(|known| known.copy.take());
    let mut text = GO_ON.to_string();
    if let Some(copy) = copy {
        let is_still = Some(&copy.of) == now.as_ref();
        let taken = copy.taken.clone().filter(|_| is_still);
        let swapped =
            taken.map_or(Ok(None), |(entry, full)| swap(tx, &thread, (turn.id, Some(&entry)), full, &copy))?;
        match swapped {
            None => tx.then(move |_| let_go(copy)),
            Some(is_whole) => {
                tx.app.copies.known.lock().remove(&thread.id);
                let since = Since { turn: copy.from.turn, place: copy.from.place };
                text = if is_whole {
                    [WHOLE, GO_ON].concat()
                } else {
                    messages::tell_the_rest(tx, thread.id, since, GO_ON)?
                };
            }
        }
    }
    tell(tx, thread.id, &Command::Prompt(Prompt { text, ..Prompt::default() }))
}

/// An agent sums up its conversations beside their work by itself, as it says. No copy is made for any of its kind any
/// more.
pub fn leave_to(app: &App, protocol: Protocol, thread: ThreadId, why: &str) {
    let mut early = app.copies.early.lock();
    if !early.contains(&protocol) {
        early.push(protocol);
        log!("{thread}: {why}");
    }
}

/// Whether a copy is ready without which a turn like the last one would reach the limit.
pub fn is_ripe(db: &Tx, thread: &Thread, limit: Option<u64>) -> bool {
    let all = db.app.copies.known.lock();
    let Some(known) = all.get(&thread.id) else { return false };
    let is_ready = known.copy.as_ref().is_some_and(|copy| copy.made.is_some());
    is_ready && limit.is_some_and(|limit| tokens(thread).unwrap_or_default() + known.grew >= limit)
}

/// A conversation is about to be compacted. Whether a copy takes its place instead, now or as soon as it is made.
pub fn stands_in(tx: &mut Tx, thread: &Thread) -> Result<bool> {
    // What it left running would go with its process.
    let now = source(tx, thread)?.filter(|_| thread.background_work.is_none());
    let full = tokens(thread).unwrap_or_default();
    let known = {
        let mut all = tx.app.copies.known.lock();
        let known = all.entry(thread.id).or_default();
        let is_still = |copy: &Copy| Some(&copy.of) == now.as_ref() && full >= copy.from.full;
        if known.copy.as_ref().is_some_and(|copy| copy.made.is_none() && is_still(copy)) {
            return Ok(true);
        }
        known.copy.take().map(|copy| (is_still(&copy), copy))
    };
    if let Some((is_still, copy)) = known {
        let last = last_own(tx, thread.id)?.filter(|_| is_still);
        let swapped = last.map_or(Ok(None), |last| swap(tx, thread, (last.id, None), full, &copy))?;
        if swapped.is_some() {
            tx.app.copies.known.lock().remove(&thread.id);
            return Ok(true);
        }
        if is_still {
            tx.app.copies.known.lock().entry(thread.id).or_default().failures += 1;
        }
        tx.then(move |_| let_go(copy));
    }
    now.map_or(Ok(false), |of| start(tx, thread, of))
}

/// The conversation was compacted by itself, or is gone.
pub fn forget(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        let mut all = app.copies.known.lock();
        let Some(known) = all.get_mut(&thread) else { return };
        let copy = known.copy.take();
        known.full = None;
        if known.failures == 0 {
            all.remove(&thread);
        }
        drop(all);
        if let Some(copy) = copy {
            let_go(copy);
        }
    });
}

/// The core ends, and the next one would not know what these are.
pub fn close(app: &App) {
    let all = take(&mut *app.copies.known.lock());
    all.into_values().filter_map(|known| known.copy).for_each(let_go);
}

/// What a copy of the conversation would be of, if there can be one.
fn source(db: &Tx, thread: &Thread) -> Result<Option<Source>> {
    let rules = compaction(&settings(db)?, thread);
    let is_wanted = rules.background_compaction && rules.auto_compact.is_some() && !thread.archived;
    if !is_wanted || thread.is_private() || thread.session_resume_at.is_some() {
        return Ok(None);
    }
    let Some(session) = thread.session_id.clone() else { return Ok(None) };
    let provider = db.app.providers.get(&thread.provider_id)?;
    let Some(protocol) = provider.protocol.filter(|protocol| protocol.compacts_a_copy()) else { return Ok(None) };
    // It makes room by itself then.
    if protocol == Protocol::Codex && codex::starts_at(db, &provider, thread, &rules)?.is_some() {
        return Ok(None);
    }
    let (generation, account, model) = (thread.session_generation, thread.account_id, thread.model.clone());
    Ok(Some(Source { session, generation, protocol, account, model, cwd: thread.cwd.clone(), rules }))
}

/// Has a copy made of the conversation as its last turn left it. Whether there will be one.
fn start(tx: &mut Tx, thread: &Thread, of: Source) -> Result<bool> {
    let is_done = |turn: &Turn| turn.status == TurnStatus::Done && !is_upkeep(turn);
    let Some(turn) = last_own(tx, thread.id)?.filter(is_done) else { return Ok(false) };
    let Some(Checkpoint { entry, .. }) = turn.checkpoint.filter(|at| at.session_id == of.session) else {
        return Ok(false);
    };
    let from = Point { turn: turn.id, place: None, entry, full: tokens(thread).unwrap_or_default() };
    Ok(begin(tx, thread, of, from))
}

/// The same, as it was at some point.
fn begin(tx: &mut Tx, thread: &Thread, of: Source, from: Point) -> bool {
    let failures = tx.app.copies.known.lock().get(&thread.id).map_or(0, |known| known.failures);
    if failures >= TRIES || tx.app.copies.early.lock().contains(&of.protocol) {
        return false;
    }
    let id = thread.id;
    tx.then(move |app| {
        let (wanted, unwanted) = oneshot::channel();
        let copy = Copy { of: of.clone(), from: from.clone(), made: None, taken: None, _wanted: wanted };
        app.copies.known.lock().entry(id).or_default().copy = Some(copy);
        drop(tokio::spawn(make(app, id, of, from, unwanted)));
    });
    true
}

/// Makes a copy, and has its conversation looked at again.
async fn make(app: &'static App, id: ThreadId, of: Source, from: Point, unwanted: oneshot::Receiver<()>) {
    // A core that ends waits for whoever holds this.
    let _ending = app.ending.subscribe();
    let (mut agent, mut name) = (None, None);
    let made = select! {
        made = timeout(PATIENCE, compacted(app, id, &of, &from, &mut agent, &mut name)) => Some(made),
        _ = unwanted => None,
    };
    // It writes in its file until it is gone, and makes it again if it has to.
    if let Some(agent) = agent {
        for event in agent.over().await {
            if let Event::Session { id, .. } = event
                && id != of.session
            {
                name = Some(id);
            }
        }
    }
    let file = name.and_then(|name| file::of(app, &of, &name));
    let made = match made {
        None => return file.map_or((), remove),
        Some(Ok(Ok(made))) => Ok(Made { file: file.clone(), ..made }),
        Some(Ok(Err(error))) => Err(error.problem().message),
        Some(Err(_)) => Err(format!("it was still running after {} s", PATIENCE.as_secs())),
    };
    if let Err(why) = &made {
        let message = format!("Background compaction dropped: {why}");
        let event = ("turns", "background-compaction.dropped");
        story::about(id, Level::Info, event, message, json!({ "reason": why }));
        file.into_iter().for_each(remove);
    }
    {
        let mut all = app.copies.known.lock();
        let is_this = |known: &&mut Known| known.copy.as_ref().is_some_and(|copy| copy.from.entry == from.entry);
        let Some(known) = all.get_mut(&id).filter(is_this) else {
            return made.ok().and_then(|made| made.file).map_or((), remove);
        };
        match (made, &mut known.copy) {
            (Ok(made), Some(copy)) => copy.made = Some(made),
            (_, copy) => (*copy, known.failures) = (None, known.failures + 1),
        }
    }
    let looked =
        app.write(|tx| tx.find::<Thread>(id)?.map_or(Ok(()), |thread| super::compact::consider(tx, thread.id)));
    if let Err(error) = looked {
        log!("{id}: could not be compacted once its copy was: {error:?}");
    }
    // The agent of a turn may wait for it.
    session::ring(app, id);
}

/// Has the agent compact a copy of a session. Its name is there as soon as it has one.
async fn compacted(
    app: &'static App,
    id: ThreadId,
    of: &Source,
    from: &Point,
    agent: &mut Option<Apart>,
    name: &mut Option<String>,
) -> Result<Made> {
    let account = app.read(|view| view.get::<Account>(of.account))?;
    let (protocol, mut session, env) = app.write(|tx| session::wanted(app, tx, id))?;
    session.model.clone_from(&of.model);
    (session.resume, session.resume_at) = (Some(of.session.clone()), Some(from.entry.clone()));
    session.servers.clear();
    (session.suggests, session.sums_up, session.attaches) = (false, false, false);
    if let Some(rules) = &mut session.compaction {
        rules.tokens = None;
    }
    let agent = agent.insert(Apart::ready(app, &account, (protocol, session, env))?);
    agent.tell(Command::Compact);
    let (mut compacted, mut read, mut window) = (None, None, None);
    loop {
        match agent.next().await? {
            Event::Session { id, .. } if id != of.session => *name = Some(id),
            Event::Part(part) => {
                if let Part::Compaction { post_tokens, .. } = part.0 {
                    compacted = Some(post_tokens);
                }
            }
            Event::Context { tokens, window: size, .. } => {
                window = size.or(window);
                read = compacted.is_some().then_some(tokens);
            }
            Event::Ask(_) => refuse!("its agent wanted to act"),
            Event::Done(Outcome::Done) => break,
            Event::Done(Outcome::Stopped) => refuse!("its agent stopped"),
            Event::Done(Outcome::Failed { message, .. }) => refuse!("{message}"),
            _ => {}
        }
    }
    let (Some(session), Some(tokens)) = (name.clone(), compacted) else { refuse!("its agent did not compact it") };
    // The request for the summary itself read all there was before.
    let tokens = tokens.or(read.filter(|read| *read < from.full));
    Ok(Made { session, file: None, tokens, window })
}

/// The conversation goes on in the copy, unless that would soon be full as well: whether the copy has all that was said
/// until the turn, or the entry in it, or has yet to be told of some.
fn swap(
    tx: &mut Tx,
    thread: &Thread,
    (turn, entry): (TurnId, Option<&str>),
    full: u64,
    Copy { of, from, made, .. }: &Copy,
) -> Result<Option<bool>> {
    let Some(made) = made else { return Ok(None) };
    if !has_room(limit(&of.rules), made.tokens, full.saturating_sub(from.full)) {
        return Ok(None);
    }
    let is_there = entry.is_none() && turn == from.turn && from.place.is_none();
    let is_whole = is_there || join(of, from, entry, made);
    let since = Since { turn: from.turn, place: from.place };
    if !is_whole && !messages::fits(tx, thread.id, since)? {
        return Ok(None);
    }
    let (now, id, generation) = (tx.now, thread.id, thread.session_generation + 1);
    left::shortened(tx, id, generation, (!is_whole).then_some(since))?;
    let is_unknown = made.tokens.is_none();
    let context = Context {
        tokens: made.tokens.unwrap_or_default(),
        window: made.window.or(thread.context.as_ref().and_then(|context| context.window)),
        at: now,
        pending: is_unknown.then_some(true),
        before: is_unknown.then_some(full),
        ..Context::default()
    };
    tx.edit(id, |thread: &mut Thread| {
        (thread.session_id, thread.session_resume_at) = (Some(made.session.clone()), None);
        thread.session_generation = generation;
        (thread.context, thread.prompt_cache) = (Some(context), None);
        thread.updated_at = now;
    })?;
    mochis::compacted(tx, id)?;
    guide::compacted(tx, id)?;
    let (role, state) = (Role::System, MessageState::Complete);
    let head = Head { id: MessageId::new(), thread_id: id, turn_id: turn, role, state, created_at: now };
    let (pre_tokens, post_tokens) = (Some(full), made.tokens);
    let part =
        Part::Compaction { trigger: Trigger::Auto, pre_tokens, post_tokens, summary: None, background: Some(true) };
    messages::publish(tx, head, &[part])?;
    // The process of the session it leaves ends.
    session::review(tx, id);
    let data = json!({ "tokens": full, "after": made.tokens, "whole": is_whole, "inTurn": entry.is_some() });
    tx.then(move |_| {
        let message = "Went on in a session compacted in the background".into();
        story::about(id, Level::Info, ("turns", "background-compaction.taken"), message, data);
    });
    Ok(Some(is_whole))
}

/// Whether a copy of that size is worth taking, with so much said since.
fn has_room(limit: Option<u64>, copy: Option<u64>, since: u64) -> bool {
    match (limit, copy) {
        (Some(limit), Some(copy)) => copy + since < limit / 5 * 4,
        (Some(limit), None) => since <= TAIL.min(limit / 4),
        (None, Some(_)) => true,
        (None, None) => since <= TAIL,
    }
}

/// Nobody takes this copy any more.
fn let_go(copy: Copy) {
    if let Some(file) = copy.made.and_then(|made| made.file) {
        remove(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_worth_taking_while_it_leaves_room() {
        let limit = Some(100_000);
        assert!(has_room(limit, Some(20_000), 59_999) && !has_room(limit, Some(20_000), 60_000));
        assert!(has_room(limit, None, 25_000) && !has_room(limit, None, 25_001), "a fourth of the limit");
        assert!(has_room(Some(500_000), None, TAIL) && !has_room(Some(500_000), None, TAIL + 1));
        assert!(
            has_room(None, Some(900_000), 900_000) && has_room(None, None, TAIL) && !has_room(None, None, TAIL + 1)
        );
    }
}
