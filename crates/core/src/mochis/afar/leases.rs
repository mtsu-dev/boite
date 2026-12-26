//! What a machine is told of the mochis here: who they are, for the mochis there, and what each follows there, which is
//! what makes that machine say what becomes of it.

use super::{
    MOST, There, desk, here, reached, version,
    wire::{Card, Cards, Lease, Leases, Page},
};
use crate::{
    App,
    error::{Error, Result, log},
    group::{
        self, Member,
        ask::{self, OUT},
    },
    mochis::{self, Mochi, household},
    order,
    store::{Db, Document, Tx},
    team::far,
    words::{line, short},
};
use api::{MochiId, mochis::Standing, residents::Ward};
use serde::Serialize;
use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};

/// What changed together goes together.
const SOON: Duration = Duration::from_millis(500);
/// How much all the leases of a machine may weigh, which go in one question.
const ROOM: usize = ask::LARGEST - (16 << 10);
const CARDS: usize = 100;

/// Its machine says of it what it follows elsewhere: one of its person, that is not put away.
pub fn is_one(mochi: &Mochi) -> bool {
    mochi.profile.builtin.is_none() && mochi.profile.own.status != Standing::Archived
}

/// What a mochi asks a machine with.
pub fn of(db: &Db, mochi: &Mochi, machine: &str, v: i64) -> Result<Lease> {
    let sql =
        "SELECT thread, origin = 'touched', gone FROM desk_there WHERE mochi = ?1 AND machine = ?2 ORDER BY thread";
    let (agent_id, name) = (mochi.profile.id, mochi.name().to_string());
    let all = db.all(sql, (agent_id, machine), |row| {
        Ok((row.get(0)?, row.get::<_, bool>(1)?, row.get::<_, Option<i64>>(2)?))
    })?;
    let mut lease = Lease {
        agent_id,
        thread_id: mochi.thread(),
        name,
        project_ids: vec![],
        all: true,
        watched: vec![],
        touched: vec![],
        dropped: vec![],
        dropped_at: vec![],
        v,
    };
    for (thread, touched, gone) in all {
        match gone {
            Some(at) => {
                lease.dropped.push(thread);
                lease.dropped_at.push(at);
            }
            None if touched => lease.touched.push(thread),
            None => lease.watched.push(thread),
        }
    }
    Ok(lease)
}

/// Those of all the mochis here, as many as one question holds. The others are still let in when they ask themselves.
fn all(db: &Db, machine: &str, v: i64) -> Result<Vec<Lease>> {
    let mochis = mochis::all(db)?.into_iter().filter(is_one);
    let mut leases = mochis.map(|mochi| of(db, &mochi, machine, v)).collect::<Result<Vec<_>>>()?;
    order::by_key(&mut leases, |lease| lease.watched.is_empty() && lease.touched.is_empty());
    let (mut size, mut taken) = (0, 0);
    for lease in &leases {
        size += serde_json::to_string(lease)?.len() + 1;
        if size > ROOM || taken == MOST {
            log!("group: {} mochis are not said to {machine}", leases.len() - taken);
            break;
        }
        taken += 1;
    }
    leases.truncate(taken);
    Ok(leases)
}

fn cards(db: &Db) -> Result<Vec<Card>> {
    let all_paused = household(db)?.limits.paused;
    let card = |Mochi { profile, session, .. }: Mochi| Card {
        name: short(&line(&profile.own.name), 100),
        domain: short(&line(&profile.own.domain), 200),
        thread_id: session.thread_id,
        projects: vec![],
        paused: all_paused || profile.own.status == Standing::Paused,
    };
    let mochis = mochis::all(db)?.into_iter().filter(|mochi| mochi.profile.own.status != Standing::Archived);
    let mut cards: Vec<_> = mochis.map(card).collect();
    order::by_key(&mut cards, |card| card.name.to_lowercase());
    cards.truncate(CARDS);
    Ok(cards)
}

fn print(what: &impl Serialize) -> Result<u64> {
    let mut print = DefaultHasher::new();
    serde_json::to_string(what)?.hash(&mut print);
    Ok(print.finish())
}

/// What a machine should have been told.
struct Due {
    leases: Option<u64>,
    cards: Option<u64>,
}

fn due(db: &Db, app: &App, id: &str) -> Result<Due> {
    let (leases, cards) = (all(db, id, 0)?, cards(db)?);
    let is_news = !leases.is_empty() || There::of(db, id.into())?.leased;
    let (leases, cards) = (print(&leases)?, print(&cards)?);
    let peers = app.group.peers.lock();
    let told = peers.get(id).map(|peer| &peer.mochis);
    Ok(Due {
        leases: Some(leases).filter(|now| is_news && told.and_then(|told| told.leases) != Some(*now)),
        cards: Some(cards).filter(|now| told.and_then(|told| told.cards) != Some(*now)),
    })
}

pub fn wait(db: &Db, app: &App, id: &str) -> Result<bool> {
    let due = due(db, app, id)?;
    Ok(due.leases.is_some() || due.cards.is_some())
}

/// Something about the mochis here is another: the machines that have to know hear it.
pub fn changed(tx: &mut Tx) -> Result<()> {
    for other in group::others(tx, tx.app)? {
        let id = &other.card.core_id;
        if wait(tx, tx.app, id)? {
            group::soon(tx, id, SOON)?;
        }
    }
    Ok(())
}

