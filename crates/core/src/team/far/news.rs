//! What waits for a machine and goes on a [visit](crate::group::visit): the stops of the children that it has, and how
//! those stand that work here for one of its conversations.
//!
//! Nothing of it is a list of its own. A stop stays with its child until the machine took it, and a child here has news
//! as long as it changed after what was last told. All of it can be told twice.

use super::{
    Away, Guest, hear, moved, state,
    wire::{Asked, Lookup, Report, Reports, Said, Stop, Stops},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    group::{Member, ask},
    letters, moves,
    store::{Db, Document, Row, Tx},
    team::{
        ends::LONGEST,
        is_running,
        long::{self, PROGRESS},
    },
    turns, words, workflows,
};
use api::{
    ThreadId, Time,
    letters::{Correspondent, Letter, Origin},
    team::Config,
    threads::{Thread, ThreadStatus},
};
use serde::{Deserialize, Serialize};
use serde_json::value::to_raw_value;
use std::time::Duration;

/// How many letters of a child go in one question, and how many news are read out of one.
const LETTERS: usize = 8;
const MANY: usize = 500;
/// How long a start may be on its way: a machine does not listen to one that is older.
const ON_ITS_WAY: Duration = Duration::from_secs(2 * 60);

/// When a machine is to be visited for something of this, if it is.
pub fn again(db: &Db, now: Time, machine: &str) -> Result<Option<Time>> {
    let waits = "SELECT 1 FROM guests WHERE machine = ?1 AND waits
                  UNION ALL SELECT 1 FROM away WHERE machine = ?1 AND child IS NOT NULL AND data ->> 'stop' IS NOT NULL";
    if db.one::<i64>(waits, [machine])?.is_some() {
        return Ok(Some(now));
    }
    let unnamed = unnamed(db, machine)?.into_iter().map(|away| (away.made + ON_ITS_WAY).max(now));
    Ok(unnamed.min())
}

/// Those whose machine did not say yet whether it started them.
fn unnamed(db: &Db, machine: &str) -> Result<Vec<Away>> {
    db.rows("WHERE machine = ?1 AND child IS NULL", [machine])
}

/// Tells a machine all of it.
pub async fn hand_over(app: &'static App, to: &Member) -> Result<()> {
    find(app, to).await?;
    stop(app, to).await?;
    let id = &to.card.core_id;
    for guest in app.read(|view| view.rows::<Guest>("WHERE machine = ?1 AND waits ORDER BY rowid", [id]))? {
        report(app, to, guest.id).await?;
    }
    Ok(())
}

/// What a machine answered, unless it did not. A refusal is its last word: there is nothing to try again.
fn last_word<T>(to: &Member, answer: Result<T>) -> Result<Option<T>> {
    match answer {
        Ok(answer) => Ok(Some(answer)),
        Err(error @ Error::Unavailable(_)) => Err(error),
        Err(error) => {
            log!("subagents of {}: {}", to.card.name, error.problem().message);
            Ok(None)
        }
    }
}

/// Asks for the children of which only the request is known. One that was never started leaves.
async fn find(app: &'static App, to: &Member) -> Result<()> {
    for away in app.read(|view| unnamed(view, &to.card.core_id))? {
        let (parent_id, request_id, fingerprint) = (away.parent, away.request.clone(), away.print.clone());
        let lookup = Asked::Lookup(Lookup { lookup: true, parent_id, request_id, fingerprint });
        let started = last_word(to, ask::ask::<ask::Start>(app, to, &lookup).await)?.flatten();
        app.write(|tx| {
            let Some(away) = tx.find::<Away>(away.id())?.filter(|away| away.child.is_none()) else { return Ok(()) };
            if let Some(started) = started {
                let root = away.parent;
                hear(tx, to, away, started.child_id, started.at, Some(started.state))?;
                return moved(tx, root);
            }
            if away.made + ON_ITS_WAY <= tx.now { tx.remove::<Away>(away.id()).map(drop) } else { Ok(()) }
        })?;
    }
    Ok(())
}

