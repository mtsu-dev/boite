//! From one core to the next: how one leaves, and what the other makes of what it finds.
//!
//! An agent that survived is followed from the byte where the last core stopped. The turn of one that did not is
//! [cut](super::ends::End::Cut), and goes on by itself unless somebody closed Boite, or nobody was there for
//! [too long](super::comeback).

use super::{
    after::Cause,
    check,
    comeback::{expect, leave_be, since},
    ends::Again,
    has_running, last, prepare, pump, put_prompt, read_letters, resume,
    run::Run,
    session::{Followed, agent::Agent, follow, lost, wake},
    work_lost,
};
use crate::{
    App, background, council,
    error::{Result, log},
    goals, import, moves,
    providers::dsh,
    pulls,
    server::Ending,
    store::{Db, Tx},
    team,
    timers::{self, Timer},
    workflows,
};
use api::{
    ThreadId, Time, TurnId,
    threads::{BackgroundEnd, BackgroundRecord, Thread},
    turns::{HoldReason, QueueHold, Retry, Turn},
};
use futures_util::future::join_all;
use host::Status;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::time::timeout;

/// The document a core leaves when it was told to end: whether somebody closed it, or the next one goes on.
const CLOSED: &str = "closed";
/// How long agents at work have to say what they used, once they end with their core.
const LAST_COUNT: Duration = Duration::from_secs(2);
/// Why the turns end that the core before this one had under way: no agent outlives it.
pub const UPDATED: &str = "Boite was updated, and the agent did not survive it.";

/// How the Boite before this one left a conversation that is here now.
pub struct Arrival {
    /// It ended not longer ago than [the person allows](since).
    pub is_recent: bool,
    /// Somebody closed it.
    pub is_closed: bool,
    /// When it stopped the turn that is under way itself, for this one to go on with.
    pub handed: Option<Time>,
    /// What it had planned for the last turn, and what had cut that one, if not a limit.
    pub planned: Option<(Retry, Option<Cause>)>,
    /// What a person answered its agent, which never heard it.
    pub answers: Vec<String>,
    /// What its agent had running at rest or in a turn.
    pub work: Vec<BackgroundRecord>,
}

/// The core ends as it was told. If its agents end with it, the next one finds each conversation as it is now.
pub async fn leave(app: &'static App, ending: Ending) {
    if ending.is_whole() {
        let mut followed: Vec<_> = app.sessions.lock().drain().map(|(_, followed)| followed).collect();
        let _ = timeout(LAST_COUNT, join_all(followed.iter_mut().map(Followed::finish))).await;
        followed.into_iter().for_each(Followed::leave);
    }
    let is_closed = ending == Ending::All;
    if let Err(error) = app.write(|tx| {
        let live = app.hub.lock().live().clone();
        for (thread, running) in live.threads().filter_map(|thread| Some((thread, live.get(thread)?))) {
            Run::leave(tx, thread, running)?;
        }
        if is_closed {
            // What its agents have under way ends here, though the next core is the one that says so.
            tx.execute("UPDATE runs SET data = json_set(data, '$.seen', ?1)", [tx.now])?;
        }
        tx.put_document(CLOSED, &is_closed)
    }) {
        log!("the next start will take this for an accident: {error:?}");
    }
}

