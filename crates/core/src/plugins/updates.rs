//! Newer releases of the recommended plugins, found without a release of Boite.
//!
//! The reviewed list names a repository for each, whose manifest holds the latest release. It is offered when it asks
//! for nothing that was not reviewed and is newer than both the list and what is installed; a click then installs it.
//! Only installed plugins are looked up by themselves, so a core without any sends nothing.

use super::{
    brings, disk,
    manifest::{Checked, FILE},
    recommended::{self, Entry},
    shown, source,
};
use crate::{
    App,
    error::{Result, log},
    policy,
    providers::newest::compare,
};
use api::{
    Time,
    plugins::{Available, Manifest, Updates},
    policy::Rule,
};
use std::{cmp::Ordering, collections::HashMap, time::Duration};
use tokio::time::sleep;

const FIRST: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// After a failure, and then twice as long each time.
const AGAIN: Duration = Duration::from_secs(15 * 60);
/// Somebody who asks again this soon hears what was found a moment ago.
const RECENT: Duration = Duration::from_secs(10);

/// What came of the last look at the source of one plugin.
#[derive(Clone, Default)]
pub struct Looked {
    is_checking: bool,
    at: Option<Time>,
    next: Option<Time>,
    offered: Option<(Manifest, String)>,
    ignored: Option<String>,
    error: Option<String>,
    failures: u32,
}

pub type Looks = HashMap<String, Looked>;

/// Nothing is recommended where the administrator says so.
pub fn source_of(id: &str) -> Option<&'static Entry> {
    recommended::of(id).filter(|entry| entry.updates.is_some() && !policy::forbids(Rule::PluginsRecommended))
}

pub fn sourced() -> Vec<&'static str> {
    let all = recommended::all().iter().map(|entry| &*entry.manifest.id);
    all.filter(|id| source_of(id).is_some()).collect()
}

fn newer<'a>(one: &'a Manifest, other: &'a Manifest) -> &'a Manifest {
    if compare(&one.version, &other.version) == Ordering::Greater { one } else { other }
}

/// What an install brings of a recommended plugin: the newest of the list, of its source and of what is installed,
/// which is then installed again rather than an older one.
pub fn target(app: &'static App, entry: &'static Entry, installed: Option<&Manifest>) -> Manifest {
    let best = newer(&entry.manifest, installed.unwrap_or(&entry.manifest));
    match offered(app, entry, installed) {
        Some((manifest, _)) => manifest,
        None => best.clone(),
    }
}

/// The release found at its source, while it is newer than all there is here.
fn offered(app: &'static App, entry: &Entry, installed: Option<&Manifest>) -> Option<(Manifest, String)> {
    let id = &entry.manifest.id;
    source_of(id)?;
    let (found, commit) = app.plugins.lock().looks.get(id)?.offered.clone()?;
    let best = newer(&entry.manifest, installed.unwrap_or(&entry.manifest));
    (compare(&found.version, &best.version) == Ordering::Greater).then_some((found, commit))
}

pub fn state(app: &'static App, id: &str, installed: Option<&Manifest>) -> Option<Updates> {
    let entry = source_of(id)?;
    let looked = app.plugins.lock().looks.get(id).cloned().unwrap_or_default();
    let offered = offered(app, entry, installed).zip(looked.at);
    let available =
        offered.map(|((manifest, commit), checked_at)| Available { version: manifest.version, commit, checked_at });
    Some(Updates {
        source: entry.updates.clone()?,
        checking: looked.is_checking,
        checked_at: looked.at,
        next_check_at: looked.next,
        available,
        ignored: looked.ignored,
        error: looked.error,
    })
}

pub fn start(app: &'static App) {
    let first = Time::now() + FIRST;
    for id in sourced() {
        app.plugins.lock().looks.entry(id.into()).or_default().next = Some(first);
    }
    host::task::spawn(async move {
        loop {
            // One after the other: never two of them at once.
            for id in sourced() {
                let next = app.plugins.lock().looks.entry(id.into()).or_default().next;
                if next.is_some_and(|next| next > Time::now()) {
                    continue;
                }
                if disk::look(app, id).installed().is_some() {
                    check(app, id).await;
                } else {
                    app.plugins.lock().looks.entry(id.into()).or_default().next = Some(Time::now() + EVERY);
                }
            }
            let next = app.plugins.lock().looks.values().filter_map(|looked| looked.next).min();
            // The clock of a machine that slept went on.
            sleep(next.map_or(EVERY, Time::from_now).clamp(Duration::from_secs(1), FIRST)).await;
        }
    });
}

