//! The conversations of other machines on the desks of the mochis here, each as its machine last said how it stands.
//!
//! A later word of that machine takes the place of an earlier one, whichever comes first. What a mochi took off its desk
//! is remembered, so that no late answer puts it back.

use super::{leases, members, unreachable, version, wire};
use crate::{
    App,
    error::Result,
    group::Member,
    mochis::{
        Mochi,
        desk::{GRACE, Word, last_word, pace},
        facts::{BATCH, Fact, tell},
    },
    store::{Db, Tx},
    team::far,
    words::{cut, short},
};
use api::{
    MochiId, ThreadId, Time,
    mochis::{Origin, PullState, Standing, Watch, WatchState, WatchedPull},
    pulls::PullState as BadgeState,
    residents::Row,
    threads::ThreadStatus,
    turns::TurnStatus,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

/// The conversations of one machine that a mochi follows, and those it took off its desk.
pub const MOST: usize = 200;
/// An archived one stays a day.
const ARCHIVED: Duration = Duration::from_secs(24 * 60 * 60);
const TOLD: usize = 1_500;

#[derive(Clone)]
pub struct Place {
    pub machine: String,
    pub origin: Origin,
    pub since: Time,
    /// Since when it is archived, or when its machine last said something else of it.
    pub seen: Time,
    pub revision: i64,
    pub row: Row,
    pub gone: Option<i64>,
    pub quiet: u32,
}

fn all(db: &Db, which: &str, mochi: MochiId, id: &str) -> Result<Vec<Place>> {
    let sql = format!(
        "SELECT machine, origin, since, seen, revision, row, gone, quiet FROM desk_there
         WHERE mochi = ?1 AND {which} ORDER BY since DESC, rowid DESC"
    );
    let places = db.all(&sql, (mochi, id), |row| {
        let Word(origin) = row.get(1)?;
        let place = (row.get(0)?, origin, row.get(2)?, row.get(3)?, row.get(4)?);
        Ok((place, row.get::<_, String>(5)?, row.get(6)?, row.get(7)?))
    })?;
    let place = |((machine, origin, since, seen, revision), row, gone, quiet): (_, String, _, _)| {
        Ok(Place { machine, origin, since, seen, revision, row: serde_json::from_str(&row)?, gone, quiet })
    };
    places.into_iter().map(place).collect()
}

fn find(db: &Db, mochi: MochiId, machine: &str, thread: ThreadId) -> Result<Option<Place>> {
    let all = all(db, "thread = ?2", mochi, &thread.to_string())?;
    Ok(all.into_iter().find(|place| place.machine == machine))
}

pub fn put(tx: &mut Tx, mochi: MochiId, place: &Place) -> Result<()> {
    let Place { machine, origin, since, seen, revision, row, gone, quiet } = place;
    let sql = "INSERT OR REPLACE INTO desk_there
        (mochi, machine, thread, origin, since, seen, revision, row, gone, quiet)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)";
    let row_text = serde_json::to_string(row)?;
    tx.execute(sql, (mochi, machine, row.id, Word(*origin), since, seen, revision, row_text, gone, quiet))?;
    let oldest = "DELETE FROM desk_there WHERE mochi = ?1 AND machine = ?2 AND thread IN (SELECT thread FROM desk_there
        WHERE mochi = ?1 AND machine = ?2 AND (gone IS NULL) = ?3 AND (gone IS NOT NULL OR (origin = 'touched') = ?4)
        ORDER BY coalesce(gone, seen) DESC LIMIT -1 OFFSET ?5)";
    tx.execute(oldest, (mochi, machine, gone.is_none(), *origin == Origin::Touched, MOST as i64))?;
    tx.mochis_changed();
    Ok(())
}

/// What a machine says of a conversation, no longer than it has to be.
pub fn fit(row: Row) -> Row {
    let short = |text: String, most| short(&text, most);
    let (title, project) = (short(row.title, 300), row.project.map(|name| short(name, 200)));
    Row { title, project, branch: row.branch.map(|name| short(name, 300)), machine: None, ..row }
}

