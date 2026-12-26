//! Going to the other machines of the group, and what one learns there: the list as that machine has it, what waits for
//! it, and whether it answers at all.

use super::{
    SEEN, ask, keep, links, merge, required, roster,
    roster::{Member, Roster},
    speak,
};
use crate::{
    App, builds,
    contacts::{self, machines, mirror},
    error::{Error, Result, log, refuse},
    mochis::afar,
    moves,
    store::{Db, Tx},
    talk::mail,
    team::far,
    timers::{self, Timer},
};
use api::{Time, group::Presence};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::Duration,
};

/// How often it is written down that a machine is there.
const NOTED: Duration = Duration::from_secs(60);
/// How long to wait for a machine that did not answer, at first and at most.
const AGAIN: Duration = Duration::from_secs(15);
const AT_MOST: Duration = Duration::from_secs(5 * 60);

/// What is known of a machine while the core runs.
#[derive(Default)]
pub struct Peer {
    /// Where it answered last.
    pub address: Option<String>,
    /// How far its clock is ahead of ours, in milliseconds.
    pub ahead: i64,
    /// The list it has, as far as is known.
    has: Option<Roster>,
    /// How many times in a row it was asked, without a word from it since.
    pub missed: u32,
    /// Whether the last time it did not answer.
    away: bool,
    /// What it was told of the mochis here.
    pub mochis: afar::Told,
    /// Whether it was told that this machine lends itself to [builds].
    pub builds: Option<bool>,
    /// The last answer came through an app of the owner: no address leads there.
    pub carried: bool,
    noted: Option<Time>,
    /// One visit at a time.
    turn: Arc<tokio::sync::Mutex<()>>,
}

/// Something waits for a machine: it is visited now, even if it did not answer before.
pub fn call(tx: &mut Tx, id: &str) -> Result<()> {
    timers::set(tx, &Timer::Visit(id.into()), tx.now)
}

/// Something waits for a machine that more may go with. One that is away hears it once it is back.
pub fn soon(tx: &mut Tx, id: &str, after: Duration) -> Result<()> {
    if is_away(tx.app, id) {
        return Ok(());
    }
    timers::set_first(tx, &Timer::Visit(id.into()), tx.now + after)
}

/// Tells a machine all that waits for it. Until it answers, this is tried again, less and less often.
pub fn visit(tx: &mut Tx, id: String) -> Result<()> {
    let Ok(member) = links::machine(tx, &id) else { return Ok(()) };
    let missed = {
        let mut peers = tx.app.group.peers.lock();
        let peer = peers.entry(id.clone()).or_default();
        peer.missed += 1;
        peer.missed
    };
    // It stands for a visit that the end of the core cuts short.
    timers::set(tx, &Timer::Visit(id.clone()), tx.now + AT_MOST.min(AGAIN * (1 << (missed - 1).min(8))))?;
    tx.then(move |app| {
        host::task::spawn(async move {
            let turn = app.group.peers.lock().entry(id.clone()).or_default().turn.clone();
            let _turn = turn.lock().await;
            match tell(app, &member).await {
                Ok(()) => return,
                // It is off, or out of reach: that is no news.
                Err(Error::Unavailable(_)) => {}
                Err(error) => log!("group: {}: {error:?}", member.card.name),
            }
            app.group.peers.lock().entry(id.clone()).or_default().away = true;
            if let Err(error) = app.write(|tx| mail::unreachable(tx, &id)) {
                log!("group: {error:?}");
            }
        });
    });
    Ok(())
}

/// Whether a machine has the list as it is.
fn agrees(db: &Db, app: &App, id: &str) -> Result<bool> {
    let mine = roster(db)?;
    Ok(app.group.peers.lock().get(id).is_some_and(|peer| peer.has.is_some() && peer.has == mine))
}

/// Whether a machine did not answer the last time.
pub fn is_away(app: &App, id: &str) -> bool {
    app.group.peers.lock().get(id).is_some_and(|peer| peer.away)
}

/// Whether a machine answered since this core started.
pub fn has_answered(app: &App, id: &str) -> bool {
    app.group.peers.lock().get(id).is_some_and(|peer| peer.address.is_some())
}

