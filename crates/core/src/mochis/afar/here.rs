//! The mochis of the other machines of the group, which look after the projects here.
//!
//! What such a mochi may do is decided here each time it asks: its machine has to be in the group, and the owner of this
//! one lets the mochis of the others in with the setting `groupBots`. Then it does what a mochi of this machine would.
//! What its machine says of it is its [`Lease`], and the table `stewards_desk` is what it follows here.

mod asked;
mod start;

pub use asked::{act, answer, send, thread, threads};
pub use start::start;

use super::{version, wire, wire::Lease};
use crate::{
    App,
    error::{Result, refuse},
    group::{self, Member},
    letters,
    mochis::{
        allowed::is_granted,
        resident::{self, Steward},
    },
    settings::settings,
    store::{Db, Tx},
    words::text,
};
use api::{
    AccountId, MochiId, ThreadId,
    letters::{HERE, Letter, LetterStatus},
    projects::Project,
    threads::Thread,
};
use std::{collections::BTreeMap, time::Duration};

pub const OFF: &str = "groupBots is off on this machine";
/// The mochis of one machine, and the conversations that one follows for one reason.
pub const MOST: usize = 200;
/// How long a conversation that a mochi wrote to stays its own while its machine does not say so: as long as the letter.
const KEPT: Duration = Duration::from_secs(6 * 60 * 60);
/// It started that one, which it hears of whenever its machine asks.
pub const FOR_GOOD: i64 = i64::MAX;
const PAGE: usize = 500;

/// A mochi of another machine as it asks for something, by a version of what that one says of it.
#[derive(Clone)]
pub struct Visitor {
    pub machine: Member,
    pub lease: Lease,
    asked: i64,
}

fn admit(db: &Db, from: &Member) -> Result<()> {
    if !settings(db)?.group_bots {
        refuse!("{OFF}");
    }
    if group::member(db, &from.card.core_id).is_err() {
        refuse!("operation: only a machine of this core's group looks after projects here");
    }
    Ok(())
}

pub fn leases(db: &Db, machine: &str) -> Result<Vec<Lease>> {
    let all = db.all("SELECT data FROM stewards WHERE machine = ?1", [machine], |row| row.get::<_, String>(0))?;
    Ok(all.iter().map(|lease| serde_json::from_str(lease)).collect::<serde_json::Result<_>>()?)
}

fn lease_of(db: &Db, machine: &str, mochi: MochiId) -> Result<Option<Lease>> {
    let lease = db.one::<String>("SELECT data FROM stewards WHERE machine = ?1 AND mochi = ?2", (machine, mochi))?;
    Ok(lease.map(|lease| serde_json::from_str(&lease)).transpose()?)
}

/// Keeps what a machine says of a mochi. What that one did here meanwhile stays on its desk until its machine lists it.
pub fn hold(tx: &mut Tx, machine: &str, lease: &Lease) -> Result<()> {
    let mochi = lease.agent_id;
    let known = "SELECT thread, until, version FROM stewards_desk WHERE machine = ?1 AND mochi = ?2";
    let known = tx.all(known, (machine, mochi), |row| {
        Ok((row.get::<_, ThreadId>(0)?, row.get::<_, Option<i64>>(1)?, row.get::<_, i64>(2)?))
    })?;
    for (thread, until, version) in known {
        let is_own = until.is_some_and(|until| until > tx.now.0) && !lease.let_go(thread, version);
        if lease.watched.contains(&thread) || lease.touched.contains(&thread) || is_own && !is_purged(tx, thread)? {
            continue;
        }
        let leave = "DELETE FROM stewards_desk WHERE machine = ?1 AND mochi = ?2 AND thread = ?3";
        tx.execute(leave, (machine, mochi, thread))?;
    }
    for (threads, touched) in [(&lease.touched, true), (&lease.watched, false)] {
        let sql = "INSERT INTO stewards_desk (machine, mochi, thread, touched, version) VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT DO UPDATE SET touched = ?4, until = NULL, version = ?5";
        threads.iter().try_for_each(|thread| tx.execute(sql, (machine, mochi, thread, touched, lease.v)).map(drop))?;
    }
    let lease = Lease { watched: vec![], touched: vec![], ..lease.clone() };
    let sql = "INSERT OR REPLACE INTO stewards (machine, mochi, data) VALUES (?1, ?2, ?3)";
    tx.execute(sql, (machine, mochi, serde_json::to_string(&lease)?)).map(drop)
}