/// The same place with a later word on how it stands. One that the mochi may not see stays as archived as it was.
fn renewed(known: Place, row: Row, revision: i64, now: Time) -> Place {
    let archived = if row.project_id.is_none() { known.row.archived } else { row.archived };
    let seen = if known.row.archived && archived { known.seen } else { now };
    Place { seen, revision, row: Row { archived, ..fit(row) }, ..known }
}

/// Puts a conversation on a desk, as the answer to what a mochi asked in version `asked`. One that it took off
/// meanwhile stays off.
pub fn follow(
    tx: &mut Tx,
    mochi: MochiId,
    machine: &str,
    row: Row,
    origin: Origin,
    revision: i64,
    asked: i64,
) -> Result<()> {
    let known = find(tx, mochi, machine, row.id)?;
    if known.as_ref().is_some_and(|known| known.gone.is_some_and(|gone| gone > asked)) {
        return Ok(());
    }
    let place = match known.filter(|known| known.gone.is_none()) {
        Some(known) => {
            let is_later = revision > known.revision;
            let known = Place { origin: known.origin.max(origin), ..known };
            if is_later { renewed(known, row, revision, tx.now) } else { known }
        }
        None => Place {
            machine: machine.into(),
            origin,
            since: tx.now,
            seen: tx.now,
            revision,
            row: fit(row),
            gone: None,
            quiet: 0,
        },
    };
    put(tx, mochi, &place)
}

/// One that a mochi started there, unless it knows or took it off its desk.
pub fn adopt(tx: &mut Tx, mochi: MochiId, machine: &str, row: Row, revision: i64) -> Result<()> {
    let is_active = tx.find::<Mochi>(mochi)?.is_some_and(|mochi| mochi.profile.own.status == Standing::Active);
    if !is_active || row.project_id.is_none() || find(tx, mochi, machine, row.id)?.is_some() {
        return Ok(());
    }
    follow(tx, mochi, machine, row, Origin::Started, revision, i64::MAX)
}

/// A machine says how a conversation stands that a mochi follows there.
pub fn stands(tx: &mut Tx, mochi: MochiId, machine: &str, row: Row, purged: bool, revision: i64) -> Result<()> {
    let known = find(tx, mochi, machine, row.id)?;
    let Some(known) = known.filter(|known| known.gone.is_none() && known.revision <= revision) else { return Ok(()) };
    if row.project_id.is_none() {
        forget_facts(tx, mochi, row.id)?;
        if purged {
            let sql = "DELETE FROM desk_there WHERE mochi = ?1 AND machine = ?2 AND thread = ?3";
            tx.execute(sql, (mochi, machine, row.id))?;
            tx.mochis_changed();
            return Ok(());
        }
    }
    put(tx, mochi, &renewed(known, row, revision, tx.now))
}

fn forget_facts(tx: &mut Tx, mochi: MochiId, thread: ThreadId) -> Result<()> {
    tx.execute("DELETE FROM facts WHERE mochi = ?1 AND thread = ?2 AND turn IS NULL", (mochi, thread)).map(drop)
}

/// Takes one off a desk. That is dated again each time: a letter whose answer was lost may have put it back there.
pub fn leave(tx: &mut Tx, mochi: MochiId, machine: &str, thread: ThreadId) -> Result<()> {
    forget_facts(tx, mochi, thread)?;
    let gone = Some(version(tx)?);
    let known = find(tx, mochi, machine, thread)?.unwrap_or_else(|| Place {
        machine: machine.into(),
        origin: Origin::Touched,
        since: tx.now,
        seen: tx.now,
        revision: 0,
        row: wire::hidden(thread),
        gone,
        quiet: 0,
    });
    put(tx, mochi, &Place { gone, ..known })
}

impl Place {
    /// Whether it is on the desk: its machine is in the group and lets the mochi see it.
    fn holds(&self, members: &[Member], now: Time) -> bool {
        self.gone.is_none()
            && self.row.project_id.is_some()
            && (!self.row.archived || self.seen > now - ARCHIVED)
            && members.iter().any(|member| member.card.core_id == self.machine)
    }
}

