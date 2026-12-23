//! What an update of an agent waits for, and who does not want it any more.

use super::{Asked, Doing, Known, known, note, route, tell};
use crate::{
    App,
    error::{Result, log},
    providers::find::{real, unwrapped},
    settings::settings,
    store::Tx,
    turns::{self, Update},
};
use api::{ThreadId, Time, installs::Route};
use std::{path::PathBuf, pin::pin, time::Duration};
use tokio::time::{Instant, sleep};

/// How long a turn stands still for others to stop.
const STILL: Duration = Duration::from_secs(15 * 60);
/// How long an update that nobody asked for waits for what agents left running.
const LEFT: Duration = Duration::from_secs(2 * 60 * 60);

/// Has an update that waits by itself go on now, for a person who asks for it.
pub fn is_hurried(app: &'static App, id: &str) -> Result<bool> {
    if !matches!(app.providers.doing.lock().get(id), Some(Doing::Waiting { .. })) {
        return Ok(false);
    }
    app.write(|tx| {
        let is_hurried = known(tx, id)?.asked.is_some_and(|asked| asked.automatic);
        if is_hurried {
            log!(Info, "{id}: asked by hand; the update goes on and resumes the agents it cuts after it");
            Waits::of(tx, id, false, false)?.show(tx, id)?;
            note(tx, id, |known| known.asked.iter_mut().for_each(|asked| asked.automatic = false))?;
            tx.then(|app| app.providers.ended.notify_waiters());
        }
        Ok(is_hurried)
    })
}

/// What an update of an agent waits for.
pub struct Waits {
    threads: Vec<ThreadId>,
    /// Whether turns stand still for it after their next call. One that waits for work left running has them go on.
    pauses: bool,
}

impl Waits {
    /// `pauses` is whether turns did stand still for it already.
    pub fn of(tx: &Tx, id: &str, for_left: bool, pauses: bool) -> Result<Self> {
        let left = if for_left { turns::left_running(tx, id)? } else { vec![] };
        let (pauses, moving) = (pauses || left.is_empty(), turns::moving(tx, id)?);
        Ok(Self { threads: [moving, left].concat(), pauses })
    }

    pub fn show(self, tx: &Tx, id: &str) -> Result<()> {
        let count = self.threads.len();
        let next = Doing::Waiting { threads: self.threads, pauses: self.pauses };
        let before = tx.app.providers.doing.lock().insert(id.into(), next);
        let known = match before {
            Some(Doing::Waiting { threads, .. }) => threads.len(),
            _ => 0,
        };
        if count > 0 && count != known {
            let what = "running turns to pause or end, background work to end";
            log!(Info, "Update of {id} waits for {count} threads: {what}");
        }
        Ok(())
    }
}

/// Waits until nothing of an agent runs, and holds it. `false` when nobody wants the update any more. Turns that stood
/// still for long enough go on first.
pub async fn until_free(app: &'static App, id: &str, mut held: bool) -> Result<bool> {
    let (mut still, mut pauses) = (None::<Instant>, false);
    let is_late = |still: Option<Instant>| still.is_some_and(|since| since.elapsed() >= STILL);
    loop {
        // Before looking, so that what ends right after is heard.
        let mut ended = pin!(app.providers.ended.notified());
        ended.as_mut().enable();
        let Some(asked) = wanted(app, id)? else { return Ok(false) };
        let waited = Time::now() - asked.since;
        let for_left = asked.automatic && waited < LEFT;
        let late = is_late(still);
        let (is_free, is_still) = app.write(|tx| {
            if late {
                turns::unpause(tx, id, Update::Late)?;
            }
            let mut waits = Waits::of(tx, id, for_left, pauses)?;
            pauses = waits.pauses;
            waits.pauses &= !late;
            let is_free = waits.threads.is_empty();
            if is_free {
                tx.app.providers.doing.lock().insert(id.into(), Doing::Held);
            } else {
                waits.show(tx, id)?;
                if held {
                    turns::begin_waiting(tx)?;
                }
            }
            Ok((is_free, !turns::paused(tx, id)?.is_empty()))
        })?;
        tell(app)?;
        if is_free {
            until_gone(app, id).await?;
            return Ok(true);
        }
        held = false;
        if is_still {
            still.get_or_insert_with(Instant::now);
        }
        let ends = still.filter(|_| !late).map(|since| since + STILL);
        let forced = for_left.then(|| Instant::now() + (LEFT - waited));
        tokio::select! {
            () = ended => {}
            () = sleep_until(ends) => {}
            () = sleep_until(forced) => {}
        }
    }
}

async fn sleep_until(when: Option<Instant>) {
    match when {
        Some(when) => sleep(when.saturating_duration_since(Instant::now())).await,
        None => std::future::pending().await,
    }
}

/// Waits until the processes of an agent that is held are gone. They have nothing to do.
async fn until_gone(app: &'static App, id: &str) -> Result<()> {
    loop {
        let mut ended = pin!(app.providers.ended.notified());
        ended.as_mut().enable();
        if app.write(|tx| turns::let_go(tx, "providerId", id))? == 0 {
            return Ok(());
        }
        ended.await;
    }
}

/// The update that waits, unless it is one that nobody asked for and nobody wants any more: updates are by hand now, or
/// not to this version, or its agent is another copy by now.
fn wanted(app: &'static App, id: &str) -> Result<Option<Asked>> {
    let (known, settings) = app.read(|view| Ok((known(view, id)?, settings(view)?)))?;
    let is_skipped = known.skipped.is_some() && known.skipped == known.latest;
    let is_wanted = settings.auto_update_harnesses && !is_skipped && is_same_program(app, id, &known);
    Ok(known.asked.filter(|asked| !asked.automatic || is_wanted))
}

pub fn is_same_program(app: &App, id: &str, known: &Known) -> bool {
    let Ok(provider) = app.providers.get(id) else { return false };
    let program = provider.installed().ok().map(|program| real(&unwrapped(program.shown())));
    let was = known.asked.as_ref().map(|asked| PathBuf::from(&asked.program));
    route(&provider) == Some(Route::Own) && program == was
}
