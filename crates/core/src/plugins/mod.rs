//! What people add to Boite. A plugin is a manifest, and maybe a program that this core downloads, checks and runs; what
//! it may do is what its owner granted it. Some are recommended, and the others come from a git repository or from the
//! folder of their author. How to write one is in `docs/internals/plugins.md`.
//!
//! Its [folder](disk) is what is installed, its [choices] are in the journal, and all the rest is the state here, which
//! goes with the core.

mod access;
mod adding;
mod adds;
mod brings;
mod choices;
mod command;
mod disk;
mod download;
mod gateway;
mod hold;
mod installing;
mod manifest;
mod owner;
mod pages;
mod pools;
mod programs;
mod recommended;
mod runtime;
mod settings;
mod shown;
pub mod source;
mod updates;

use crate::{
    App,
    error::{Error, Result, log},
    router::Routes,
    store::{Db, Document, Tx},
};
use api::plugins::{
    Accounts, Add, App as Program, Autostart, Cancel, ChangeAccount, CheckUpdates, Dev, Gateway, GetSettings, Inspect,
    Install, Interfaces, List, Run, SetEnabled, SetGrants, SetSettings, Uninstall,
};
use parking_lot::{Mutex, MutexGuard};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Notify;

pub use access::{actor, check, holder};
pub use adds::{expand, guide, slash_commands};
pub use choices::{Choices, Runs};
pub use command::NAMED;
pub use gateway::recover;
pub use manifest::{is_id, is_name};
pub use pools::is_held;

/// Refuses a value of a call in words that do not begin with its name: whoever shows the refusal there reads the name.
fn unfit(field: &str, expected: &str, why: String) -> Error {
    Error::Wrong(why, json!({ "field": field, "expected": expected }))
}

/// The Bun that Boite runs scripts with, and what it is told first.
pub async fn bun(app: &'static App) -> Result<(PathBuf, [String; 2])> {
    Ok((runtime::bun(app, |_| {}).await?, runtime::flags(app)?))
}

/// Where the data folder holds something of a plugin: what is installed, what it keeps, and what its gateway keeps.
pub fn folders(id: &str) -> [PathBuf; 3] {
    [Path::new("plugins").join(id), Path::new("plugin-data").join(id), gateway::place(id)]
}

/// The choices of the Boite before this one, unless the owner made some here.
pub fn take_over(tx: &mut Tx, id: &str, chosen: Choices) -> Result<()> {
    if Choices::ids(tx)?.iter().any(|known| known == id) { Ok(()) } else { chosen.put(tx, id.into()) }
}

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(owner::list);
    routes.call::<Inspect, _>(adding::inspect);
    routes.call::<Add, _>(adding::add);
    routes.call::<Install, _>(installing::install);
    routes.call::<Cancel, _>(installing::cancel);
    routes.call::<Uninstall, _>(installing::uninstall);
    routes.call::<SetGrants, _>(owner::set_grants);
    routes.call::<SetEnabled, _>(owner::set_enabled);
    routes.call::<Dev, _>(adding::dev);
    routes.call::<Accounts, _>(pools::list);
    routes.call::<ChangeAccount, _>(pools::change);
    routes.call::<Program, _>(owner::app);
    routes.call::<Gateway, _>(owner::gateway);
    routes.call::<Autostart, _>(owner::autostart);
    routes.call::<CheckUpdates, _>(owner::check_updates);
    routes.call::<Run, _>(command::run);
    routes.read::<GetSettings>(owner::settings);
    routes.call::<SetSettings, _>(owner::set_settings);
    routes.call::<Interfaces, _>(pages::list);
}

/// What is known of the plugins while the core runs. Nobody who holds the hub asks for it.
#[derive(Default)]
pub struct Plugins {
    state: Mutex<State>,
    /// Rung at each change of a program that runs.
    changed: Notify,
}

#[derive(Default)]
struct State {
    /// Who works with a plugin at the moment.
    holds: hold::Holds,
    jobs: HashMap<String, installing::Job>,
    /// Why the last install failed.
    failures: HashMap<String, String>,
    /// What was asked to be added and is not there yet.
    coming: BTreeMap<String, installing::Wanted>,
    previews: adding::Previews,
    tokens: access::Tokens,
    programs: programs::Programs,
    /// Those of the last core that still run, until their tasks have them.
    left: HashMap<String, (host::Child, u32, String)>,
    looks: updates::Looks,
    /// The logins that a plugin said it has.
    pools: HashMap<String, pools::Known>,
    /// The agent of which a plugin changes the login at the moment.
    changing: Option<String>,
    /// Rung when a plugin is turned off, for its commands that run.
    off: HashMap<String, Arc<Notify>>,
    /// What the clients were told to load.
    interfaces: Option<String>,
}

impl Plugins {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock()
    }
}

/// The port where the Douane of this machine listens, or will.
pub fn douane_port(db: &Db) -> Result<u16> {
    Ok(gateway::port(&Choices::of(db, gateway::DOUANE.into())?))
}

/// Whether it answers.
pub fn has_douane(app: &'static App) -> bool {
    gateway::runs(app, gateway::DOUANE)
}

/// Starts what starts with the core. A plugin that cannot be read keeps no other from starting.
pub fn start(app: &'static App) {
    disk::tidy(app);
    for id in shown::ids(app) {
        let was_there = app.plugins.lock().left.contains_key(&id);
        if was_there {
            programs::start(app, &id, programs::Part::Gateway);
        }
        if let Err(error) = programs::resume(app, &id, true) {
            log!("plugin {id}: {}", error.problem().message);
        }
    }
    updates::start(app);
}