/// Has a mochi follow a conversation for what it did here, `until` then. What it only wrote to stays that.
pub fn keep(tx: &mut Tx, machine: &str, mochi: MochiId, thread: ThreadId, until: i64, version: i64) -> Result<()> {
    let sql = "INSERT INTO stewards_desk (machine, mochi, thread, touched, until, version)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6)
        ON CONFLICT DO UPDATE SET touched = min(touched, ?4), until = ?5, version = ?6";
    tx.execute(sql, (machine, mochi, thread, until != FOR_GOOD, until, version)).map(drop)
}

fn check(lease: &Lease) -> Result<()> {
    text("lease.name", &lease.name, 100, true)?;
    let lists = [("watched", &lease.watched), ("touched", &lease.touched), ("dropped", &lease.dropped)];
    if let Some((list, _)) = lists.iter().find(|(_, threads)| threads.len() > MOST) {
        refuse!("lease.{list}: expected at most {MOST} ids");
    }
    Ok(())
}

/// Lets a mochi in with what its machine says of it, unless something newer is known.
fn enter(tx: &mut Tx, from: &Member, lease: Lease) -> Result<Visitor> {
    admit(tx, from)?;
    check(&lease)?;
    let (machine, asked) = (&from.card.core_id, lease.v);
    let known = lease_of(tx, machine, lease.agent_id)?;
    let lease = match known {
        Some(known) if known.v >= asked => known,
        _ => {
            hold(tx, machine, &lease)?;
            lease
        }
    };
    Ok(Visitor { machine: from.clone(), lease, asked })
}

impl Visitor {
    fn steward(self) -> Steward {
        Steward::Visitor(Box::new(self))
    }

    /// The same, if it still is one.
    pub fn now(&self, db: &Db) -> Result<Self> {
        admit(db, &self.machine)?;
        let lease = lease_of(db, &self.machine.card.core_id, self.lease.agent_id)?;
        let Some(lease) = lease.filter(|lease| lease.thread_id == self.lease.thread_id) else {
            refuse!("{} no longer looks after the projects of this machine", self.lease.name);
        };
        Ok(Self { lease, ..self.clone() })
    }

    /// Has what happens in a conversation told to it, even before its machine asks for that. One that it let go
    /// meanwhile stays off its desk.
    pub fn follow(&self, tx: &mut Tx, thread: ThreadId, started: bool) -> Result<()> {
        let (machine, mochi) = (&self.machine.card.core_id, self.lease.agent_id);
        let known = lease_of(tx, machine, mochi)?;
        if known.is_none_or(|lease| !started && lease.let_go(thread, self.asked)) {
            return Ok(());
        }
        let until = if started { FOR_GOOD } else { (tx.now + KEPT).0 };
        let sql = "INSERT INTO stewards_desk (machine, mochi, thread, touched, until, version)
            VALUES (?1, ?2, ?3, NOT ?4, ?5, ?6)
            ON CONFLICT DO UPDATE SET touched = 0, until = ?5 WHERE ?4";
        tx.execute(sql, (machine, mochi, thread, started, until, self.asked)).map(drop)
    }

    fn follows(&self, db: &Db, thread: ThreadId) -> Result<bool> {
        let sql = "SELECT 1 FROM stewards_desk WHERE machine = ?1 AND mochi = ?2 AND thread = ?3";
        Ok(db.one::<i64>(sql, (&self.machine.card.core_id, self.lease.agent_id, thread))?.is_some())
    }
}

/// A deleted conversation can still come back. One that is gone for good cannot.
fn is_purged(db: &Db, thread: ThreadId) -> Result<bool> {
    let sql = "SELECT 1 FROM threads WHERE id = ?1 UNION ALL SELECT 1 FROM trash WHERE id = ?1";
    Ok(db.one::<i64>(sql, [thread])?.is_none())
}

