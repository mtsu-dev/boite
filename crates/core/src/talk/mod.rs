//! What the agents of ordinary conversations say to each other: whom each may reach, and what it may hear.
//!
//! What a conversation allows is the document `talk/<conversation>`. The setting `coordinationReach` narrows it for all
//! of them, and [`refusal`] is the one place where both are read. A parent and its children need none of this: they are
//! a [`team`](crate::team). What is said is a [letter](letters) like theirs, and [`post`] writes it.

pub mod abroad;
pub mod directory;
mod letter;
pub mod mail;
pub mod read;
mod send;
mod wait;

pub use directory::last_completed;
pub use letter::{agent, prompt};
pub use send::{FRESH, post, send};
pub use wait::{Waiting, is_awaited};

use crate::{
    App,
    agent::started_by,
    contacts,
    error::{Result, refuse},
    group, letters,
    mochis::{self, afar::here as stewards},
    router::Routes,
    settings::settings,
    store::{Db, Document, Tx},
    turns, wakes,
};
pub use api::talk::Config;
use api::{
    ThreadId, Time,
    letters::{Address, HERE, Letter, LetterStatus, Mode, Origin},
    settings::Reach,
    talk::{
        Changed, Configure, ConfigureParams, Get, ListArchived, ListContacts, MergeBack, Read, Relation, Search, Seen,
        Send, Talk, Unarchive, Wait,
    },
    threads::{Thread, ThreadParams},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const OFF: &str = "Coordination disabled";
const NEAR: &str = "Cross-project or cross-machine coordination disabled";
const HOUR: Duration = Duration::from_secs(60 * 60);
/// How many letters a person sees.
const SHOWN: u32 = 100;

pub fn routes(routes: &mut Routes) {
    routes.read::<Get>(|view, ThreadParams { thread_id }| Ok(told(view.app, talk(view, thread_id)?)));
    routes.write::<Configure>(configure);
    routes.call::<ListContacts, _>(abroad::directory);
    routes.read::<ListArchived>(directory::archived);
    routes.write::<Unarchive>(directory::unarchive);
    routes.call::<Search, _>(abroad::search);
    routes.call::<Read, _>(abroad::read);
    routes.write::<Send>(|tx, asked| send(tx, asked, Origin::Agent).map(|letter| signed(tx.app, letter)));
    routes.call::<Wait, _>(wait::wait);
    routes.write::<MergeBack>(|tx, asked| send::merge_back(tx, asked).map(|letter| signed(tx.app, letter)));
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Kept {
    config: Config,
    /// The pause is of the core, for a turn that a person stopped.
    #[serde(default)]
    stopped: bool,
}

impl Document for Kept {
    const NAME: &str = "talk";
    type Id = ThreadId;
}

fn keep(tx: &mut Tx, thread: ThreadId, kept: &Kept) -> Result<()> {
    kept.put(tx, thread)?;
    changed(tx, thread);
    Ok(())
}

/// Takes over what a conversation allowed in the core before this one.
pub fn take_over(tx: &mut Tx, thread: ThreadId, config: Config, stopped: bool) -> Result<()> {
    Kept { stopped: stopped && config.paused, config }.put(tx, thread)
}

pub fn config(db: &Db, thread: ThreadId) -> Result<Config> {
    Ok(Kept::of(db, thread)?.config)
}

/// The same as its agent is told of it. A stop pauses only until its person writes, which is before an agent reads this.
pub fn told_config(db: &Db, thread: ThreadId) -> Result<Config> {
    let Kept { config, stopped } = Kept::of(db, thread)?;
    Ok(Config { paused: config.paused && !stopped, ..config })
}

/// Tells whoever looks at the letters of a conversation, or waits for one, to look again.
pub fn changed(tx: &mut Tx, thread: ThreadId) {
    tx.emit(&Changed { thread_id: thread });
    tx.then(|app| app.stirred.ring());
}

fn configure(tx: &mut Tx, ConfigureParams { thread_id, config }: ConfigureParams) -> Result<Talk> {
    let thread = tx.get::<Thread>(thread_id)?;
    if thread.archived {
        refuse!("coordination requires an unarchived thread");
    }
    if config.resources.chars().count() > 500 {
        refuse!("config: expected mode off/brief/team, resources up to 500 characters, remote and paused booleans");
    }
    if config.paused {
        wakes::forget(tx, thread_id)?;
        turns::woke(tx, thread_id)?;
    }
    let (is_off, is_near) = (config.mode == Mode::Off, !config.remote);
    keep(tx, thread_id, &Kept { config, stopped: false })?;
    letters::recall(tx, thread_id)?;
    if is_off || is_near {
        // What it no longer hears or says is not heard later either.
        close(tx, thread_id, if is_off { OFF } else { NEAR })?;
    }
    turns::read_letters(tx, thread_id)?;
    // What became due in the pause woke nobody then.
    if !is_held(tx, thread_id)?
        && let Some(mochi) = mochis::of_thread(tx, thread_id)?
    {
        mochis::consider(tx, mochi.profile.id)?;
    }
    contacts::thread_changed(tx, &thread);
    Ok(told(tx.app, talk(tx, thread_id)?))
}

/// Rejects the letters on their way from and to a conversation that may be so no longer.
fn close(tx: &mut Tx, thread: ThreadId, why: &str) -> Result<()> {
    let open = "WHERE (reader = ?1 OR sender = ?1) AND status IN ('queued', 'received', 'uncertain') ORDER BY seq";
    let mut open = letters::all(tx, open, [thread])?;
    open.retain(|letter| !letters::is_family(letter));
    for letter in open {
        let reader = letter.to.thread_id.thread().filter(|_| letter.to.core_id == HERE);
        let is_out = match reader.map(|id| tx.find::<Thread>(id)).transpose()?.flatten() {
            Some(to) => kept_out(tx, &letter, &to)?.is_some(),
            None => true,
        };
        if !is_out {
            continue;
        }
        if let Some(reader) = reader {
            letters::recall(tx, reader)?;
        }
        if letters::find(tx, &letter.id)?.is_some_and(|letter| letter.status != LetterStatus::Uncertain) {
            letters::reject(tx, &letter, why)?;
        }
    }
    Ok(())
}

/// A person stopped its agent: letters do not wake it before that person writes again.
pub fn stopped(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Kept { config, .. } = Kept::of(tx, thread)?;
    if config.paused {
        return Ok(());
    }
    let paused = config.mode != Mode::Off;
    keep(tx, thread, &Kept { config: Config { paused, ..config }, stopped: true })
}

/// Whether a person paused its agent, or stopped it and has not written since.
pub fn is_held(db: &Db, thread: ThreadId) -> Result<bool> {
    let Kept { config, stopped } = Kept::of(db, thread)?;
    Ok(config.paused || stopped)
}

/// Refuses what the agent of a conversation that is held back would send, and says what holds it.
pub fn check_free(db: &Db, thread: ThreadId) -> Result<()> {
    match Kept::of(db, thread)? {
        Kept { config: Config { paused: false, .. }, .. } => Ok(()),
        Kept { stopped: true, .. } => refuse!(
            "coordination paused: this conversation was stopped, and may write again once the user sends it a message"
        ),
        _ => refuse!("coordination paused by the owner in Linked conversations"),
    }
}

/// A person writes in a conversation: a pause that was not that person's choice is over.
pub fn resumed(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Kept { config, stopped: true } = Kept::of(tx, thread)? else { return Ok(()) };
    keep(tx, thread, &Kept { config: Config { paused: false, ..config }, stopped: false })
}

/// Why nothing goes from the agent of one conversation to that of another, when that is so. It passes between two that
/// have no project, as mochis have none, though neither [finds](directory::reachable) the other.
pub fn refusal(db: &Db, from: ThreadId, to: &Thread) -> Result<Option<String>> {
    closed(db, from, to, |from, to| from.project_id == to.project_id)
}

/// Why the agent of one conversation neither finds nor reads another, when that is so.
pub fn hidden(db: &Db, from: ThreadId, to: &Thread) -> Result<Option<String>> {
    closed(db, from, to, are_near)
}

/// Whether an agent finds a conversation by itself, not because its mochi looks after the project of that one.
pub fn is_found(db: &Db, from: ThreadId, to: &Thread) -> Result<bool> {
    Ok(apart(db, from, to, are_near)?.is_none())
}

/// Why two conversations are closed to each other, unless they are `near`.
fn closed(db: &Db, from: ThreadId, to: &Thread, near: fn(&Thread, &Thread) -> bool) -> Result<Option<String>> {
    let is_led = writer(db, from, to)?.is_some() && mochis::leads(db, from, to)?;
    if is_led { Ok(None) } else { apart(db, from, to, near) }
}

/// The conversation that writes to another one, while both can.
fn writer(db: &Db, from: ThreadId, to: &Thread) -> Result<Option<Thread>> {
    // The salon of a council runs no agent, so nobody there would read it.
    let is_there = !to.archived && to.council_id.is_none();
    Ok(db.find::<Thread>(from)?.filter(|sender| !sender.archived && is_there))
}

/// The same as [`closed`], whoever looks after them.
fn apart(db: &Db, from: ThreadId, to: &Thread, near: fn(&Thread, &Thread) -> bool) -> Result<Option<String>> {
    let sender = writer(db, from, to)?;
    let (own, theirs) = (config(db, from)?, config(db, to.id)?);
    match sender.filter(|_| own.mode != Mode::Off && theirs.mode != Mode::Off) {
        Some(sender) if near(&sender, to) => Ok(None),
        Some(_) => Ok(too_far(&own, &theirs, reach(db, from)?).map(Into::into)),
        None => Ok(Some(NOWHERE.into())),
    }
}

/// Whether a mochi of another machine wrote it, which looks after the projects here.
fn is_stewards(letter: &Letter) -> bool {
    letter.origin == Origin::Resident && letter.from.core_id != HERE
}

/// The same for a letter that came, from here or from another machine.
fn kept_out(db: &Db, letter: &Letter, to: &Thread) -> Result<Option<String>> {
    let from = &letter.from;
    if contacts::is_outside(letter) {
        return Ok(contacts::kept_out(db, letter, to)?.map(Into::into));
    }
    if is_stewards(letter) {
        return Ok((!stewards::covers(db, &from.core_id, &from.thread_id, to)?).then(|| NOWHERE.into()));
    }
    if from.core_id == HERE {
        return match from.thread_id.thread() {
            Some(from) => refusal(db, from, to),
            None => Ok(Some(NOWHERE.into())),
        };
    }
    Ok(abroad::refusal(db, to, &from.core_id)?.map(Into::into))
}

/// Whether two conversations are of one project. Two that have none are strangers.
fn are_near(one: &Thread, other: &Thread) -> bool {
    one.project_id.is_some() && one.project_id == other.project_id
}

/// Why a conversation does not reach one that is not near, of two that speak at all.
fn too_far(own: &Config, theirs: &Config, reach: Reach) -> Option<&'static str> {
    if !own.remote || !theirs.remote {
        Some("both threads must enable coordination across projects")
    } else if reach == Reach::Project {
        Some(OUT_OF_REACH)
    } else {
        None
    }
}

const NOWHERE: &str = "recipient is unavailable or coordination is disabled";

/// Why the setting keeps a conversation from another one, and what the agent may ask the owner for.
macro_rules! out_of_reach {
    ($now:literal, $from:literal, $wanted:literal) => {
        concat!(
            "the setting coordinationReach is \"",
            $now,
            "\" on this machine, which keeps this thread from ",
            $from,
            "; ask the owner to open it with: boite settings request coordinationReach ",
            $wanted,
            " --why \"<reason>\""
        )
    };
}
pub(crate) use out_of_reach;
const OUT_OF_REACH: &str = out_of_reach!("project", "another project of this machine", "machine");

/// Whether an agent may leave something in the other projects of this machine, as it may write to their conversations.
pub fn may_leave(db: &Db, from: ThreadId) -> Result<()> {
    if !config(db, from)?.remote {
        refuse!("this thread is kept to its own project: its owner chose so in Communication between conversations");
    }
    if reach(db, from)? == Reach::Project {
        refuse!("{OUT_OF_REACH}");
    }
    Ok(())
}

/// How far the agent of a conversation reaches. That of the Operator speaks for the others, under the rules of contacts.
fn reach(db: &Db, from: ThreadId) -> Result<Reach> {
    Ok(if contacts::is_operator(db, from)? { Reach::Group } else { settings(db)?.coordination_reach })
}

/// Whether an agent may read a letter now. One it may not read waits, until it goes stale.
pub fn is_open(db: &Db, app: &App, letter: &Letter) -> Result<bool> {
    let Some(to) = letter.to.thread_id.thread() else { return Ok(false) };
    let (config, to) = (config(db, to)?, db.get::<Thread>(to)?);
    if contacts::is_outside(letter) {
        return Ok(!config.paused && config.mode != Mode::Off && contacts::is_open(db, app, letter, &to)?);
    }
    let from = letter.from.thread_id.thread();
    // A mochi reaches what it looks after, whatever that one allows to agents.
    if is_stewards(letter) {
        return stewards::covers(db, &letter.from.core_id, &letter.from.thread_id, &to);
    }
    if letter.origin == Origin::Resident {
        return from.map_or(Ok(false), |from| mochis::leads(db, from, &to));
    }
    // The start of a conversation was allowed, and its answer is no new contact.
    let answers = from.is_some_and(|from| letter.id == crate::agent::note_letter(from));
    Ok(!config.paused && config.mode != Mode::Off && (answers || kept_out(db, letter, &to)?.is_none()))
}

/// What the other end of a letter is to a conversation.
fn relation(db: &Db, own: &Thread, core: &str, other: Option<ThreadId>) -> Result<Relation> {
    // A contact does not name its conversation.
    let Some(other) = other else { return Ok(Relation::Machine) };
    let peer = db.find::<Thread>(other)?;
    Ok(if started_by(db, own.id)? == Some(Address { core_id: core.into(), thread_id: other.into() }) {
        Relation::Starter
    } else if started_by(db, other)? == Some(Address { core_id: HERE.into(), thread_id: own.id.into() }) {
        Relation::Started
    } else if core != HERE {
        Relation::Machine
    } else if own.parent_thread_id == Some(other) {
        Relation::Parent
    } else if peer.as_ref().is_some_and(|peer| peer.parent_thread_id == Some(own.id)) {
        Relation::Child
    } else if mochis::leads(db, other, own)? {
        Relation::Resident
    } else if peer.is_some_and(|peer| peer.project_id == own.project_id) {
        Relation::Project
    } else {
        Relation::OtherProject
    })
}

fn seen(db: &Db, own: &Thread, letter: Letter) -> Result<Seen> {
    let (from, to) = (&letter.from, &letter.to);
    let (core, other) =
        if from.thread_id == own.id { (&to.core_id, &to.thread_id) } else { (&from.core_id, &from.thread_id) };
    Ok(Seen { relation: Some(relation(db, own, core, other.thread())?), letter: letters::dated(letter) })
}

fn talk(db: &Db, id: ThreadId) -> Result<Talk> {
    let (thread, Kept { config, stopped }) = (db.get::<Thread>(id)?, Kept::of(db, id)?);
    // What the core writes to a parent, of a turn or a question of its child, is no word of either.
    const SAID: &str = "coalesce(data ->> 'origin', '') NOT IN ('result', 'question')";
    let shown = format!("WHERE (sender = ?1 OR reader = ?1) AND {SAID} ORDER BY seq DESC LIMIT ?2");
    let mut letters = letters::all(db, &shown, (id, SHOWN))?;
    letters.reverse();
    let hour = Time::now() - HOUR;
    let count = |sql: &str| db.one::<u32>(sql, (id, hour)).map(Option::unwrap_or_default);
    Ok(Talk {
        own: Address { core_id: HERE.into(), thread_id: id.into() },
        auto_paused: config.paused && stopped,
        config,
        messages: letters.into_iter().map(|letter| seen(db, &thread, letter)).collect::<Result<_>>()?,
        sent: count(&format!(
            "SELECT count(*) FROM letters WHERE sender = ?1 AND data ->> 'createdAt' > ?2 AND {SAID}"
        ))?,
        send_limit: None,
        wakes: count(
            "SELECT count(*) FROM turns WHERE thread = ?1 AND queued > ?2
                       AND data -> 'execution' ->> 'operation' = 'coordination'",
        )?,
        wake_limit: None,
        requests: contacts::requests(db, id)?,
    })
}

fn told(app: &App, talk: Talk) -> Talk {
    let sign = |seen: Seen| Seen { letter: signed(app, seen.letter), ..seen };
    Talk {
        own: Address { core_id: app.keys.id.clone(), ..talk.own },
        messages: talk.messages.into_iter().map(sign).collect(),
        ..talk
    }
}

fn signed(app: &App, mut letter: Letter) -> Letter {
    name_us(app, &mut letter.from.core_id, &mut letter.from.machine);
    name_us(app, &mut letter.to.core_id, &mut letter.to_machine);
    letter
}

/// This core writes itself down as [`HERE`]. Whoever reads an address is given its id, which is good on every machine.
fn name_us(app: &App, core_id: &mut String, machine: &mut String) {
    if core_id == HERE {
        core_id.clone_from(&app.keys.id);
        *machine = group::own_name();
    }
}

/// Its project, if a letter or a visit finds it put away, comes back.
pub fn restore_project(tx: &mut Tx, thread: &Thread) -> Result<()> {
    let Some(id) = thread.project_id else { return Ok(()) };
    if tx.get::<api::projects::Project>(id)?.archived == Some(true) {
        crate::projects::edit(tx, id, |project| project.archived = None)?;
    }
    Ok(())
}