/// Reads the source of one plugin, unless somebody just did. A failure is what its state says.
pub async fn check(app: &'static App, id: &str) {
    let Some(entry) = source_of(id) else { return };
    let _alone = app.repositories.lock(disk::folder(app, &format!(".check-{id}"))).await;
    {
        let state = &mut app.plugins.lock();
        let looked = state.looks.entry(id.into()).or_default();
        if looked.at.is_some_and(|at| at + RECENT > Time::now()) {
            return;
        }
        looked.is_checking = true;
    }
    shown::tell(app, id);
    let found = read(app, entry).await;
    let now = Time::now();
    {
        let state = &mut app.plugins.lock();
        let looked = state.looks.entry(id.into()).or_default();
        (looked.is_checking, looked.at) = (false, Some(now));
        match found {
            Ok(found) => {
                (looked.offered, looked.ignored) =
                    found.map_or_else(|why| (None, Some(why)), |offered| (offered, None));
                (looked.error, looked.failures, looked.next) = (None, 0, Some(now + EVERY));
            }
            Err(error) => {
                let wait = EVERY.min(AGAIN * 2u32.saturating_pow(looked.failures.min(8)));
                let why = error.problem().message;
                log!("plugin {id} update check failed ({why}); next try in {} minutes", wait.as_secs() / 60);
                (looked.error, looked.next) = (Some(why), Some(now + wait));
                looked.failures += 1;
            }
        }
    }
    shown::tell(app, id);
}

type Offer = Result<Option<(Manifest, String)>, String>;

async fn read(app: &'static App, entry: &'static Entry) -> Result<Offer> {
    let (pinned, from) = (&entry.manifest, entry.updates.as_ref().expect("it has a source"));
    let found = source::read(app, source::asked(&from.url, Some(&from.at))?).await?;
    let installed = disk::look(app, &pinned.id).installed();
    let newest = newer(pinned, installed.as_ref().map_or(pinned, |plugin| &plugin.manifest));
    Ok(judge(found.manifest, pinned, &newest.version).map(|offer| offer.map(|offer| (offer, found.source.commit))))
}

/// What a manifest is worth beside the reviewed one: something newer, nothing new, or why it is not offered.
fn judge(found: Checked<Manifest>, pinned: &Manifest, newest: &str) -> Result<Option<Manifest>, String> {
    let found = found.map_err(|rejected| match &*rejected.field {
        "(file)" if rejected.message.contains("nothing") => format!("The source has no {FILE}."),
        _ => rejected.message,
    })?;
    if found.id != pinned.id {
        return Err(format!("{FILE} there is for \"{}\", not \"{}\".", found.id, pinned.id));
    }
    let version = &found.version;
    let program = |of: &Manifest| of.executable.clone().unwrap_or_default();
    // What was read and what runs stay as they were reviewed.
    for (field, was, is) in [
        ("name", &pinned.name, &found.name),
        ("homepage", &pinned.homepage, &found.homepage),
        ("executable", &program(pinned), &program(&found)),
    ] {
        if was != is {
            let change = format!("{version} changes {field} from \"{was}\" to \"{is}\"");
            return Err(format!("{change}; that change comes with a Boite update."));
        }
    }
    if let Some(changed) = brings::authority_change(pinned, &found) {
        return Err(format!("{version} changes {changed}; that change comes with a Boite update."));
    }
    match compare(version, newest) {
        Ordering::Equal => Ok(None),
        Ordering::Less => Err(format!("{version} found there, older than {newest}; Boite never goes back.")),
        Ordering::Greater if brings::artifact(&found).is_none() => {
            Err(format!("{version} publishes nothing for {}, this machine.", brings::platform()))
        }
        Ordering::Greater => Ok(Some(found)),
    }
}