async fn stop(app: &'static App, to: &Member) -> Result<()> {
    let filter = "WHERE machine = ?1 AND child IS NOT NULL AND data ->> 'stop' IS NOT NULL LIMIT 200";
    let stopped = app.read(|view| view.rows::<Away>(filter, [&to.card.core_id]))?;
    let stops = stopped.iter().filter_map(|away| {
        let (child_id, stop) = (away.child?, away.stop?);
        let key = format!("child:{child_id}:{}", stop.seq);
        let silent = stop.silent && !stop.retire;
        let workflow = away.work.is_some() && !stop.retire;
        Some(Stop { key, seq: stop.seq, parent_id: away.parent, child_id, retire: stop.retire, silent, workflow })
    });
    let stops = stops.map(|stop| Ok(to_raw_value(&stop)?)).collect::<Result<Vec<_>>>()?;
    if stops.is_empty() {
        return Ok(());
    }
    last_word(to, ask::ask::<ask::Stop>(app, to, &Stops { stops }).await)?;
    app.write(|tx| {
        for before in &stopped {
            let sent = before.stop.map(|stop| stop.seq);
            let Some(now) = tx.find::<Away>(before.id())? else { continue };
            if now.stop.map(|stop| stop.seq) == sent {
                tx.put(&Away { stop: None, ..now })?;
            }
        }
        // That was all that was left of those whose parent is gone.
        let gone = "DELETE FROM away WHERE data ->> 'stop' IS NULL AND parent NOT IN (SELECT id FROM threads)
                      AND parent NOT IN (SELECT id FROM trash UNION ALL SELECT id FROM shelved)";
        tx.execute(gone, []).map(drop)
    })
}

/// How a child here stands, and what it wrote.
async fn report(app: &'static App, to: &Member, child: ThreadId) -> Result<()> {
    let sent = app.read(|view| {
        let guest = view.get::<Guest>(child)?;
        if guest.gone {
            return Ok((guest, None, vec![], false));
        }
        let mut letters = letters::for_machine(view, child, &to.card.core_id)?;
        let is_all = letters.len() <= LETTERS;
        letters.truncate(LETTERS);
        let state = state(view, &guest)?;
        Ok((guest, Some(state), letters, is_all))
    })?;
    let (guest, state, letters, is_all) = sent;
    let entry = |key: String, letter: Option<Said>| Report {
        key,
        parent_id: guest.parent,
        child_id: child,
        request_id: guest.request.clone(),
        at: guest.at,
        state: state.clone(),
        removed: guest.gone,
        letter,
    };
    // What it says of its end comes before that it has: the run of a step reads why.
    let reports = letters.iter().map(|letter| {
        // The name that says that a result is none.
        let request_id = match letter.id.strip_prefix("interrupted:") {
            Some(turn) => format!("result:interrupted:{turn}"),
            None => letter.id.clone(),
        };
        let origin = if letter.origin == Origin::User { Origin::Agent } else { letter.origin };
        let said = Said { origin, request_id, text: letter.text.clone(), checkpoint: letter.checkpoint };
        entry(format!("letter:{child}:{}", said.request_id), Some(said))
    });
    let reports = reports.chain([entry(format!("state:{child}"), None)]);
    let reports = reports.map(|report| to_raw_value(&report)).collect::<serde_json::Result<Vec<_>>>()?;
    last_word(to, ask::ask::<ask::Report>(app, to, &Reports { reports }).await)?;
    app.write(|tx| {
        letters.iter().try_for_each(|letter| letters::delivered(tx, &letter.id))?;
        if guest.gone {
            return tx.remove::<Guest>(child).map(drop);
        }
        if is_all && tx.find::<Guest>(child)?.is_some() {
            tx.edit(child, |now: &mut Guest| now.told = guest.at)?;
        }
        Ok(())
    })
}

#[derive(Serialize, Deserialize)]
pub struct Heard {
    ok: bool,
}

/// The other end of that: what a machine says of the children that it has.
pub async fn heard(app: &'static App, from: Member, Reports { reports }: Reports) -> Result<Heard> {
    for report in reports.iter().take(MANY) {
        let read = serde_json::from_str::<Report>(report.get()).map_err(|error| Error::Invalid(error.to_string()));
        match read.and_then(|report| app.write(|tx| take_in(tx, &from, report))) {
            Ok(()) => {}
            Err(error @ Error::Internal(_)) => return Err(error),
            Err(error) => log!("subagents on {}: {}", from.card.name, error.problem().message),
        }
    }
    Ok(Heard { ok: true })
}

