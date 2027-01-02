//! What has to happen at some moment, whether the core runs then or not.
//!
//! A timer is a row, set in the change that makes it needed. One that came due while the core was away fires as it
//! starts, before anybody connects.

use crate::{
    App, announcements, attachments, brain, contacts, council,
    error::{Error, Result, log},
    goals, group, incidents, letters, limits, mochis, moves,
    providers::updates,
    pulls, secrets, snooze,
    store::{Db, Tx},
    team, threads, transcripts, turns, update, worktrees,
};
use api::{AccountId, CouncilId, MailboxId, MochiId, RemoteId, RequestId, RoutineId, ThreadId, Time, TurnId};
use serde::{Deserialize, Serialize};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    time::Duration,
};
use tokio::time::{sleep, timeout};

/// The longest sleep: a machine that slept too does not count that time.
const LOOK: Duration = Duration::from_secs(60);

#[derive(Debug, Serialize, Deserialize)]
pub enum Timer {
    /// A mailbox that triggers read may have new mail.
    Mail(MailboxId),
    /// Some requests are too old for a client to repeat.
    Requests,
    /// Some conversation may have been done, or deleted, for long enough.
    Tidy,
    /// A conversation goes on after a failure.
    Retry(ThreadId),
    /// A conversation is compacted, if it is still full and at rest.
    Compact(ThreadId),
    /// A provider is about to forget a conversation that waits for its agents.
    Warm(ThreadId),
    /// A conversation is no longer put aside.
    Snooze(ThreadId),
    /// An agent asked to go on.
    Wake(ThreadId),
    /// A goal or a loop may go on.
    Activity(ThreadId),
    /// Some worktree may have nobody left.
    Cleanup,
    /// Some folder for passing work may be old enough to go.
    Scratch,
    /// Letters have waited long enough for others to be read with them.
    Letters(ThreadId),
    /// Some letters were done with long ago.
    OldLetters,
    /// Nobody read a letter in time.
    Stale(String),
    /// A turn of a subagent is over, and its parent does not know how it went yet.
    Result(TurnId),
    /// What an agent left running ended, and may not have woken it.
    Woken(ThreadId),
    /// A subagent still waits for the permission it asked for.
    Permission(RequestId),
    /// The time of a round of a council is up.
    Round(CouncilId),
    /// Some files were sent long ago, and maybe for nothing.
    Files,
    /// A pull request that somebody watches is read again.
    Pull(String),
    /// A pull request that fixes incidents may be merged.
    Fix(String),
    /// All that a conversation linked is merged or closed: its agent says whether it is done.
    Settled(ThreadId),
    /// An agent may have a new release.
    Updates,
    /// Somebody wants to hear of a plan that is nearly used up.
    Limits,
    /// Some conversation waits for the plan of an account, or else of the gateway, which may be back before its time.
    Plans(Option<AccountId>),
    /// A card for a key waited too long, or a key was lent for long enough.
    Secrets,
    /// A mochi may be told what waits for it.
    Facts(MochiId),
    /// A routine of a mochi is due.
    Routine(RoutineId),
    /// The time of a pass of a mochi is up.
    Pass(ThreadId),
    /// A model that refused the passes over a memory may be back.
    Refused(AccountId),
    /// The turn of a conversation on the desk of a mochi may produce nothing any more.
    Silence(ThreadId),
    /// The memories of the mochis are put in order.
    Night,
    /// An outside agent is told that something waits for it at a mochi.
    Notice(RemoteId),
    /// The team of Boite may have something new to say.
    Announcements,
    /// Boite may have a new release.
    Release,
    /// Something waits for another machine.
    Visit(String),
    /// The folder of instructions is pulled.
    Brain,
    /// Some conversation may be old enough to be packed.
    Pack,
    /// A machine that was sending a conversation says nothing more.
    Arrival(String),
    /// An invitation for a contact is too old.
    Invitations,
    /// A contact of several machines did not hear a request in time.
    Asks,
    /// The mochi of the contacts may hear again of who asks for it in a chat.
    Chats,
    /// A machine of the group did not hear in time of what an agent asked a contact through it.
    Relays,
}

