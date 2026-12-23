//! What the settings show of a plugin.

use super::{
    access, brings, choices,
    disk::{self, Installed, OnDisk},
    pages, programs, recommended, settings, updates,
};
use crate::{
    App,
    error::{Error, Result, log},
};
use api::plugins::{Manifest, Origin, Plugin, Status};
use serde_json::json;

/// Every plugin there is: the recommended ones as they are listed, then the others by id.
pub fn ids(app: &'static App) -> Vec<String> {
    let mut others = disk::ids(app);
    let state = app.plugins.lock();
    others.extend(state.coming.keys().chain(state.jobs.keys()).cloned());
    drop(state);
    let recommended = recommended::all().iter().map(|entry| entry.manifest.id.clone());
    recommended.chain(others.into_iter().filter(|id| recommended::of(id).is_none())).collect()
}

/// Refuses the id of no plugin.
pub fn known(app: &'static App, id: &str) -> Result<()> {
    if ids(app).iter().any(|known| known == id) || disk::folder(app, id).is_dir() && super::manifest::is_id(id) {
        return Ok(());
    }
    let recommended: Vec<_> = recommended::all().iter().map(|entry| &*entry.manifest.id).collect();
    let expected = format!("a plugin id from plugins.list: {} or one added from a URL", recommended.join(", "));
    let text = format!("unknown plugin {id}; expected {expected}");
    Err(Error::Wrong(text, json!({ "field": "id", "expected": expected })))
}

pub fn all(app: &'static App) -> Result<Vec<Plugin>> {
    ids(app).iter().map(|id| state(app, id)).collect()
}

/// Says that something of it changed, to the settings and to whoever loads its interface.
pub fn tell(app: &'static App, id: &str) {
    match state(app, id) {
        Ok(plugin) => app.hub.lock().emit(&plugin),
        Err(error) => log!("plugin {id}: {}", error.problem().message),
    }
    if !is_installing(app, id) {
        pages::announce(app);
    }
}

pub fn is_installing(app: &'static App, id: &str) -> bool {
    app.plugins.lock().jobs.contains_key(id)
}

pub fn state(app: &'static App, id: &str) -> Result<Plugin> {
    let (mut broken, mut rejected, mut installed) = (None, None, None);
    match disk::look(app, id) {
        OnDisk::Nothing => {}
        OnDisk::Broken(why) => broken = Some(why),
        OnDisk::Rejected(why) => rejected = Some(why),
        OnDisk::Installed(plugin) => installed = Some(*plugin),
    }
    let has = installed.as_ref().map(|plugin| &plugin.manifest);
    let (progress, failure, coming) = {
        let state = app.plugins.lock();
        let progress = state.jobs.get(id).map(|job| job.progress);
        (
            progress,
            state.failures.get(id).cloned(),
            state.coming.get(id).map(|new| (new.manifest.clone(), new.source.clone())),
        )
    };
    let (coming, coming_from) = coming.unzip();
    let entry = recommended::of(id);
    let recommended = entry.map(|entry| updates::target(app, entry, has));
    let target = recommended.or(coming).or_else(|| has.cloned());
    let error = failure.or(broken);
    let status = match () {
        () if progress.is_some() => Status::Installing,
        () if rejected.is_some() => Status::Rejected,
        () if error.is_some() => Status::Error,
        () if installed.is_some() => Status::Installed,
        () => Status::NotInstalled,
    };
    let chosen = choices::of(app, id)?;
    let mut plugin = nothing(id, status);
    if let Some(manifest) = has.or(target.as_ref()) {
        running(&mut plugin, manifest);
        plugin.setting_values = chosen.values(manifest);
        if manifest.schema != 1 {
            plugin.granted = Some(has.map(|manifest| chosen.granted(manifest)).unwrap_or_default());
        }
        plugin.app = programs::app_state(app, manifest, &chosen);
        plugin.gateway = programs::gateway_state(app, manifest, &chosen);
    }
    if let Some(manifest) = target {
        plugin.requested = (manifest.schema != 1).then(|| brings::permissions(&manifest).to_vec());
        (plugin.runs_program, plugin.artifact) = (manifest.executable.is_some(), brings::artifact(&manifest).cloned());
        (plugin.name, plugin.description) = (manifest.name, manifest.description);
        (plugin.homepage, plugin.available_version) = (Some(manifest.homepage), Some(manifest.version));
    }
    if let Some(Installed { manifest, source, dev, .. }) = &installed {
        (plugin.version, plugin.source) = (Some(manifest.version.clone()), source.clone());
        plugin.dev_path = dev.as_ref().map(|dev| dev.to_string_lossy().into());
        plugin.origin = if dev.is_some() { Origin::Dev } else { Origin::Url };
    }
    plugin.source = plugin.source.or(coming_from.flatten());
    if entry.is_some() {
        (plugin.origin, plugin.source) = (Origin::Recommended, None);
        plugin.updates = updates::state(app, id, has);
    }
    (plugin.progress, plugin.error, plugin.rejected) = (progress.unwrap_or_default(), error, rejected);
    plugin.enabled = !chosen.is_off;
    Ok(plugin)
}

/// A plugin that nothing is known of yet.
fn nothing(id: &str, status: Status) -> Plugin {
    Plugin {
        id: id.into(),
        name: id.into(),
        origin: Origin::Url,
        description: String::new(),
        homepage: None,
        version: None,
        available_version: None,
        status,
        progress: 0.0,
        error: None,
        source: None,
        artifact: None,
        platform: brings::platform(),
        commands: vec![],
        pools: vec![],
        rejected: None,
        app: None,
        gateway: None,
        updates: None,
        permissions: Some(vec![]),
        granted: Some(vec![]),
        requested: None,
        runs_program: false,
        adds: None,
        dev_path: None,
        enabled: true,
        settings: vec![],
        setting_values: Default::default(),
    }
}

/// What it does, of the version that runs, or of the one an install brings.
fn running(plugin: &mut Plugin, manifest: &Manifest) {
    plugin.commands = brings::command_lines(manifest);
    plugin.pools = brings::pools(manifest).to_vec();
    plugin.adds = Some(brings::adds(manifest));
    plugin.settings = settings::declared(manifest).to_vec();
    plugin.permissions = (manifest.schema != 1).then(|| brings::permissions(manifest).to_vec());
    plugin.granted = plugin.granted.take().filter(|_| manifest.schema != 1);
}

/// What a call works with, or why there is nothing to work with.
pub fn usable(app: &'static App, id: &str) -> Result<Installed> {
    let plugin = match disk::look(app, id) {
        OnDisk::Installed(plugin) => *plugin,
        OnDisk::Rejected(why) => {
            let text = format!("{id} was refused: {}", why.message);
            return Err(Error::Because(text, serde_json::to_value(why)?));
        }
        OnDisk::Nothing | OnDisk::Broken(_) => {
            known(app, id)?;
            return Err(Error::Refused(format!("Install {id} first.")));
        }
    };
    if choices::of(app, id)?.is_off {
        return Err(access::is_off(id));
    }
    Ok(plugin)
}

/// After something of it changed that its token depends on.
pub fn regrant(app: &'static App, id: &str) -> Result<()> {
    access::regrant(app, disk::look(app, id).installed().as_ref(), id)
}
