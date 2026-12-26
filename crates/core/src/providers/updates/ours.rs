//! Bringing the next release of an agent that Boite installed.

use super::{
    Doing, landed, note,
    run::{log_end, log_start, said},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    providers::{Provider, installs},
};
use api::installs::Phase;
use std::sync::Arc;

/// Has Boite bring the next release. Those at work keep the one they have.
pub fn bring(app: &'static App, provider: &Arc<Provider>) -> Result<()> {
    let id = provider.id.clone();
    app.providers.doing.lock().insert(id.clone(), Doing::Bringing);
    if let Err(error) = app.write(|tx| note(tx, &id, |known| known.failed = None)) {
        app.providers.doing.lock().remove(&id);
        return Err(error);
    }
    host::task::spawn(async move {
        log_start(app, &id);
        let done = brought(app, &id).await;
        app.providers.doing.lock().remove(&id);
        log_end(app, &id, done.as_ref().map(|()| "succeeded"));
        let told = match done {
            Ok(()) => landed(app, &id),
            Err(error) => {
                app.write(|tx| note(tx, &id, |known| known.failed = Some((Phase::Install, said(error)))).map(drop))
            }
        };
        if let Err(error) = told {
            log!("the update of {id}: {error:?}");
        }
        app.providers.ended.notify_waiters();
    });
    Ok(())
}

async fn brought(app: &'static App, id: &str) -> Result<()> {
    // One that its card started counts. It may be of an older release than there is now.
    if let Some(outcome) = installs::end(app, id).await {
        check_landed(outcome)?;
    }
    let provider = app.providers.get(id)?;
    let Some(install) = installs::fresh(app, &provider, installs::FRESH).await else {
        refuse!("{} has nothing for Boite to install on this platform", provider.name)
    };
    if provider.managed().is_some_and(|used| installs::is_current(&used.version, &install)) {
        return Ok(());
    }
    if !installs::is_at_work(app, id) {
        installs::begin(app, &provider, install)?;
    }
    installs::end(app, id).await.map_or(Ok(()), check_landed)
}

fn check_landed(outcome: installs::Outcome) -> Result<()> {
    match outcome {
        installs::Outcome::Installed => Ok(()),
        installs::Outcome::Cancelled => refuse!("the download was cancelled"),
        installs::Outcome::Failed(why) => Err(Error::Refused(why)),
    }
}