/// Whether a letter of a mochi of another machine may reach a conversation here.
pub fn covers(db: &Db, machine: &str, from: &api::letters::End, to: &Thread) -> Result<bool> {
    if !settings(db)?.group_bots || group::member(db, machine).is_err() || !resident::is_work(db, to)? {
        return Ok(false);
    }
    Ok(leases(db, machine)?.iter().any(|lease| lease.all && *from == lease.thread_id))
}

/// The letters of the mochis that may look after nothing here any more go nowhere.
pub fn recall(tx: &mut Tx, why: &str) -> Result<()> {
    let unread = "WHERE status IN ('queued', 'received', 'uncertain') AND status <> 'queued'
        AND data ->> 'origin' = 'resident' AND data ->> '$.from.coreId' <> ?1 ORDER BY seq";
    for letter in letters::all(tx, unread, [HERE])? {
        let Some(to) = letter.to.thread_id.thread().map(|to| tx.find::<Thread>(to)).transpose()?.flatten() else {
            continue;
        };
        if covers(tx, &letter.from.core_id, &letter.from.thread_id, &to)? {
            continue;
        }
        letters::recall(tx, to.id)?;
        if letters::find(tx, &letter.id)?.is_some_and(|now| now.status == LetterStatus::Received) {
            letters::reject(tx, &letter, why)?;
        }
    }
    Ok(())
}

/// How a conversation stands, for a mochi that may not see it any more.
pub fn shown(db: &Db, lease: &Lease, thread: ThreadId) -> Result<(api::residents::Row, bool)> {
    match db.find::<Thread>(thread)? {
        Some(thread) if lease.all && resident::is_work(db, &thread)? => Ok((resident::row(db, &thread)?, false)),
        found => Ok((wire::hidden(thread), found.is_none() && is_purged(db, thread)?)),
    }
}

/// `bot.lease`: all the mochis of a machine that look after something here. One that it leaves out is out.
pub async fn lease(app: &'static App, from: Member, asked: wire::Leases) -> Result<wire::Page> {
    app.write(|tx| {
        admit(tx, &from)?;
        let machine = &from.card.core_id;
        let Some(sent) = asked.leases else {
            return page(tx, machine, &asked.desk_cursor.unwrap_or_default());
        };
        if sent.len() > MOST {
            refuse!("bot.lease.leases: expected at most {MOST} leases");
        }
        // What came with a request since is newer.
        let known: BTreeMap<_, _> = leases(tx, machine)?.into_iter().map(|lease| (lease.agent_id, lease.v)).collect();
        for (mochi, _) in known.iter().filter(|(_, v)| **v <= asked.v) {
            if !sent.iter().any(|lease| lease.agent_id == *mochi) {
                forget(tx, machine, *mochi)?;
            }
        }
        for lease in sent {
            check(&lease)?;
            if known.get(&lease.agent_id).is_none_or(|v| *v <= asked.v) {
                hold(tx, machine, &Lease { v: asked.v, ..lease })?;
            }
        }
        recall(tx, "The project is no longer available to this mochi")?;
        let named = |project: Project| wire::Named { id: project.id.to_string(), name: project.name };
        let projects = resident::open_projects(tx)?.into_iter().map(named).collect();
        Ok(wire::Page { projects: Some(projects), ..page(tx, machine, "")? })
    })
}

fn forget(tx: &mut Tx, machine: &str, mochi: MochiId) -> Result<()> {
    for table in ["stewards", "stewards_desk", "stewards_news"] {
        tx.execute(&format!("DELETE FROM {table} WHERE machine = ?1 AND mochi = ?2"), (machine, mochi))?;
    }
    Ok(())
}