/// Goes on with every agent the last core left, and with everything it had to tell them.
pub fn recover(app: &'static App, survivors: Vec<Status>) -> Result<()> {
    let (told, old) = app.write(|tx| {
        hold_old_prompts(tx, None)?;
        let told = tx.document::<Option<bool>>(CLOSED)?;
        let closed = told == Some(true);
        let old = since(tx, tx.now)?;
        leave_be(tx, closed, old)?;
        goals::recover(tx, closed, old)?;
        workflows::recover(tx, closed, old)?;
        tx.execute("DELETE FROM documents WHERE id = ?1", [CLOSED])?;
        Ok((told, old))
    })?;
    expect(app)?;
    let left = app.read(|view| unready(view))?;
    let mut survivors: HashMap<_, _> = survivors.into_iter().map(|status| (status.child, status)).collect();
    let rows = app.read(|view| {
        view.all("SELECT id, data FROM runs", [], |row| Ok((row.get::<_, ThreadId>(0)?, row.get::<_, String>(1)?)))
    })?;
    for (thread, data) in rows {
        let run = serde_json::from_str::<Run>(&data).ok();
        let idle = run.as_ref().is_some_and(|run| run.turn.is_none() && run.background.is_empty());
        let recent = run.as_ref().is_some_and(|run| run.seen > old);
        // Its service or its container can end the agents as well, however it was told to end.
        let again = match told {
            Some(true) => Again::Closed,
            Some(false) if recent => Again::HandedOver(Time::now()),
            None if recent => Again::AfterCrash,
            _ => Again::IfAsked,
        };
        let goes_on = matches!(again, Again::HandedOver(_) | Again::AfterCrash);
        // However long ago somebody closed it, that is when it ended.
        let ended = run.as_ref().map(|run| run.seen).filter(|_| again == Again::Closed);
        let survivor = run.as_ref().and_then(|run| survivors.remove(&run.child));
        // However short an absence may be, it cut nothing of an agent that is still at work.
        let is_at_work = again != Again::Closed && survivor.as_ref().is_some_and(|status| status.exit.is_none());
        if !goes_on && !is_at_work {
            app.write(|tx| {
                tx.now = ended.unwrap_or(tx.now);
                team::cut(tx, thread)
            })?;
        }
        match (survivor, run) {
            (Some(status), Some(run)) => {
                if let Err(error) = Agent::has_servers(app, &run) {
                    log!("{thread}: its MCP servers are not known: {error:?}");
                }
                app.sessions.lock().insert(thread, follow(app, thread, Some((run, status))));
            }
            // It had nothing to do. What waits for it starts another.
            (_, Some(mut run)) if idle => app.write(|tx| {
                Run::forget(tx, thread)?;
                if goes_on { run.hands_on(tx) } else { Ok(()) }
            })?,
            (_, run) => {
                let why = "Boite was restarted, and the agent did not survive it.";
                let unheard = run.filter(|run| goes_on && run.read == 0 && !run.interrupted);
                if let Err(error) = app.write(|tx| match unheard {
                    Some(run) if begins_again(tx, &run)? => Ok(()),
                    _ => {
                        tx.now = ended.unwrap_or(tx.now);
                        lost(tx, thread, why, again)
                    }
                }) {
                    log!("{thread}: could not be closed: {error:?}");
                }
            }
        }
    }
    // Nobody knows them any more.
    survivors.into_keys().for_each(|child| app.host.discard(child));
    let (told, still) = app.read(|view| {
        let told = view.all("SELECT DISTINCT thread FROM commands", [], |row| row.get(0))?;
        Ok((told, unready(view)?))
    })?;
    told.into_iter().for_each(|thread| wake(app, thread));
    // Those that began meanwhile are prepared already: a second copy would have what their calls did since the first.
    left.intersection(&still).for_each(|(thread, turn)| prepare(app, *thread, *turn));
    Ok(())
}

/// The turns that miss their folder or the copy of its files. One that went ahead of its copy may even be over.
fn unready(db: &Db) -> Result<HashSet<(ThreadId, TurnId)>> {
    let sql = "SELECT thread, held FROM commands WHERE held IS NOT NULL
               UNION SELECT substr(documents.id, 9), value FROM documents,
                      json_each(iif(json_valid(documents.data), documents.data, '{}'))
                      WHERE documents.id GLOB 'copying/*'";
    let all = db.all(sql, [], |row| Ok(row.get(0).and_then(|thread| Ok((thread, row.get(1)?)))))?;
    let read = all.into_iter().filter_map(|one| one.inspect_err(|why| log!("a turn without its folder: {why}")).ok());
    Ok(read.collect())
}

/// Starts another agent for a turn whose own may never have begun: the journal knows one before the host does, and
/// nobody heard a word of it.
fn begins_again(tx: &mut Tx, run: &Run) -> Result<bool> {
    let begins = run.turn.map_or(Ok(false), |turn| resume::start_again(tx, turn))?;
    if begins {
        dsh::clear(run);
        Run::forget(tx, run.thread)?;
    }
    Ok(begins)
}