/// Those on a desk, with the name of the machine of each.
pub fn of(db: &Db, mochi: &Mochi, now: Time) -> Result<Vec<(String, Place)>> {
    if !leases::is_one(mochi) {
        return Ok(vec![]);
    }
    let members = members(db)?;
    let mut places = all(db, "?2 = ''", mochi.profile.id, "")?;
    places.retain(|place| place.holds(&members, now));
    let called = |place: Place| {
        let machine = members.iter().find(|member| member.card.core_id == place.machine);
        let machine = machine.map(|machine| far::called(&members, machine)).unwrap_or_default();
        (machine, place)
    };
    Ok(places.into_iter().map(called).collect())
}

/// Whether what happens in a conversation of another machine still concerns a mochi.
pub fn hears(db: &Db, mochi: MochiId, thread: ThreadId) -> Result<bool> {
    let (places, members) = (all(db, "thread = ?2", mochi, &thread.to_string())?, members(db)?);
    Ok(places.iter().any(|place| place.holds(&members, Time::now())))
}

fn state(row: &Row) -> WatchState {
    match row.status {
        _ if row.archived && row.done == Some(true) => WatchState::Done,
        _ if row.archived => WatchState::Archived,
        _ if row.questions > 0 || row.permissions > 0 => WatchState::NeedsYou,
        ThreadStatus::Running | ThreadStatus::Waiting => WatchState::Working,
        ThreadStatus::Queued => WatchState::Queued,
        ThreadStatus::Error => WatchState::Failed,
        ThreadStatus::Idle => WatchState::Idle,
    }
}

pub fn shown(app: &App, agent_id: MochiId, (machine, place): (String, Place)) -> Watch {
    let Place { machine: core, origin, since, row, .. } = place;
    let pull = row.pull_request.as_ref().map(|pull| WatchedPull {
        number: pull.number,
        url: pull.url.clone(),
        state: match pull.state {
            BadgeState::Open => PullState::Open,
            BadgeState::Merged => PullState::Merged,
            BadgeState::Closed => PullState::Closed,
        },
        checks: None,
    });
    Watch {
        agent_id,
        thread_id: row.id,
        state: state(&row),
        title: row.title,
        project_id: row.project_id.map(|project| format!("{core}/{project}")),
        origin,
        since,
        created_at: None,
        stalled_since: None,
        last_activity_at: row.updated_at,
        pull_request: pull,
        question: None,
        unreachable: unreachable(app, &core),
        core_id: Some(core),
        machine: Some(machine),
    }
}

/// What a mochi reads of them with its desk.
pub fn lines(tx: &Tx, mochi: &Mochi) -> Result<Vec<Value>> {
    let line = |(machine, place): (String, Place)| {
        let away = unreachable(tx.app, &place.machine).map(|why| format!("unreachable ({why})"));
        let state = away.map_or_else(|| json!(state(&place.row)), |away| json!(away));
        let thread = format!("{machine}/{}", place.row.id);
        json!({ "thread": thread, "title": place.row.title, "machine": machine, "state": state })
    };
    Ok(of(tx, mochi, tx.now)?.into_iter().map(line).collect())
}

