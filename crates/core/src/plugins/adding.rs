//! A plugin that is not recommended, from a repository or from a folder of its author. What a repository holds is shown
//! first, and only what was shown can be added.

use super::{
    access, brings, choices,
    disk::{self, OnDisk},
    hold::{self, Act},
    installing::{self, Wanted},
    manifest::{FILE, Place},
    pages, programs,
    programs::Part,
    recommended, shown,
    source::{self, is_same},
};
use crate::{
    App,
    error::{Error, Result, refuse},
    policy,
    router::Ctx,
    token,
};
use api::{
    Time,
    plugins::{AddParams, Control, DevParams, InspectParams, Manifest, Plugin, Preview, Rejected},
    policy::Rule,
};
use serde_json::json;
use std::{collections::HashMap, path::Path, time::Duration};

/// How long somebody may take to decide, and how many of them may wait.
const KEPT: Duration = Duration::from_secs(10 * 60);
const MOST: usize = 16;

/// What a person is looking at.
pub struct Shown {
    wanted: Wanted,
    until: Time,
}

pub type Previews = HashMap<String, Shown>;

pub async fn inspect(Ctx { app, .. }: Ctx, InspectParams { url, at }: InspectParams) -> Result<Preview> {
    let found = source::read(app, source::asked(&url, at.as_deref())?).await?;
    let until = Time::now() + KEPT;
    let mut preview = Preview {
        preview_id: None,
        source: found.source.clone(),
        manifest: None,
        rejected: None,
        artifact: None,
        platform: brings::platform(),
        commands: vec![],
        replaces: None,
        expires_at: until,
    };
    let manifest = match found.manifest {
        Ok(manifest) => manifest,
        Err(rejected) => return Ok(Preview { rejected: Some(rejected), ..preview }),
    };
    (preview.artifact, preview.commands) = (brings::artifact(&manifest).cloned(), brings::command_lines(&manifest));
    preview.manifest = Some(manifest.clone());
    let pages = match found.pages.and_then(|pages| fits(app, &manifest, &found.source.url).map(|()| pages)) {
        Ok(pages) => pages,
        Err(rejected) => return Ok(Preview { rejected: Some(rejected), ..preview }),
    };
    preview.replaces = disk::look(app, &manifest.id).installed().map(|plugin| plugin.manifest.version);
    let id = token::new();
    let wanted = Wanted { manifest, source: Some(found.source), pages: Some(pages) };
    let previews = &mut app.plugins.lock().previews;
    previews.retain(|_, shown| shown.until > Time::now());
    while previews.len() >= MOST {
        let oldest = previews.iter().min_by_key(|(_, shown)| shown.until).map(|(id, _)| id.clone());
        previews.remove(&oldest.unwrap_or_default());
    }
    previews.insert(id.clone(), Shown { wanted, until });
    Ok(Preview { preview_id: Some(id), ..preview })
}

/// Whether this machine can take it. An id belongs to the first who had it: the same repository again is an update.
fn fits(app: &'static App, manifest: &Manifest, url: &str) -> Result<(), Rejected> {
    let id = &manifest.id;
    let taken = |by: String| Err(Place::repository().refusal("id", by, id));
    if recommended::of(id).is_some() {
        let all: Vec<_> = recommended::all().iter().map(|entry| &*entry.manifest.id).collect();
        return taken(format!("an id no recommended plugin uses ({})", all.join(", ")));
    }
    let coming = app.plugins.lock().coming.get(id).and_then(|coming| coming.source.clone());
    let on_disk = disk::look(app, id);
    let is_broken = matches!(on_disk, OnDisk::Broken(_) | OnDisk::Rejected(_));
    let installed = on_disk.installed();
    match coming.as_ref().or(installed.as_ref().and_then(|plugin| plugin.source.as_ref())) {
        Some(from) if !is_same(&from.url, url) => {
            return taken(format!("an id not already used by the plugin from {}", from.url));
        }
        None if is_broken => return taken(format!("an id free of the broken {id} already installed; remove it first")),
        _ => {}
    }
    if let Some(dev) = installed.and_then(|plugin| plugin.dev) {
        return taken(format!("an id free of the dev plugin {id} run from {}; remove it first", dev.display()));
    }
    names_are_free(app, manifest)?;
    if manifest.executable.is_some() && brings::artifact(manifest).is_none() {
        let published: Vec<_> = manifest.artifacts.iter().flatten().map(|(platform, _)| &**platform).collect();
        let expected = format!("an artifact for {}, this machine", brings::platform());
        return Err(Place::repository().refusal("artifacts", expected, &published.join(", ")));
    }
    Ok(())
}

