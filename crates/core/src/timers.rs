//! What has to happen at some moment, whether the core runs then or not.
//!
//! A timer is a row, set in the change that makes it needed. One that came due while the core was away fires as it
//! starts, before anybody connects.

use crate::{
    App,
    error::{Error, Result, log},
    store::Tx,
    threads, turns,
};
use api::Time;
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
    /// Some requests are too old for a client to repeat.
    Requests,
    /// A conversation has been done, or deleted, for long enough.
    Tidy,
}

impl Timer {
    fn fire(self, tx: &mut Tx) -> Result<()> {
        match self {
            Self::Requests => turns::forget_requests(tx),
            Self::Tidy => threads::tidy(tx),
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

pub fn start(app: &'static App) -> Result<()> {
    fire(app)?;
    tokio::spawn(async move {
        loop {
            if let Err(error) = wait(app).await.and_then(|()| fire(app)) {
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