/// A conversation of the Boite before this one goes on with all that was under way in it, as [after](recover) any other
/// absence. It is called once the whole of it is here, in the change that says so.
pub fn came_in(tx: &mut Tx, thread: ThreadId, arrival: Arrival) -> Result<()> {
    let Arrival { is_recent, is_closed, handed, planned, answers, mut work } = arrival;
    let goes_on = is_recent && !is_closed;
    if goes_on {
        tx.app.returning.lock().expect([thread]);
    } else {
        // Its round is over with the council, and no pause that somebody has to lift is worth that.
        if team::council(tx, thread)?.is_none() {
            team::cut(tx, thread)?;
        }
        hold_old_prompts(tx, Some(thread))?;
    }
    goals::go_on(tx, thread, is_recent, is_closed, since(tx, tx.now)?)?;
    workflows::came_in(tx, thread, goes_on)?;
    council::came_in(tx, thread, goes_on)?;
    let (left, was_at_rest) = (background::names(&work), !has_running(tx, thread)?);
    background::lose(tx, thread, &mut work, vec![], BackgroundEnd::CoreRestarted)?;
    let again = match handed {
        _ if !goes_on => Again::IfAsked,
        Some(at) => Again::HandedOver(at),
        None => Again::AfterCrash,
    };
    lost(tx, thread, UPDATED, again)?;
    if was_at_rest && goes_on && !left.is_empty() {
        work_lost(tx, thread, left)?;
    }
    if let Some((retry, cause)) = planned.filter(|_| !is_closed)
        && let Some(turn) = last(tx, thread)?.filter(|turn| turn.id == retry.turn_id)
    {
        if cause.is_some() {
            resume::note(tx, thread, |trouble| (trouble.cut, trouble.cause) = (retry.attempt, cause))?;
        }
        resume::plan(tx, &turn, retry)?;
    }
    moves::came_in(tx, thread)?;
    let Thread { snoozed_until, wake, .. } = tx.get(thread)?;
    snoozed_until.map_or(Ok(()), |until| timers::set(tx, &Timer::Snooze(thread), until))?;
    wake.map_or(Ok(()), |wake| timers::set(tx, &Timer::Wake(thread), wake.at))?;
    pulls::back(tx, thread)?;
    read_letters(tx, thread)?;
    if !answers.is_empty() {
        unheard(tx, thread, answers.join("\n\n"), goes_on)?;
    }
    pump(tx, thread)
}

/// What a person answered goes as a prompt after what is under way, or waits for them to say so.
fn unheard(tx: &mut Tx, thread: ThreadId, prompt: String, goes: bool) -> Result<()> {
    if let Err(error) = check(tx, &tx.get(thread)?, None) {
        log!("import: an answer to the agent of {thread} stays there: {}", error.problem().message);
        return Ok(());
    }
    let asked = api::from_value(&json!({ "threadId": thread, "prompt": prompt }))?;
    let turn = put_prompt(tx, asked, "", None, None)?;
    let hold = QueueHold { reason: HoldReason::CoreRestarted, since: tx.now };
    if goes { Ok(()) } else { tx.edit(turn.id, |turn: &mut Turn| turn.queue_hold = Some(hold)).map(drop) }
}

/// Has a person say whether what waited through a long absence still goes, in `one` conversation or in all that are here.
fn hold_old_prompts(tx: &mut Tx, one: Option<ThreadId>) -> Result<()> {
    let now = tx.now;
    let old = since(tx, now)?;
    let waiting = "AS waiting INDEXED BY turns_active
        WHERE status = 'queued' AND data ->> 'queueHold' IS NULL AND thread = coalesce(?2, thread)
        AND NOT EXISTS (SELECT 1 FROM runs WHERE id = waiting.thread AND data ->> 'seen' > ?1)
        AND NOT EXISTS (SELECT 1 FROM turns WHERE thread = waiting.thread AND queued > ?1)";
    for turn in tx.rows::<Turn>(waiting, (old, one))? {
        // How long the Boite before this one was away is looked at when it comes in.
        if one.is_none() && import::is_coming(tx, turn.thread_id)? {
            continue;
        }
        let hold = QueueHold { reason: HoldReason::CoreRestarted, since: now };
        tx.edit(turn.id, |turn: &mut Turn| turn.queue_hold = Some(hold))?;
    }
    Ok(())
}
