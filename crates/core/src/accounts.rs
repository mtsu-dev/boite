//! Accounts: the logins of each provider.

use crate::{
    error::Result,
    router::Routes,
    store::{Row, Tx},
};
use api::{
    AccountId,
    accounts::{Account, AccountStatus, List, Updated},
};

impl Row for Account {
    const TABLE: &'static str = "accounts";
    const NAME: &'static str = "account";
    type Id = AccountId;

    fn id(&self) -> AccountId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.emit(&Updated(self.clone()));
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(|view, _| view.rows("ORDER BY rowid", []));
}

/// Every agent this machine has comes with the login it already uses.
pub fn seed(tx: &mut Tx) -> Result<()> {
    for provider in tx.app.providers.available() {
        if tx.one::<String>("SELECT id FROM accounts WHERE provider = ?1", [&provider.id])?.is_none() {
            tx.put(&Account {
                id: AccountId::new(),
                provider_id: provider.id.clone(),
                label: "Default".into(),
                isolation_dir: None,
                status: AccountStatus::Ok,
                identity: None,
                created_at: tx.now,
            })?;
        }
    }
    Ok(())
}
