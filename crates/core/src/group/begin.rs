//! How this machine comes to be in a group: by starting one, or by one that takes it in.

use super::{
    card, keep, roster,
    roster::{Admission, Member, Roster},
};
use crate::{App, error::Result, router::Ctx, server, store::Tx};
use api::rules::MachineId;
use std::{collections::BTreeMap, sync::atomic::Ordering::Relaxed};

/// Whatever takes this machine into a group holds one. The doors of a group are open meanwhile, for what the others hear
/// first of a machine is where they find it.
pub struct Entering(&'static App);

impl Entering {
    pub fn new(app: &'static App) -> Self {
        app.group.entering.fetch_add(1, Relaxed);
        Self(app)
    }
}

impl Drop for Entering {
    fn drop(&mut self) {
        self.0.group.entering.fetch_sub(1, Relaxed);
        self.0.reach.asked.notify_one();
    }
}

pub fn is_entering(app: &App) -> bool {
    app.group.entering.load(Relaxed) > 0
}

/// Does what starts a group where there is none.
pub async fn begin<T>(ctx: Ctx, write: impl FnOnce(&mut Tx) -> Result<T>) -> Result<T> {
    let _entering = Entering::new(ctx.app);
    ctx.app.reach.opened().await;
    ctx.app.write_for(ctx.caller, Some(ctx.client), write)
}

/// Starts a group of this machine alone: the only one that ever lets itself in.
pub fn create(tx: &mut Tx, name: String) -> Result<Roster> {
    let (keys, id) = (&tx.app.keys, roster::new_id());
    let own = MachineId(keys.id.clone());
    let admit = Admission::new(keys, &roster::admits_machine(&id, &own.0, 1));
    let member = Member { card: card(tx, tx.app)?, epoch: 1, admit, rev: 1, removed: false };
    let roster = Roster {
        id,
        name,
        name_rev: None,
        settings_home: None,
        settings_home_rev: None,
        bots_home: None,
        bots_home_rev: None,
        founder: own.clone(),
        cores: BTreeMap::from([(own.0, member)]),
        devices: BTreeMap::new(),
        device_keys: BTreeMap::new(),
        origins: BTreeMap::new(),
    };
    keep(tx, Some(&roster))?;
    Ok(roster)
}

/// The list of this machine, which has one from now on.
pub fn ensure(tx: &mut Tx) -> Result<Roster> {
    roster(tx)?.map_or_else(|| create(tx, roster::named(&server::machine_name(), 80, "Boite")), Ok)
}
