//! What happens when GitHub does not answer a watch: it waits longer after each failure. When it is the pace that
//! GitHub minds, every watch waits, until one of them is answered.

use super::{github::Silence, told::Told};
use crate::{
    App,
    error::Result,
    store::Tx,
    timers::{self, Timer},
};
use api::{
    Time,
    pulls::{PauseReason, Paused},
    threads::Thread,
};
use std::{
    sync::atomic::{AtomicI64, AtomicU32, Ordering::Relaxed},
    time::Duration,
};

/// Between two readings, and at most when GitHub gives no answer.
pub const PACE: Duration = Duration::from_secs(60);
const SLOWEST: Duration = Duration::from_secs(15 * 60);
const WATCHING: &str = "WHERE watching > 0";

/// The last time GitHub minded the pace, and how many times it did since it last answered.
#[derive(Default)]
pub struct Limit {
    refused_at: AtomicI64,
    times: AtomicU32,
}

pub fn pause(tx: &mut Tx, url: &str, told: &mut Told, silence: &Silence) -> Result<Paused> {
    let later = |times: u32| SLOWEST.min(PACE * 2u32.pow(times.min(8)));
    let Silence { reason, message } = silence.clone();
    if reason != PauseReason::RateLimit {
        told.failures += 1;
        let until = tx.now + later(told.failures);
        timers::set(tx, &Timer::Pull(url.into()), until)?;
        return Ok(Paused { reason, until, message });
    }
    let limit = &tx.app.pulls.limit;
    // One refusal counts once, however many conversations hear of it.
    if limit.refused_at.swap(tx.now.0, Relaxed) != tx.now.0 {
        limit.times.fetch_add(1, Relaxed);
    }
    let paused = Paused { reason, until: tx.now + later(limit.times.load(Relaxed)), message };
    tx.execute("UPDATE timers SET at = max(at, ?1) WHERE what LIKE '{\"Pull\":%'", [paused.until])?;
    show(tx, |known| (known.as_ref() != Some(&paused)).then(|| Some(paused.clone())))?;
    Ok(paused)
}

/// GitHub answers a question that was asked at `at`: if it minded the pace before, it does not any more.
pub fn answered(app: &'static App, at: Time) -> Result<()> {
    let limit = &app.pulls.limit;
    let refused = limit.refused_at.load(Relaxed);
    if refused == 0 || at.0 <= refused {
        return Ok(());
    }
    app.write(|tx| {
        limit.refused_at.store(0, Relaxed);
        limit.times.store(0, Relaxed);
        let is_limited =
            |paused: &Option<Paused>| paused.as_ref().is_some_and(|it| it.reason == PauseReason::RateLimit);
        let urls = show(tx, |known| is_limited(known).then_some(None))?;
        let now = tx.now;
        urls.into_iter().try_for_each(|url| timers::hasten(tx, &Timer::Pull(url), now))
    })
}

/// Says of all watches why they wait, where that changes. Which these were.
fn show(tx: &mut Tx, change: impl Fn(&Option<Paused>) -> Option<Option<Paused>>) -> Result<Vec<String>> {
    let mut changed = vec![];
    for thread in tx.rows::<Thread>(WATCHING, [])? {
        let watches = thread.pull_request_watches.iter();
        let new: Vec<_> = watches.filter_map(|watch| Some((watch.url.clone(), change(&watch.paused)?))).collect();
        if new.is_empty() {
            continue;
        }
        tx.edit(thread.id, |thread: &mut Thread| {
            for watch in &mut thread.pull_request_watches {
                if let Some((_, paused)) = new.iter().find(|(url, _)| *url == watch.url) {
                    watch.paused.clone_from(paused);
                }
            }
        })?;
        changed.extend(new.into_iter().map(|(url, _)| url));
    }
    Ok(changed)
}