async fn tell(app: &'static App, member: &Member) -> Result<()> {
    let id = &member.card.core_id;
    if member.is_linked() {
        // Letters are all that waits for it.
        let asked = mail::hand_over(app, member).await?;
        return app.write(|tx| match mail::again(tx, id, &asked)? {
            Some(again) => timers::set(tx, &Timer::Visit(id.clone()), again),
            None => timers::unset(tx, &Timer::Visit(id.clone())),
        });
    }
    if !app.read(|view| agrees(view, app, id))? {
        let mine = app.read(|view| required(view))?;
        let told = ask::ask::<ask::Sync>(app, member, &mine).await?;
        if let Some(theirs) = told.roster {
            theirs.check()?;
            // What it answered counts if it still is one of us.
            app.write(|tx| if super::member(tx, id).is_ok() { absorb(tx, id, &theirs).map(drop) } else { Ok(()) })?;
        }
    }
    let moved = moves::confirm(app, member).await;
    mirror::tell(app, member).await?;
    let mut asked = mail::hand_over(app, member).await?;
    asked.extend(contacts::hand_over(app, member).await?);
    far::news::hand_over(app, member).await?;
    afar::hand_over(app, member).await?;
    builds::hand_over(app, member).await?;
    moved?;
    machines::hand_over(app, member).await?;
    app.write(|tx| match again(tx, id, &asked)? {
        // The list changed meanwhile: the timer is set for that already.
        _ if !agrees(tx, app, id)? => Ok(()),
        Some(again) => timers::set(tx, &Timer::Visit(id.clone()), again),
        None => timers::unset(tx, &Timer::Visit(id.clone())),
    })
}

/// When a machine is to be visited again, if something still waits for it after the letters that were `asked` about.
fn again(tx: &Tx, id: &str, asked: &HashSet<String>) -> Result<Option<Time>> {
    if moves::waits(tx, id)? || mirror::waits(tx, id)? || afar::waits(tx, id)? || builds::waits(tx, id)? {
        return Ok(Some(tx.now));
    }
    let news = far::news::again(tx, tx.now, id)?;
    let contacts = [contacts::again(tx, id, asked)?, machines::again(tx, tx.app, id)?];
    Ok([mail::again(tx, id, asked)?, news, moves::again(tx, id)?].into_iter().chain(contacts).flatten().min())
}

/// Adds what another machine knows. Gives the list as it is then, or none if it takes this machine out.
pub fn absorb(tx: &mut Tx, from: &str, theirs: &Roster) -> Result<Option<Roster>> {
    let Some(mine) = roster(tx)? else { return Ok(None) };
    if theirs.id != mine.id {
        refuse!("This machine belongs to another group.");
    }
    let mut merged = merge::merge(&mine, theirs);
    if merged.member(&tx.app.keys.id).is_none() {
        log!("group: this machine was removed from the group {}", mine.name);
        keep(tx, None)?;
        return Ok(None);
    }
    speak(tx, &mut merged)?;
    merged.check()?;
    if merged != mine {
        keep(tx, Some(&merged))?;
    }
    if merged == *theirs {
        let (from, has) = (from.to_string(), Some(merged.clone()));
        // It is there, so what else waits for it goes now.
        match again(tx, &from, &HashSet::new())? {
            Some(_) => timers::set(tx, &Timer::Visit(from.clone()), tx.now)?,
            None => timers::unset(tx, &Timer::Visit(from.clone()))?,
        }
        tx.then(move |app| {
            let mut peers = app.group.peers.lock();
            let peer = peers.entry(from).or_default();
            (peer.has, peer.missed) = (has, 0);
        });
    }
    Ok(Some(merged))
}

/// A machine said something, so it is there: what waits for it goes now.
pub fn heard(app: &'static App, id: &str) -> Result<()> {
    let now = Time::now();
    let (was_away, is_news) = {
        let mut peers = app.group.peers.lock();
        let peer = peers.entry(id.into()).or_default();
        let is_news = peer.noted.is_none_or(|noted| now - noted >= NOTED);
        if is_news {
            peer.noted = Some(now);
        }
        peer.missed = 0;
        (std::mem::take(&mut peer.away), is_news)
    };
    if !was_away && !is_news {
        return Ok(());
    }
    app.write(|tx| {
        if is_news {
            let mut seen: BTreeMap<String, Time> = tx.document(SEEN)?;
            seen.insert(id.into(), now);
            tx.put_document(SEEN, &seen)?;
            tx.emit(&Presence {});
        }
        let sooner = "UPDATE timers SET at = ?2 WHERE what = ?1 AND at > ?2";
        if was_away && tx.execute(sooner, (serde_json::to_string(&Timer::Visit(id.into()))?, now))? > 0 {
            tx.then(|app| app.timers.notify_one());
        }
        Ok(())
    })
}
