//! What a person decided for all the mochis of this machine at once.

use super::all;
use crate::{
    App,
    error::{Result, refuse},
    store::{Db, Tx},
};
use api::{
    AccountId,
    mochis::{Config, Grant, Limits, Root},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What is the same for all of them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Household {
    pub limits: Limits,
    pub grants: Vec<Grant>,
    /// The folder a person chose for their folders.
    pub root: Option<PathBuf>,
}

/// An account goes, unless a mochi may run on it. Nobody is granted it any more.
pub fn part_with(tx: &mut Tx, account: AccountId) -> Result<()> {
    for mochi in all(tx)? {
        let Config { default_route, allowed_routes, subagents, .. } = mochi.config();
        let mut routes = allowed_routes.iter().chain(&subagents.profiles).map(|route| route.account_id);
        if default_route.account_id == account || routes.any(|id| id == account) {
            refuse!("This account is used by a mochi: {}. Choose another one in its settings first.", mochi.name());
        }
    }
    let mut household = household(tx)?;
    let before = household.grants.len();
    household.grants.retain(|grant| grant.account_id != account);
    if household.grants.len() < before { put_household(tx, &household) } else { Ok(()) }
}

pub fn household(db: &Db) -> Result<Household> {
    db.document("mochis")
}

pub fn put_household(tx: &mut Tx, household: &Household) -> Result<()> {
    tx.mochis_changed();
    tx.put_document("mochis", household)
}

pub fn root(db: &Db, app: &App) -> Result<Root> {
    let chosen = household(db)?.root;
    let custom = chosen.is_some();
    let path = chosen.unwrap_or_else(|| app.dir.join("agent-workspaces"));
    Ok(Root { path: path.to_string_lossy().into_owned(), custom })
}