/// `bot.event`: something happened in a conversation of another machine that a mochi here follows.
pub fn heard(tx: &mut Tx, from: &Member, event: wire::Event, revision: i64) -> Result<()> {
    let wire::Event { agent_id, kind, key, row, started, purged, what } = event;
    let (machine, thread) = (&from.card.core_id, row.id);
    let Some(mochi) = tx.find::<Mochi>(agent_id)?.filter(leases::is_one) else { return Ok(()) };
    stands(tx, agent_id, machine, row.clone(), purged && kind == wire::Kind::Row, revision)?;
    if started {
        adopt(tx, agent_id, machine, row.clone(), revision)?;
    }
    if mochi.profile.own.status != Standing::Active || kind == wire::Kind::Row || row.project_id.is_none() {
        return Ok(());
    }
    let members = members(tx)?;
    let place = find(tx, agent_id, machine, thread)?.filter(|place| place.holds(&members, tx.now));
    let Some(place) = place else { return Ok(()) };
    let waits = place.origin == Origin::Touched;
    let at = format!("{}/{thread}", far::called(&members, from));
    let about = format!("thread {at} on {}, titled {}", from.card.name, json!(row.title));
    let fact = Fact { key: format!("remote:{machine}:{key}"), thread: Some(thread), waits, ..Fact::default() };
    let fact = match (kind, what) {
        (wire::Kind::Turn, what) => {
            let status = what.status.unwrap_or(TurnStatus::Done);
            let pull = row.pull_request.map(|pull| {
                let state = json!(pull.state);
                let state = state.as_str().unwrap_or_default().to_string();
                format!("\nPull request #{} {state}: {}", pull.number, json!(pull.url))
            });
            let status_word = json!(status);
            let head =
                format!("Turn {} in {about}.{}\n", status_word.as_str().unwrap_or_default(), pull.unwrap_or_default());
            let needs = status == TurnStatus::Error;
            let after = if needs || what.mochi { BATCH } else { pace(place.quiet) };
            Fact { text: last_word(&head, what.answer.as_deref(), &at, waits), needs, after, ..fact }
        }
        (wire::Kind::Ask, wire::What { question: Some(asked), .. }) => {
            let options: BTreeMap<_, _> = asked.options.iter().map(|option| (&option.id, &option.label)).collect();
            let options =
                if options.is_empty() { String::new() } else { format!("\nOptions, by id: {}", json!(options)) };
            let text = format!(
                "The {about} asks the user, ask {} (still pending when you read this only if boite thread show {at} lists it).\nQuestion: {}{options}",
                asked.id,
                json!(cut(&asked.text, TOLD))
            );
            Fact { text, needs: true, after: BATCH, ..fact }
        }
        (wire::Kind::Permission, wire::What { permission: Some(asked), .. }) => {
            let why = asked.description.filter(|why| !why.is_empty());
            let why = why.map(|why| format!(", described as {}", json!(why))).unwrap_or_default();
            let text = format!(
                "The {about} waits on the user's permission for the tool {}{why}. Only the user can allow it.",
                json!(asked.tool)
            );
            Fact { text, needs: true, after: GRACE, ..fact }
        }
        _ => return Ok(()),
    };
    tell(tx, agent_id, fact)
}

/// A mochi heard of some in a turn: one that had nothing to say is left alone longer.
pub fn paced(tx: &mut Tx, mochi: MochiId, turn: api::TurnId, quiet: bool) -> Result<()> {
    let count = if quiet { "quiet + 1" } else { "0" };
    let told = "SELECT thread FROM facts WHERE turn = ?2";
    let sql = format!("UPDATE desk_there SET quiet = {count} WHERE mochi = ?1 AND thread IN ({told})");
    tx.execute(&sql, (mochi, turn)).map(drop)
}

impl Place {
    /// The same place where two have the conversation: for the stronger reason, since the last time, as it was said last.
    fn with(self, other: Self) -> Self {
        let (origin, since) = (self.origin.max(other.origin), self.since.max(other.since));
        Self { origin, since, ..if other.revision > self.revision { other } else { self } }
    }
}

fn kept(db: &Db, mochi: MochiId) -> Result<Vec<Place>> {
    all(db, "gone IS NULL AND ?2 = ''", mochi, "")
}

fn own(db: &Db, mochi: MochiId, place: &Place) -> Result<Option<Place>> {
    Ok(find(db, mochi, &place.machine, place.row.id)?.filter(|own| own.gone.is_none()))
}

/// Has a mochi follow what another does, which keeps it.
pub fn gather(tx: &mut Tx, into: MochiId, from: MochiId) -> Result<()> {
    kept(tx, from)?.into_iter().try_for_each(|place| join(tx, into, place))
}

fn join(tx: &mut Tx, into: MochiId, place: Place) -> Result<()> {
    let place = match own(tx, into, &place)? {
        Some(own) => own.with(place),
        None => place,
    };
    put(tx, into, &place)
}

/// A mochi made of several is taken apart: what it followed that none of them did goes to one of them, and all of them
/// have the last word on theirs.
pub fn give_back(tx: &mut Tx, merged: MochiId, into: MochiId, parts: &[MochiId]) -> Result<()> {
    for place in kept(tx, merged)? {
        let mut is_known = false;
        for part in parts {
            let Some(Place { origin, since, revision, .. }) = own(tx, *part, &place)? else { continue };
            is_known |= origin >= place.origin;
            if place.revision > revision {
                put(tx, *part, &Place { origin, since, ..place.clone() })?;
            }
        }
        if !is_known {
            join(tx, into, place)?;
        }
    }
    Ok(())
}