pub async fn hand_over(app: &'static App, to: &Member) -> Result<()> {
    let id = &to.card.core_id;
    let due = app.read(|view| due(view, app, id))?;
    if let Some(print) = due.cards {
        let mochis = app.read(|view| cards(view))?;
        match ask::ask::<ask::Mochis>(app, to, &Cards { mochis }).await {
            Err(Error::Unavailable(why)) => return Err(Error::Unavailable(why)),
            Ok(theirs) => keep(app, id, theirs)?,
            // Its Boite does not know them yet.
            Err(_) => {}
        }
        app.group.peers.lock().entry(id.clone()).or_default().mochis.cards = Some(print);
    }
    let Some(print) = due.leases else { return Ok(()) };
    let told = tell(app, to).await;
    if let Err(Error::Unavailable(why)) = told {
        return Err(Error::Unavailable(why));
    }
    // One that refused says so itself when its owner changes their mind.
    app.group.peers.lock().entry(id.clone()).or_default().mochis.leases = Some(print);
    Ok(())
}

/// Tells a machine all the leases now, which makes it name its projects.
pub async fn tell(app: &'static App, to: &Member) -> Result<()> {
    let told = lease(app, to).await;
    reached(app, &to.card.core_id, told.as_ref().err().map(|error| describe(to, error)))?;
    told
}

/// Tells a machine all the leases, and hears how what they follow there stands.
async fn lease(app: &'static App, to: &Member) -> Result<()> {
    let id = &to.card.core_id;
    let (v, leases) = app.write(|tx| {
        let v = version(tx)?;
        Ok((v, all(tx, id, v)?))
    })?;
    let told: HashSet<_> = leases.iter().map(|lease| lease.agent_id).collect();
    let mut asked = Leases { v, leases: Some(leases), desk_cursor: None };
    loop {
        let page = ask::ask::<ask::Lease>(app, to, &asked).await?;
        let next = page.desk_cursor.clone();
        let is_new = asked.desk_cursor.is_none();
        app.write(|tx| take(tx, id, &told, page, is_new))?;
        if next.is_none() || next <= asked.desk_cursor {
            return Ok(());
        }
        asked = Leases { v, leases: None, desk_cursor: next };
    }
}

fn take(tx: &mut Tx, machine: &str, told: &HashSet<MochiId>, page: Page, is_first: bool) -> Result<()> {
    if is_first {
        let there = There::of(tx, machine.into())?;
        let projects = page.projects.unwrap_or(there.projects);
        There { projects, leased: !told.is_empty(), ..there }.put(tx, machine.into())?;
    }
    for placed in page.desk_rows {
        for mochi in placed.agents.iter().filter(|mochi| told.contains(mochi)) {
            desk::stands(tx, *mochi, machine, placed.row.clone(), placed.purged, page.revision)?;
        }
    }
    // The answer that said it started may be lost.
    for began in page.started.into_iter().filter(|began| told.contains(&began.agent_id)) {
        desk::adopt(tx, began.agent_id, machine, began.row, page.revision)?;
    }
    Ok(())
}

/// Why a machine does not do what a mochi asks for, on the desk of that one.
pub fn describe(to: &Member, error: &Error) -> String {
    let name = &to.card.name;
    match error {
        Error::Refused(why) if why == here::OFF => format!("{name} has groupBots off"),
        Error::Refused(why) if why == OUT => format!("{name} removed this machine from its group"),
        Error::Unavailable(why) => format!("{name} is unreachable: {}", reason(name, why)),
        Error::Refused(why) => format!("{name} refused: {why}"),
        _ => format!("{name} is unreachable: it answered something else"),
    }
}

/// What kept a machine from answering, without its name.
pub fn reason<'a>(name: &str, why: &'a str) -> &'a str {
    why.strip_prefix(name).map_or(why, |rest| rest.trim_start_matches([' ', ':']))
}

fn keep(app: &'static App, machine: &str, theirs: Cards) -> Result<()> {
    if theirs.mochis.len() > CARDS {
        return Err(Error::Invalid(format!("bot.roster.mochis: expected at most {CARDS} mochis")));
    }
    let mochis = theirs.mochis.into_iter().map(|card| Card {
        name: short(&line(&card.name), 100),
        domain: short(&line(&card.domain), 200),
        ..card
    });
    let mochis = mochis.filter(|card| !card.name.is_empty()).collect();
    app.write(|tx| {
        if group::member(tx, machine).is_err() {
            return Ok(());
        }
        There { mochis, ..There::of(tx, machine.into())? }.put(tx, machine.into())
    })
}

/// `bot.roster`: the other end of that, which nobody has to allow.
pub async fn met(app: &'static App, from: Member, theirs: Cards) -> Result<Cards> {
    keep(app, &from.card.core_id, theirs)?;
    Ok(Cards { mochis: app.read(|view| cards(view))? })
}

/// The mochis of the other machines, each with the address that its letters go to.
pub fn others(db: &Db) -> Result<Vec<(String, Card)>> {
    let members = super::members(db)?;
    let mut found = vec![];
    for member in &members {
        let there = There::of(db, member.card.core_id.clone())?;
        let called = far::called(&members, member);
        found.extend(there.mochis.into_iter().map(|card| (format!("{called}/{}", card.thread_id), card)));
    }
    Ok(found)
}

/// The projects of the other machines, as a mochi reads those where it works. One that is away or keeps the mochis out
/// has them too: who asks it reads why.
pub fn wards(db: &Db, app: &App) -> Result<Vec<Ward>> {
    let (members, mut wards) = (group::others(db, app)?, vec![]);
    for member in &members {
        let called = far::called(&members, member);
        wards.extend(projects(db, &member.card.core_id)?.into_iter().map(|project| Ward {
            id: format!("{}/{}", member.card.core_id, project.id),
            name: format!("{called}/{}", project.name),
            path: String::new(),
            machine: Some(called.clone()),
        }));
    }
    Ok(wards)
}

/// The projects of a machine as it said them last.
pub fn projects(db: &Db, machine: &str) -> Result<Vec<super::wire::Named>> {
    Ok(There::of(db, machine.into())?.projects)
}
