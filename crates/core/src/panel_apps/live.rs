//! Keeps what the apps show of their sources true, whether somebody looks or not, and says when a pinned one comes and
//! goes with its conversation.

use super::{Change, all, is_there, part, set_part, sources, tell};
use crate::{
    App,
    error::{Result, log},
    settings::settings,
};
use api::{
    PanelAppId, PanelSourceId,
    panel_apps::{Source, SourceSpec, Summary},
};
use parking_lot::Mutex;
use std::{collections::HashMap, pin::pin, time::Duration};
use tokio::{
    sync::Notify,
    time::{Instant, sleep_until},
};

/// How often each kind is read. A file has nobody to say that it changed.
const FILE: Duration = Duration::from_secs(5);
const OTHER: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Live {
    rung: Notify,
    /// The apps there are, and whether each was there for others when last looked at.
    known: Mutex<HashMap<PanelAppId, bool>>,
}

impl Live {
    /// Something of them changed.
    pub fn ring(&self) {
        self.rung.notify_waiters();
    }

    /// A conversation or a project changed. Nobody looks when there is no app.
    pub fn stir(&self) {
        if !self.known.lock().is_empty() {
            self.ring();
        }
    }
}

pub fn start(app: &'static App) {
    tokio::spawn(async move {
        // When each allowed source is read next.
        let mut due = HashMap::new();
        loop {
            // Before looking, so that a change right after is heard.
            let mut rung = pin!(app.panel_apps.rung.notified());
            rung.as_mut().enable();
            if let Err(error) = look(app, &mut due) {
                log!("the panel apps: {}", error.problem().message);
                // What was due still is, and would be looked at again at once.
                due.values_mut().for_each(|next| *next = Instant::now() + OTHER);
            }
            match due.values().min().copied() {
                Some(next) => tokio::select! {
                    () = rung => {}
                    () = sleep_until(next) => {}
                },
                None => rung.await,
            }
        }
    });
}

/// Reads what is due, each on its own, and gives the rest its time.
fn look(app: &'static App, due: &mut HashMap<PanelSourceId, Instant>) -> Result<()> {
    let db = app.store.reader()?;
    let is_on = settings(&db)?.panel_apps;
    let (apps, now) = (if is_on { all(&db)? } else { vec![] }, Instant::now());
    let mut wanted = HashMap::new();
    for one in &apps {
        let is_there = is_there(&db, one)?;
        let before = app.panel_apps.known.lock().insert(one.id, is_there);
        if before.is_some_and(|before| before != is_there) {
            app.write(|tx| {
                tell(tx, one, if is_there { Change::Update } else { Change::Remove });
                Ok(())
            })?;
        }
        if !is_there {
            continue;
        }
        for source in part::<Vec<Source>>(&db, "sources", one.id)?.into_iter().filter(|source| source.approved) {
            let is_thread = source.spec == SourceSpec::Thread;
            let next = due.get(&source.id).copied().filter(|next| *next > now && !is_thread);
            let pace = if matches!(source.spec, SourceSpec::File { .. }) { FILE } else { OTHER };
            wanted.insert(source.id, next.unwrap_or(now + pace));
            if next.is_none() {
                tokio::spawn(refresh(app, one.clone(), source));
            }
        }
    }
    app.panel_apps.known.lock().retain(|id, _| apps.iter().any(|one| one.id == *id));
    *due = wanted;
    Ok(())
}

async fn refresh(app: &'static App, one: Summary, source: Source) {
    let read = sources::read(app, one.thread_id, &source.spec).await;
    let done = app.write(|tx| {
        if !settings(tx)?.panel_apps || !is_there(tx, &one)? {
            return Ok(());
        }
        let mut all: Vec<Source> = part(tx, "sources", one.id)?;
        let Some(kept) = all.iter_mut().find(|kept| kept.id == source.id && kept.approved) else { return Ok(()) };
        let next = Source { error: read.is_none().then(|| "unavailable".into()), value: read, ..source };
        if *kept == next {
            return Ok(());
        }
        *kept = next;
        set_part(tx, "sources", one.id, &all)?;
        tell(tx, &one, Change::Data);
        Ok(())
    });
    if let Err(error) = done {
        log!("a source of a panel app: {}", error.problem().message);
    }
}