/// Two plugins cannot answer to one name. One that is off keeps its names, or it could not come back.
fn names_are_free(app: &'static App, manifest: &Manifest) -> Result<(), Rejected> {
    let mut others: Vec<_> = app.plugins.lock().coming.values().map(|coming| coming.manifest.clone()).collect();
    let installed = disk::ids(app).into_iter().filter_map(|id| disk::look(app, &id).installed());
    others.extend(installed.map(|plugin| plugin.manifest));
    let ours = brings::adds(manifest);
    for other in others.iter().filter(|other| other.id != manifest.id) {
        let theirs = brings::adds(other);
        for (field, ours, theirs) in [
            ("commands", &ours.commands, theirs.commands),
            ("slashCommands", &ours.slash_commands, theirs.slash_commands),
        ] {
            if let Some(name) = ours.iter().find(|name| theirs.contains(name)) {
                let expected = format!("names no other plugin takes ({} has {name})", other.id);
                return Err(Place::repository().refusal(&format!("provides.{field}"), expected, name));
            }
        }
    }
    Ok(())
}

fn refused(why: Rejected) -> Error {
    Error::Because(why.message.clone(), json!(why))
}

pub async fn add(Ctx { app, .. }: Ctx, AddParams { preview_id, grants }: AddParams) -> Result<Plugin> {
    policy::check(Rule::PluginsInstall)?;
    let shown = app.plugins.lock().previews.remove(&preview_id).filter(|shown| shown.until > Time::now());
    let Some(Shown { wanted, .. }) = shown else {
        let text = "plugin preview is unknown or expired; inspect the URL again";
        let data =
            json!({ "field": "previewId", "expected": "a previewId plugins.inspect returned in the last 10 minutes" });
        return Err(Error::Wrong(text.into(), data));
    };
    let source = wanted.source.as_ref().map_or("", |source| &source.url);
    fits(app, &wanted.manifest, source).map_err(refused)?;
    let id = wanted.manifest.id.clone();
    let before = app.plugins.lock().coming.insert(id.clone(), wanted.clone());
    installing::start(app, wanted, grants.as_ref()).inspect_err(|_| {
        let coming = &mut app.plugins.lock().coming;
        match before {
            Some(before) => drop(coming.insert(id, before)),
            None => drop(coming.remove(&id)),
        }
    })
}

/// Installs or loads again what is in a folder. Its program and its manifest are read there on every use.
pub async fn dev(Ctx { app, .. }: Ctx, DevParams { path }: DevParams) -> Result<Plugin> {
    policy::check(Rule::PluginsInstall)?;
    let folder = Path::new(&path);
    let expected = format!("an absolute path to a folder holding {FILE}");
    let data = json!({ "field": "path", "expected": expected });
    let expected = format!("plugin dev path must be {expected}");
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(Error::Wrong(format!("{expected}, got {}", json!(path)), data));
    }
    let file = folder.join(FILE);
    if !file.is_file() {
        return Err(Error::Wrong(format!("{} is missing; {expected}", file.display()), data));
    }
    let (file, manifest) = disk::in_folder(folder).map_err(refused)?;
    let id = &manifest.id;
    if recommended::of(id).is_some() {
        refuse!("{file}: id {id} is a recommended plugin's; pick another id for a dev plugin");
    }
    if let Some(program) = brings::file(&manifest).map(|name| folder.join(name)).filter(|program| !program.exists()) {
        let first = if brings::is_script(&manifest) { "build the plugin to that file" } else { "build the executable" };
        refuse!("{} is missing: {first} first.", program.display());
    }
    if let Err(why) = pages::in_folder(folder, &manifest) {
        refuse!("{why} Write it first.");
    }
    if let Some(plugin) = disk::look(app, id).installed().filter(|plugin| plugin.dev.is_none()) {
        let from = plugin.source.map(|source| format!(" from {}", source.url)).unwrap_or_default();
        refuse!("{id} is installed{from}; remove it before running it from a folder.");
    }
    let held = hold::alone(app, id, Act::Install, "reloading")?;
    // Its names are taken from here on.
    let coming = Wanted { manifest: manifest.clone(), source: None, pages: None };
    names_are_free(app, &manifest).map_err(refused)?;
    app.plugins.lock().coming.insert(id.clone(), coming);
    let loaded = load(app, folder, &manifest).await;
    app.plugins.lock().coming.remove(id);
    drop(held);
    loaded?;
    shown::tell(app, id);
    shown::state(app, id)
}

async fn load(app: &'static App, folder: &Path, manifest: &Manifest) -> Result<()> {
    let id = &manifest.id;
    disk::record_dev(app, folder, manifest)?;
    {
        let mut state = app.plugins.lock();
        state.failures.remove(id);
        state.pools.remove(id);
    }
    // Its owner read what it asks for before they ran the command.
    choices::change(app, id, |chosen| {
        chosen.grants = Some(brings::permissions(manifest).to_vec());
        Ok(())
    })?;
    access::regrant(app, disk::look(app, id).installed().as_ref(), id)?;
    for (part, is_there) in [(Part::App, brings::has_app(manifest)), (Part::Gateway, brings::has_gateway(manifest))] {
        if is_there {
            programs::act(app, id, part, Control::Restart).await?;
        } else {
            programs::stop(app, id, part).await;
        }
    }
    Ok(())
}
