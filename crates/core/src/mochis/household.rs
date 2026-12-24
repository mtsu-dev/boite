//! What a person decided for all the mochis of this machine at once.

use super::all;
use crate::{
    App,
    error::Result,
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

/// Whether a mochi runs on an account, or is allowed to.
pub fn uses(db: &Db, account: AccountId) -> Result<bool> {
    Ok(all(db)?.iter().any(|mochi| {
        let Config { default_route, allowed_routes, subagents, .. } = mochi.config();
        let mut routes = allowed_routes.iter().chain(&subagents.profiles).map(|route| route.account_id);
        default_route.account_id == account || routes.any(|id| id == account)
    }))
}

/// An account is no more, so it is granted to nobody.
pub fn revoke(tx: &mut Tx, account: AccountId) -> Result<()> {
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

/// Those to come have their folder in the one that a person chose before, unless they chose another one here. What they
/// chose there since counts.
pub fn live_in(tx: &mut Tx, root: Option<PathBuf>, is_first: bool) -> Result<()> {
    let household = household(tx)?;
    let kept = household.root.clone().filter(|_| is_first).or(root);
    if kept == household.root { Ok(()) } else { put_household(tx, &Household { root: kept, ..household }) }
}

pub fn root(db: &Db, app: &App) -> Result<Root> {
    let chosen = household(db)?.root;
    let custom = chosen.is_some();
    let path = chosen.unwrap_or_else(|| app.dir.join("agent-workspaces"));
    Ok(Root { path: path.to_string_lossy().into_owned(), custom })
}
