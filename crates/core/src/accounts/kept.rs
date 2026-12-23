//! Where the agents of this machine keep their logins, for those who may not read them.

use super::share::{home, homes, usual_in_home};
use crate::{
    App,
    error::Result,
    providers::{AuthKind, Provider},
};
use api::accounts::Account;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Folders that are private with all that is in them, and files that are.
#[derive(Default)]
pub struct Logins {
    pub folders: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
}

/// All of them. `adding`: for a folder that becomes a project, where the one that a login is in counts too.
pub fn logins(app: &'static App, adding: bool) -> Result<Logins> {
    let mut logins = Logins::default();
    let providers: HashMap<String, Arc<Provider>> =
        app.providers.all().into_iter().map(|provider| (provider.id.clone(), provider)).collect();
    for provider in providers.values() {
        logins.of(provider, adding);
    }
    for account in app.read(|view| view.rows::<Account>("", []))? {
        let Some(folder) = account.isolation_dir.map(PathBuf::from) else { continue };
        if let Some(provider) = providers.get(&account.provider_id) {
            logins.files_in(provider, &folder, false);
        }
        logins.folders.push(folder);
    }
    Ok(logins)
}

impl Logins {
    /// Those of the person's own login. A folder of `XDG_` is shared by all programs: what the agent has in it counts.
    fn of(&mut self, provider: &Provider, adding: bool) {
        let roots = provider.roots.iter().filter_map(|root| provider.places.fill(root)).map(PathBuf::from);
        let roots: Vec<_> = roots.filter(|root| root.is_absolute()).collect();
        self.folders.extend(roots.iter().cloned());
        if provider.auth.kind == AuthKind::None {
            return;
        }
        let is_shared = |variable: &str| variable.starts_with("XDG_");
        for variable in provider.profile.isolation.keys() {
            let Some(folder) = home(provider, variable).filter(|folder| folder.is_absolute()) else { continue };
            if !is_shared(variable) {
                self.folders.push(folder);
            } else if let Some(usual) = usual_in_home(variable) {
                let own = roots.iter().filter_map(|root| root.strip_prefix(&usual).ok());
                self.folders.extend(own.filter(|own| own.components().next().is_some()).map(|own| folder.join(own)));
            }
        }
        let Some(login) = homes(provider).into_iter().next() else { return };
        let shared = provider.profile.isolation.keys().find(|variable| home(provider, variable).is_some());
        let shared = shared.is_some_and(|variable| is_shared(variable));
        self.files_in(provider, &login, shared && adding);
        if !shared {
            self.folders.push(login);
        }
    }

    fn files_in(&mut self, provider: &Provider, folder: &Path, with_parents: bool) {
        let files: Vec<_> = files(provider).map(|file| folder.join(file)).collect();
        if with_parents {
            let parents = files.iter().filter_map(|file| file.parent()).filter(|parent| *parent != folder);
            self.files.extend(parents.map(PathBuf::from).collect::<Vec<_>>());
        }
        self.files.extend(files);
    }
}

/// The files that a login is in, by their paths in its folder.
fn files(provider: &Provider) -> impl Iterator<Item = String> {
    let (auth, own) = (&provider.auth, provider.profile.session.as_ref());
    let own = own.filter(|files| !files.is_empty()).unwrap_or(&auth.session);
    // A database writes beside itself.
    let base = auth.sqlite.iter().map(|base| &base.file);
    let beside = base.flat_map(|file| ["", "-wal", "-shm", "-journal"].map(|end| format!("{file}{end}")));
    own.iter().cloned().chain(beside)
}
