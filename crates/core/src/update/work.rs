//! What takes a while: a look at the channel, and bringing what it offers.

use super::{
    Event, Note, Place, State,
    release::{self, Release},
    say,
};
use crate::{
    App,
    error::{Error, Result, log},
    providers::updates,
    server::Ending,
    store::Tx,
    turns,
};
use api::{Time, update::Channel};
use std::{pin::pin, time::Duration};
use tokio::time::timeout;

/// For how long what was found is what there is.
const FRESH: Duration = Duration::from_secs(60);
/// How long an install waits to know better.
const PATIENCE: Duration = Duration::from_secs(10);

pub async fn check(app: &'static App, channel: Channel) {
    say(
        app,
        match newest(app, channel).await {
            Ok(found) => Event::Found(found.map(Box::new)),
            Err(error) => Event::Unknown(format!("Boite could not learn which release is its last: {error:#}.")),
        },
    );
}

/// What a channel offers to this Boite.
async fn newest(app: &App, channel: Channel) -> anyhow::Result<Option<Release>> {
    match &app.update.place {
        Place::Phone(phone) => phone.newest().await,
        _ => release::newest(channel).await,
    }
}

/// What to bring once the owner asked for `offered`. A channel moves on, and a Boite that finds the next one right after
/// it began again stops twice.
async fn last(app: &'static App, offered: Release) -> Release {
    let is_fresh = |checked: Time| Time::now() - checked < super::debug_time("BOITE_UPDATE_FRESH", FRESH);
    if app.update.checked_at.lock().is_some_and(is_fresh) {
        return offered;
    }
    let channel = app.update.chosen.lock().channel;
    let found = timeout(PATIENCE, newest(app, channel)).await.map_err(Into::into).flatten();
    let found = found.unwrap_or_else(|error| {
        log!("whether there is a newer Boite: {error:#}");
        None
    });
    // The app of a phone may be set to another channel by now, and the owner agreed to nothing of that one.
    let is_other = matches!(&app.update.place, Place::Phone(phone) if phone.channel() != channel);
    let release = offered.clone().or_newer(found.filter(|_| !is_other));
    if release != offered {
        say(app, Event::Newer(release.clone().into()));
    }
    release
}

/// Brings a release, or a newer one, then waits until it can take over.
pub async fn bring_in(app: &'static App, offered: Release) {
    let brought = async {
        let release = last(app, offered).await;
        match &app.update.place {
            Place::Folder(folder) => {
                let about =
                    folder.bring(&release, |received, total| say(app, Event::Received(received, total))).await?;
                say(app, Event::Ready);
                // The host outlives the core with all it runs, unless the next one speaks to another kind.
                rest(app, about.host.is_none_or(|host| host == host::PROTOCOL), |tx| {
                    Note::new(release.clone(), folder.clone()).write(&app.dir)?;
                    end(tx, Ending::Update)
                })
                .await
            }
            Place::Phone(phone) => {
                let errand = phone.bring(&release.version, &app.dir).await?;
                say(app, Event::Ready);
                rest(app, true, |tx| {
                    errand.admit()?;
                    end(tx, Ending::Core)
                })
                .await
            }
            Place::Image | Place::Elsewhere => Ok(()),
        }
    };
    if let Err(error) = brought.await {
        let why = match error {
            Error::Internal(error) => format!("Boite could not be updated: {error:#}. Try again."),
            other => other.problem().message,
        };
        say(app, Event::Broke(why));
    }
}

fn end(tx: &mut Tx, how: Ending) -> Result<()> {
    tx.then(move |app| app.ending.send_modify(|ending| *ending = Some(how)));
    Ok(())
}

/// Waits until nothing would be cut off, and lets the next one take over in the same breath. The agents may stay when
/// it can talk to them.
async fn rest(app: &'static App, stays: bool, leave: impl Fn(&mut Tx) -> Result<()>) -> Result<()> {
    loop {
        // Before looking, so that what ends right after is heard.
        let mut ended = pin!(app.providers.ended.notified());
        ended.as_mut().enable();
        let is_quiet = updates::are_done(app) && (stays || app.terminals.are_closed());
        let is_over = app.write(|tx| {
            // Whoever called it off did so in a change before this one.
            let is_over =
                is_quiet && matches!(*app.update.state.borrow(), State::Waiting(_)) && (stays || turns::is_quiet(tx)?);
            if is_over {
                leave(tx)?;
                super::step(tx, Event::Quiet)?;
            }
            Ok(is_over)
        })?;
        if is_over {
            return Ok(());
        }
        ended.await;
    }
}
