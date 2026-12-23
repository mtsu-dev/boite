//! The interface of a plugin: the script and the style that the window of the app loads. They are files of its
//! repository at the commit a person looked at, kept under their digest beside its record.

use super::{
    choices,
    disk::{self, Installed},
    shown,
};
use crate::{
    App,
    disk::write_whole,
    error::{Result, log},
    router::Ctx,
    token::hash,
};
use api::{
    Empty,
    plugins::{Interface, InterfaceFiles, InterfacesChanged, Manifest, permissions::Permission},
};
use std::{fs, path::Path};

const FOLDER: &str = "ui";

#[derive(Clone, Copy)]
pub enum Kind {
    Script,
    Style,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Script => "script",
            Self::Style => "style",
        }
    }

    fn ending(self) -> &'static str {
        match self {
            Self::Script => "js",
            Self::Style => "css",
        }
    }

    /// In bytes. A phone loads them as well, at every start.
    pub fn largest(self) -> usize {
        match self {
            Self::Script => 512 << 10,
            Self::Style => 128 << 10,
        }
    }
}

/// What the files of an interface say.
#[derive(Clone, Debug, Default)]
pub struct Pages {
    script: Option<String>,
    style: Option<String>,
}

impl Pages {
    pub fn of(&mut self, kind: Kind) -> &mut Option<String> {
        match kind {
            Kind::Script => &mut self.script,
            Kind::Style => &mut self.style,
        }
    }
}

/// Those that a manifest names, or a record.
pub fn files(files: &InterfaceFiles) -> impl Iterator<Item = (Kind, &str)> {
    let script = files.script.as_deref().map(|path| (Kind::Script, path));
    script.into_iter().chain(files.style.as_deref().map(|path| (Kind::Style, path)))
}

/// Writes them into the folder of the plugin. Gives their digests, for its record.
pub fn write(folder: &Path, mut pages: Pages) -> Result<InterfaceFiles> {
    let mut digests = InterfaceFiles::default();
    for (kind, digest) in [(Kind::Script, &mut digests.script), (Kind::Style, &mut digests.style)] {
        if let Some(text) = pages.of(kind).take() {
            let name = hash(&text);
            write_whole(&folder.join(FOLDER).join(format!("{name}.{}", kind.ending())), text)?;
            *digest = Some(name);
        }
    }
    Ok(digests)
}

/// None when one is gone or is not what was installed.
fn installed(folder: &Path, digests: &InterfaceFiles) -> Option<Pages> {
    let mut pages = Pages::default();
    for (kind, digest) in files(digests) {
        let text = fs::read_to_string(folder.join(FOLDER).join(format!("{digest}.{}", kind.ending()))).ok()?;
        *pages.of(kind) = (hash(&text) == digest).then_some(text);
        pages.of(kind).as_ref()?;
    }
    Some(pages)
}

/// Those of a folder that its author works in, as they are now. The error is for the author.
pub fn in_folder(folder: &Path, manifest: &Manifest) -> Result<Pages, String> {
    let mut pages = Pages::default();
    for (kind, path) in manifest.provides.ui.iter().flat_map(files) {
        let (file, name) = (folder.join(path), kind.name());
        let text = fs::read_to_string(&file)
            .map_err(|error| format!("{} is missing ({error}): provides.ui.{name} names it.", file.display()))?;
        if text.len() > kind.largest() {
            return Err(format!(
                "{} is {} bytes, past the {} provides.ui.{name} may take.",
                file.display(),
                text.len(),
                kind.largest()
            ));
        }
        *pages.of(kind) = Some(text);
    }
    Ok(pages)
}

pub async fn list(Ctx { app, .. }: Ctx, _: Empty) -> Result<Vec<Interface>> {
    all(app)
}

/// What the window of the app loads: of each plugin that is on and may.
fn all(app: &'static App) -> Result<Vec<Interface>> {
    let mut all = vec![];
    for id in shown::ids(app) {
        let Some(plugin) = disk::look(app, &id).installed() else { continue };
        let chosen = choices::of(app, &id)?;
        let permissions = chosen.granted(&plugin.manifest);
        if plugin.manifest.provides.ui.is_none() || chosen.is_off || !permissions.contains(&Permission::Interface) {
            continue;
        }
        let settings = chosen.values(&plugin.manifest);
        all.push(one(plugin, permissions, settings));
    }
    Ok(all)
}

fn one(plugin: Installed, permissions: Vec<Permission>, settings: api::plugins::Values) -> Interface {
    let Installed { manifest: Manifest { id, name, version, .. }, .. } = &plugin;
    let pages = match &plugin.dev {
        Some(folder) => in_folder(folder, &plugin.manifest),
        None => installed(&plugin.folder, &plugin.pages)
            .ok_or_else(|| format!("The interface files of {id} {version} are missing or altered. Reinstall {id}.")),
    };
    let (Pages { script, style }, error) = match pages {
        Ok(pages) => (pages, None),
        Err(why) => (Pages::default(), Some(why)),
    };
    let names: Vec<_> = permissions.iter().map(|one| one.name()).collect();
    let sum = |text: &Option<String>| text.as_ref().map(hash).unwrap_or_default();
    let digest = [version, &names.join(","), error.as_deref().unwrap_or_default(), &sum(&script), &sum(&style)];
    Interface {
        digest: hash(digest.join("\n")),
        id: id.clone(),
        name: name.clone(),
        version: version.clone(),
        script,
        style,
        permissions,
        settings,
        error,
    }
}

/// Tells the clients to load them again, if there is something else to load than last time.
pub fn announce(app: &'static App) {
    let all = match all(app) {
        Ok(all) => all,
        Err(error) => return log!("the interfaces of the plugins: {}", error.problem().message),
    };
    let line = |one: &Interface| format!("{}:{}:{}", one.id, one.digest, serde_json::json!(one.settings));
    let digest = hash(all.iter().map(line).collect::<Vec<_>>().join("\n"));
    if app.plugins.lock().interfaces.replace(digest.clone()).as_ref() != Some(&digest) {
        app.hub.lock().emit(&InterfacesChanged { digest });
    }
}