fn take_in(tx: &mut Tx, from: &Member, report: Report) -> Result<()> {
    let Report { parent_id: root, child_id: child, request_id, at, state, removed, letter, .. } = report;
    let its_own = "WHERE parent = ?1 AND machine = ?2 AND (child = ?3 OR child IS NULL AND data ->> 'request' = ?4)";
    let Some(mut away) = tx.rows::<Away>(its_own, (root, &from.card.core_id, child, request_id))?.pop() else {
        return Ok(());
    };
    if removed {
        tx.remove::<Away>(away.id())?;
        workflows::there::lost(tx, &away, &format!("the subagent on {} was deleted there", away.name))?;
        return moved(tx, root);
    }
    if let (Some(work), Some(said)) = (&mut away.work, &letter)
        && let Some(Ok(turn)) = said.request_id.strip_prefix("result:interrupted:").map(str::parse)
    {
        work.interruption = Some((turn, words::start(&said.text, LONGEST)));
    }
    let away = hear(tx, from, away, child, at, state)?;
    close(tx, &away, child)?;
    if let Some(said) = letter {
        post(tx, &away, child, said)?;
    } else if letters::waits(tx, root)? {
        // What the others said may have waited for this one alone.
        turns::read_letters(tx, root)?;
    }
    moved(tx, root)?;
    // A mochi goes to another machine once nobody works for it.
    moves::rested(tx, root)
}

/// The questions that a child no longer asks need no answer.
fn close(tx: &mut Tx, away: &Away, child: ThreadId) -> Result<()> {
    let needs = away.state.iter().flat_map(|state| &state.needs_input);
    let open: Vec<_> = needs.map(|need| name(child, &format!("question:{}", need.id()))).collect();
    let asked = "WHERE sender = ?1 AND reader = ?2 AND status = 'received' AND data ->> 'origin' = 'question'";
    for letter in letters::all(tx, asked, (child, away.parent))? {
        if !open.contains(&letter.id) {
            letters::withdraw(tx, &letter.id, "The question closed before it was delivered")?;
        }
    }
    match away.thread().transpose()? {
        // One that waits for an answer is at work too.
        Some(thread) if !is_running(&thread) => long::outdated(tx, child, None),
        _ => Ok(()),
    }
}

/// The name that a letter of a child elsewhere has here: it is written once, however often it comes.
fn name(child: ThreadId, request: &str) -> String {
    format!("far:{child}:{request}")
}

fn post(tx: &mut Tx, away: &Away, child: ThreadId, said: Said) -> Result<()> {
    let Said { origin, request_id, text, checkpoint } = said;
    let length = text.chars().count();
    if origin == Origin::User || request_id.is_empty() || request_id.len() > 160 || !(1..=LONGEST).contains(&length) {
        refuse!("a letter of {child} is none");
    }
    // The answer of a step goes to its run, and its questions stay on its card. That it works for long is for the agent
    // that started the run.
    if let Some(work) = &away.work
        && origin != Origin::Agent
        && !(request_id.starts_with(PROGRESS) && workflows::is_of_agent(tx, &work.step)?)
    {
        return Ok(());
    }
    let Some(parent) = tx.find::<Thread>(away.parent)?.filter(|parent| !parent.archived) else { return Ok(()) };
    if !Config::of(tx, parent.id)?.enabled {
        return Ok(());
    }
    let thread = away.thread().transpose()?;
    let id = name(child, &request_id);
    // The same report can come again, and is no news then.
    let tells = [PROGRESS, "result:"].iter().any(|what| request_id.starts_with(what));
    if tells && letters::find(tx, &id)?.is_none() {
        long::outdated(tx, child, None)?;
    }
    let letter = letters::of_team(tx, id, origin, &parent, &parent, text)?;
    let from = Correspondent {
        core_id: away.machine.clone(),
        machine: away.name.clone(),
        thread_id: child.into(),
        title: thread.as_ref().map_or_else(|| away.title.clone(), |thread| thread.title.clone()),
        status: thread.map_or(ThreadStatus::Idle, |thread| thread.status),
        project: away.state.as_ref().and_then(|state| state.project.clone()),
        ..letter.from
    };
    letters::write(tx, &Letter { from, checkpoint, ..letter })?;
    turns::read_letters(tx, parent.id)
}
