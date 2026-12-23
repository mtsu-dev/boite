//! The plugins of the old Boite, with what their owner chose for them and what they keep, and the pages of its agents.
//!
//! When that Boite lives on, they come in turned off: two programs that answer for one bot would answer twice.

use super::{Old, marks::is_new};
use crate::{
    disk::copy_folder,
    error::{Result, log},
    panel_apps,
    plugins::{self, Choices, Runs},
};
use api::{ThreadId, Time, panel_apps::Summary};
use serde::Deserialize;
use std::{fs, io, path::Path};

/// `app.json` and `gateway.json`. One that says nothing of `autostart` started with the core when it was on.
#[derive(Default, Deserialize)]
#[serde(default)]
struct RunChoice {
    enabled: Option<bool>,
    autostart: Option<bool>,
}

fn runs(file: &Path) -> Runs {
    let said = fs::read(file).ok().and_then(|text| serde_json::from_slice::<RunChoice>(&text).ok()).unwrap_or_default();
    let enabled = said.enabled != Some(false);
    Runs { enabled, autostart: said.autostart.unwrap_or(enabled) }
}

/// Copies a folder, all of it or nothing. One that is here already stays as it is.
fn bring(from: &Path, to: &Path) -> io::Result<()> {
    let (Some(above), Some(name)) = (to.parent(), to.file_name()) else { return Ok(()) };
    if to.exists() || !from.is_dir() || from.is_symlink() {
        return Ok(());
    }
    let part = above.join(format!(".new-{}", name.display()));
    if part.exists() {
        fs::remove_dir_all(&part)?;
    }
    fs::create_dir_all(above)?;
    copy_folder(from, &part)?;
    fs::rename(part, to)
}

impl Old {
    /// Each plugin once, before the core starts any.
    pub(super) fn plugins(&self) -> Result<()> {
        let mut off = vec![];
        for entry in fs::read_dir(self.folder.join("plugins")).into_iter().flatten() {
            let Some(id) = entry?.file_name().into_string().ok().filter(|id| plugins::is_id(id)) else { continue };
            let mark = format!("plugin:{id}");
            if self.app.read(|view| Ok(view.document::<Option<Time>>(&super::mark(&mark))?.is_some()))? {
                continue;
            }
            // Of what they hold, only the folder of the plugin goes with it when it is taken away.
            for name in plugins::folders(&id) {
                if let Err(error) = bring(&self.folder.join(&name), &self.app.dir.join(&name)) {
                    log!("import: {} stays there: {error}", name.display());
                }
            }
            let chosen = self.choices(&id)?;
            off.extend(self.lives_on().then(|| id.clone()));
            self.app.write(|tx| if is_new(tx, &mark)? { plugins::take_over(tx, &id, chosen) } else { Ok(()) })?;
        }
        if !off.is_empty() {
            log!("import: these plugins are off until you turn them on here: {}", off.join(", "));
        }
        Ok(())
    }

    fn choices(&self, id: &str) -> Result<Choices> {
        let folder = self.folder.join("plugins").join(id);
        let grants = self.kept::<Option<Vec<serde_json::Value>>>("plugin-grants", id)?;
        Ok(Choices {
            is_off: self.lives_on() || self.kept("plugin-off", id)?,
            // A permission that this core does not know opens nothing.
            grants: grants.map(|all| all.into_iter().filter_map(|one| serde_json::from_value(one).ok()).collect()),
            values: self.kept("plugin-settings", id)?,
            app: runs(&folder.join("app.json")),
            gateway: runs(&folder.join("gateway.json")),
            port: self.kept("gateway-port", id)?,
            left: None,
        })
    }

    /// The pages that the agent of a conversation keeps in the panel.
    pub(super) fn panel_apps(&self, thread: ThreadId) -> Result<Vec<panel_apps::Former>> {
        let all = self.setting::<Vec<Summary>>("panel-apps")?;
        let mut found = vec![];
        for app in all.into_iter().filter(|app| app.thread_id == thread) {
            let pages = (1..=app.version).map(|version| self.kept("panel-code", format!("{}:{version}", app.id)));
            found.push(panel_apps::Former {
                pages: pages.collect::<Result<_>>()?,
                state: self.kept("panel-state", app.id)?,
                sources: self.kept("panel-sources", app.id)?,
                app,
            });
        }
        Ok(found)
    }
}