/// How all that the mochis of a machine follow here stands, after the one that ended the page before.
fn page(tx: &mut Tx, machine: &str, after: &str) -> Result<wire::Page> {
    let mut page = wire::Page { revision: version(tx)?, ..wire::Page::default() };
    let next = "SELECT DISTINCT thread FROM stewards_desk WHERE machine = ?1 AND thread > ?2 ORDER BY thread LIMIT ?3";
    let mut threads: Vec<ThreadId> = tx.all(next, (machine, after, PAGE as i64 + 1), |row| row.get(0))?;
    if threads.len() > PAGE {
        threads.truncate(PAGE);
        page.desk_cursor = threads.last().map(ToString::to_string);
    }
    let leases = leases(tx, machine)?;
    for thread in threads {
        let who = "SELECT mochi, until = ?3 FROM stewards_desk WHERE machine = ?1 AND thread = ?2";
        let who = tx.all(who, (machine, thread, FOR_GOOD), |row| {
            Ok((row.get::<_, MochiId>(0)?, row.get::<_, Option<bool>>(1)? == Some(true)))
        })?;
        for (mochi, is_new) in who {
            let Some(lease) = leases.iter().find(|lease| lease.agent_id == mochi) else { continue };
            let (row, purged) = shown(tx, lease, thread)?;
            if is_new && row.project_id.is_some() {
                page.started.push(wire::Began { agent_id: mochi, row: row.clone() });
            }
            page.desk_rows.push(wire::Placed { agents: vec![mochi], row, purged });
        }
        tx.execute("UPDATE stewards_desk SET stale = 0 WHERE machine = ?1 AND thread = ?2", (machine, thread))?;
    }
    Ok(page)
}

/// The projects here that have a name, or the one that has it as its id.
fn named(db: &Db, lease: &Lease, wanted: &str) -> Result<Vec<Project>> {
    let mut projects = if lease.all { resident::open_projects(db)? } else { vec![] };
    let (wanted, is_id) = (wanted.trim(), projects.iter().any(|project| project.id.as_str() == wanted.trim()));
    projects.retain(|project| {
        if is_id { project.id.as_str() == wanted } else { project.name.trim().to_lowercase() == wanted.to_lowercase() }
    });
    Ok(projects)
}

/// The project here where a child of a mochi works: the one it named, on an account that the owner grants it.
pub fn of_child(
    db: &Db,
    from: &Member,
    parent: ThreadId,
    wanted: Option<&str>,
    account: Option<AccountId>,
) -> Result<Project> {
    admit(db, from)?;
    let lease = leases(db, &from.card.core_id)?.into_iter().find(|lease| lease.all && lease.thread_id == parent);
    let Some(lease) = lease else {
        refuse!("delegation.start.parent: {parent} is no personal mochi of {} here", from.card.name);
    };
    if let Some(account) = account
        && !is_granted(db, lease.agent_id, account)?
    {
        refuse!("delegation.start.accountId: account is not granted to this mochi");
    }
    let Some(wanted) = wanted.map(str::trim).filter(|wanted| !wanted.is_empty()) else {
        refuse!("delegation.start.project: a mochi names the project with --project");
    };
    let mut found = named(db, &lease, wanted)?;
    let list = |projects: &[Project], name: fn(&Project) -> &str| {
        if projects.is_empty() { "none".into() } else { projects.iter().map(name).collect::<Vec<_>>().join(", ") }
    };
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => {
            let all = list(&resident::open_projects(db)?, |project| &project.name);
            refuse!("delegation.start.project: {wanted} is not an open project here; its projects are {all}")
        }
        many => {
            let ids = list(&found, |project| project.id.as_str());
            refuse!("delegation.start.project: {many} projects are named {wanted} here; name one by id: {ids}")
        }
    }
}

/// Whether a letter that came from another machine is one of this mochi.
pub fn writes_as(db: &Db, mochi: MochiId, letter: &Letter) -> Result<bool> {
    let lease = lease_of(db, &letter.from.core_id, mochi)?;
    Ok(lease.is_some_and(|lease| letter.from.thread_id == lease.thread_id))
}

/// Whether a mochi of another machine started a conversation here.
pub fn started(db: &Db, machine: &str, mochi: MochiId, thread: ThreadId) -> Result<bool> {
    let sql = "SELECT 1 FROM stewards_desk WHERE machine = ?1 AND mochi = ?2 AND thread = ?3 AND until = ?4";
    Ok(db.one::<i64>(sql, (machine, mochi, thread, FOR_GOOD))?.is_some())
}