impl Timer {
    fn fire(self, tx: &mut Tx) -> Result<()> {
        match self {
            Self::Mail(mailbox) => mochis::mail::due(tx, mailbox),
            Self::Requests => turns::forget_requests(tx),
            Self::Tidy => threads::due(tx),
            Self::Retry(thread) => turns::due(tx, thread),
            Self::Compact(thread) => turns::compact_if_full(tx, thread),
            Self::Warm(thread) => turns::ping(tx, thread),
            Self::Snooze(thread) => snooze::due(tx, thread),
            Self::Wake(thread) => turns::wake(tx, thread),
            Self::Activity(thread) => goals::due(tx, thread),
            Self::Letters(thread) => turns::read_letters(tx, thread),
            Self::OldLetters => letters::tidy(tx),
            Self::Stale(letter) => letters::expire(tx, &letter),
            Self::Result(turn) => team::settle(tx, turn),
            Self::Woken(thread) => turns::not_woken(tx, thread),
            Self::Permission(id) => team::permission_waits(tx, id),
            Self::Round(id) => council::due(tx, id),
            Self::Cleanup => worktrees::due(tx),
            Self::Scratch => worktrees::scratch_due(tx),
            Self::Files => attachments::review(tx),
            Self::Pull(url) => pulls::due(tx, url),
            Self::Fix(url) => incidents::due(tx, url),
            Self::Settled(thread) => pulls::settled(tx, thread),
            Self::Updates => updates::due(tx),
            Self::Limits => limits::due(tx),
            Self::Plans(payer) => turns::look_again(tx, payer),
            Self::Secrets => secrets::review(tx),
            Self::Facts(mochi) => mochis::consider(tx, mochi),
            Self::Routine(routine) => mochis::due(tx, routine),
            Self::Pass(thread) => mochis::late(tx, thread),
            Self::Refused(account) => mochis::model_due(tx, account),
            Self::Silence(thread) => mochis::silence(tx, thread),
            Self::Night => mochis::night(tx),
            Self::Notice(remote) => mochis::remote::due(tx, remote),
            Self::Announcements => announcements::due(tx),
            Self::Release => update::due(tx),
            Self::Visit(machine) => group::visit(tx, machine),
            Self::Brain => brain::due(tx),
            Self::Pack => transcripts::due(tx),
            Self::Arrival(id) => {
                moves::expire(tx, id);
                Ok(())
            }
            Self::Invitations => contacts::due(tx),
            Self::Asks => contacts::late(tx),
            Self::Chats => contacts::catch_up(tx),
            Self::Relays => contacts::machines::late(tx),
        }
    }
}

/// Setting a timer again moves it.
pub fn set(tx: &mut Tx, timer: &Timer, at: Time) -> Result<()> {
    let sql = "INSERT INTO timers (what, at) VALUES (?1, ?2) ON CONFLICT (what) DO UPDATE SET at = ?2";
    tx.execute(sql, (serde_json::to_string(timer)?, at))?;
    tx.then(|app| app.timers.notify_one());
    Ok(())
}

pub fn is_set(db: &Db, timer: &Timer) -> Result<bool> {
    Ok(db.one::<i64>("SELECT 1 FROM timers WHERE what = ?1", [serde_json::to_string(timer)?])?.is_some())
}

/// Has one fire no later than this.
pub fn hasten(tx: &mut Tx, timer: &Timer, at: Time) -> Result<()> {
    let sql = "INSERT INTO timers (what, at) VALUES (?1, ?2) ON CONFLICT (what) DO UPDATE SET at = min(at, ?2)";
    tx.execute(sql, (serde_json::to_string(timer)?, at))?;
    tx.then(|app| app.timers.notify_one());
    Ok(())
}

/// Sets one that is not set.
pub fn set_first(tx: &mut Tx, timer: &Timer, at: Time) -> Result<()> {
    if is_set(tx, timer)? { Ok(()) } else { set(tx, timer, at) }
}

/// What a timer was for is done.
pub fn unset(tx: &mut Tx, timer: &Timer) -> Result<()> {
    tx.execute("DELETE FROM timers WHERE what = ?1", [serde_json::to_string(timer)?]).map(drop)
}

pub fn start(app: &'static App) -> Result<()> {
    fire(app)?;
    host::task::spawn(async move {
        loop {
            let waited = wait(app).await;
            // Whatever comes due from here on is for the next core.
            if app.ending.borrow().is_some() {
                return;
            }
            if let Err(error) = waited.and_then(|()| fire(app)) {
                log!("timers: {error:?}");
                sleep(LOOK).await;
            }
        }
    });
    Ok(())
}

/// Until the next one is due, or another is set.
async fn wait(app: &'static App) -> Result<()> {
    match app.read(|view| view.one::<Time>("SELECT at FROM timers ORDER BY at LIMIT 1", []))? {
        Some(at) => drop(timeout(at.from_now().min(LOOK), app.timers.notified()).await),
        None => app.timers.notified().await,
    }
    Ok(())
}

fn fire(app: &'static App) -> Result<()> {
    let due = app.read(|view| {
        view.all("SELECT what FROM timers WHERE at <= ?1 ORDER BY at", [Time::now()], |row| row.get::<_, String>(0))
    })?;
    for what in due {
        let forget = |tx: &mut Tx| tx.execute("DELETE FROM timers WHERE what = ?1", [&what]);
        let fired = catch_unwind(AssertUnwindSafe(|| {
            app.write(|tx| {
                forget(tx)?;
                serde_json::from_str::<Timer>(&what)?.fire(tx)
            })
        }));
        if let Err(error) = fired.unwrap_or_else(|_| Err(Error::Internal(anyhow::anyhow!("a bug stopped it")))) {
            log!("timer {what}: {error:?}");
            app.write(forget)?;
        }
    }
    Ok(())
}
