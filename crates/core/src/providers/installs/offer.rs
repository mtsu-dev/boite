//! Which release installing an agent brings: the one its file names, or a later one that its publisher does.

use super::{
    super::{Provider, file::Install, file::is_plain, newest, provider::is_on_host, tell},
    Shelf, is_at_work,
};
use crate::{App, error::log, web};
use anyhow::{Context, Result, ensure};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::task::JoinSet;

/// How old what a publisher said may be before an installation asks again.
pub const FRESH: Duration = Duration::from_secs(60);
/// The same for a list that a client reads.
pub const LISTED: Duration = Duration::from_secs(60 * 60);

/// How much a publisher may say of a release.
const LARGEST: usize = 1 << 20;

/// The last release each publisher named, by the id of the agent.
pub type Offers = Mutex<HashMap<String, Offer>>;

pub struct Offer {
    /// What the file said when it was read: another file is another publisher.
    pinned: Install,
    named: Install,
    at: Instant,
}

/// What installing brings, as far as is known now. `None` for an agent Boite has no release of.
pub fn offer(app: &App, provider: &Provider) -> Option<Install> {
    let pinned = provider.profile.install.as_ref()?;
    let offers = app.providers.offers.lock();
    let named = offers.get(&provider.id).filter(|offer| offer.pinned == *pinned).map(|offer| &offer.named);
    Some(named.filter(|named| !newest::is_newer(&named.version, &pinned.version)).unwrap_or(pinned).clone())
}

/// The same, once a publisher that said nothing for `age` was asked. One that does not answer changes nothing.
pub async fn fresh(app: &'static App, provider: &Provider, age: Duration) -> Option<Install> {
    let pinned = provider.profile.install.clone()?;
    if is_stale(app, provider, age) {
        let _alone = app.providers.publishers.lock(provider.id.clone()).await;
        if is_stale(app, provider, age) {
            match named(&pinned).await {
                Ok(named) => {
                    // What came of a release that nobody names any more is of no use.
                    if !is_at_work(app, &provider.id) {
                        Shelf::new(&app.dir, &provider.id).clear_downloads(Some(&named.version));
                    }
                    let offer = Offer { pinned, named, at: Instant::now() };
                    app.providers.offers.lock().insert(provider.id.clone(), offer);
                }
                Err(error) => {
                    let kept = offer(app, provider).map_or(pinned.version, |offer| offer.version);
                    log!("{}: the newest release could not be read ({error:#}); keeping {kept}", provider.id);
                }
            }
        }
    }
    offer(app, provider)
}

/// Asks the publishers that said nothing for a while, behind the answer that a client gets. It hears of what is new.
pub fn refresh(app: &'static App) {
    if !is_on_host() {
        return;
    }
    let stale: Vec<_> = app.providers.all().into_iter().filter(|provider| is_stale(app, provider, LISTED)).collect();
    if stale.is_empty() {
        return;
    }
    host::task::spawn(async move {
        let asked = stale.into_iter().map(|provider| async move { fresh(app, &provider, LISTED).await });
        asked.collect::<JoinSet<_>>().join_all().await;
        if let Err(error) = app.write(tell) {
            log!("the newest releases: {error:?}");
        }
    });
}

/// Whether an agent follows a publisher that was not asked for `age`.
pub fn is_stale(app: &App, provider: &Provider, age: Duration) -> bool {
    let Some(pinned) = provider.profile.install.as_ref().filter(|pinned| pinned.latest.is_some()) else { return false };
    let offers = app.providers.offers.lock();
    !offers.get(&provider.id).is_some_and(|offer| offer.pinned == *pinned && offer.at.elapsed() < age)
}

/// Whether installing would bring nothing new. A release that follows its publisher never goes back.
pub fn is_current(used: &str, offer: &Install) -> bool {
    used == offer.version || offer.latest.is_some() && newest::is_newer(&offer.version, used)
}

/// The last release of its publisher.
async fn named(pinned: &Install) -> Result<Install> {
    let Some(latest) = &pinned.latest else { return Ok(pinned.clone()) };
    let version = text(&latest.version_url).await?;
    let version = version.trim();
    ensure!(is_plain(version), "{} named no plain version: {version:.80?}", latest.version_url);
    let address = latest.manifest.replace("{version}", version);
    newest::published(pinned, version, &text(&address).await?).with_context(|| address)
}

/// The text at an address of a publisher.
async fn text(address: &str) -> Result<String> {
    let answer = web::read(address).await?;
    ensure!(answer.status().is_success(), "{address} answered {}", answer.status());
    ensure!(answer.body().len() <= LARGEST, "{address} is more than {LARGEST} bytes, larger than a release manifest");
    Ok(String::from_utf8(answer.into_body().into())?)
}
