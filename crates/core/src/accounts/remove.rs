//! Taking an account away, with its login and all that is known of it.

use super::{REMOVED, folder, forget_refusal, linked, logins};
use crate::{
    error::{Result, refuse},
    limits, mochis,
    providers::{self, models},
    router::Ctx,
    store::{Db, Tx},
    turns,
};
use api::{
    AccountId, DONE, Done,
    accounts::{Account, Named, Removed},
};
use host::task::spawn_blocking;
use std::{collections::BTreeSet, path::Path};

/// The account goes with its login. Its conversations stay, and wait for another.
pub async fn remove(ctx: Ctx, Named { account_id: id }: Named) -> Result<Done> {
    let app = ctx.app;
    app.read(|view| removable(view, id))?;
    logins::cancel(app, id).await?;
    let _left = app.errands.clear(id).await;
    let is_linked = app.write(|tx| {
        // Something may have begun meanwhile.
        let account = removable(tx, id)?;
        let is_linked = linked::is_it(&account);
        if is_linked {
            linked::keep(tx, None)?;
        } else if account.isolation_dir.is_none() {
            let mut removed: BTreeSet<String> = tx.document(REMOVED)?;
            removed.insert(account.provider_id.clone());
            tx.put_document(REMOVED, &removed)?;
        }
        forget(tx, &account)?;
        // An idle agent still has the login.
        turns::let_go(tx, "accountId", &id.to_string())?;
        Ok(is_linked)
    })?;
    if is_linked {
        spawn_blocking(move || providers::reload(app)).await??;
    }
    // Never what the row says: a folder of ours, or none. The folders it shares are links, which go alone.
    let folder = folder(app, id);
    let place = folder.display().to_string();
    if let Err(error) = spawn_blocking(move || host::remove_folder(&folder)).await? {
        refuse!(
            { "says": "account-folder-stays", "place": place, "error": error.to_string() },
            "The account is removed, but {place} could not be deleted: {error}"
        );
    }
    Ok(DONE)
}

/// Only an account that nothing runs on can go.
fn removable(db: &Db, id: AccountId) -> Result<Account> {
    let account = db.get::<Account>(id)?;
    if mochis::uses(db, id)? {
        refuse!(
            { "says": "account-of-mochi", "accountId": id },
            "this account is used by a mochi; choose another account in its settings first"
        );
    }
    let busy = "SELECT 1 FROM turns WHERE (status = 'queued' OR status = 'running')
                AND data ->> '$.execution.accountId' = ?1 LIMIT 1";
    if db.one::<i64>(busy, [id])?.is_some() {
        refuse!(
            { "says": "account-at-work", "accountId": id },
            "this account is running a turn; stop it or wait for it before removing the account"
        );
    }
    Ok(account)
}

/// One that a person removed in the Boite before this one, and its login with it. What needs it here keeps its name.
pub fn gone(tx: &mut Tx, id: AccountId) -> Result<()> {
    removable(tx, id).map_or(Ok(()), |account| forget(tx, &account))
}

/// Takes an account and all that is known of it out of the journal.
pub fn forget(tx: &mut Tx, account: &Account) -> Result<()> {
    let account_id = account.id;
    tx.remove::<Account>(account_id)?;
    if let Some(home) = &account.isolation_dir {
        tx.app.missed.lock().remove(Path::new(home));
    }
    tx.app.checks.refusals.lock().remove(&account_id);
    forget_refusal(tx, account_id)?;
    limits::forget(tx, account_id, true)?;
    models::forget(tx, account_id)?;
    mochis::revoke(tx, account_id)?;
    tx.emit(&Removed { account_id });
    Ok(())
}
