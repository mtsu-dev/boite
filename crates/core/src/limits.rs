//! How much of its plan each account has used, as its agent says while it works. Nobody goes to ask yet.

use crate::{
    App,
    error::Result,
    router::Routes,
    store::{Db, Tx},
};
use api::{
    AccountId, Time,
    accounts::{Account, Limits, Observation, Quota, QuotaStatus, Quotas, QuotasUpdated},
};
use serde::{Deserialize, Serialize};

/// The protocols whose agents say it.
const TELL: [&str; 3] = ["claude-sdk", "codex-appserver", "muse"];

#[derive(Default, Serialize, Deserialize)]
struct Seen {
    limits: Limits,
    at: Time,
}

pub fn document(account: AccountId) -> String {
    format!("limits:{account}")
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Quotas>(|view, _| all(view, view.app));
}

/// An agent says how far an account is. It may name only the windows that moved.
pub fn heard(tx: &mut Tx, account: AccountId, limits: Limits) -> Result<()> {
    let mut seen: Seen = tx.document(&document(account))?;
    let before = seen.limits.clone();
    for window in limits.windows {
        match seen.limits.windows.iter_mut().find(|known| known.id == window.id) {
            Some(known) => *known = window,
            None => seen.limits.windows.push(window),
        }
    }
    // It says so with every answer, and it is worth a line of the journal only when it moved.
    if seen.limits != before {
        seen.at = tx.now;
        tx.put_document(&document(account), &seen)?;
        let all = all(tx, tx.app)?;
        tx.emit(&QuotasUpdated(all));
    }
    Ok(())
}

fn all(db: &Db, app: &App) -> Result<Vec<Quota>> {
    db.rows::<Account>("ORDER BY rowid", [])?.into_iter().map(|account| quota(db, app, account)).collect()
}

fn quota(db: &Db, app: &App, account: Account) -> Result<Quota> {
    let seen: Option<Seen> = db.document(&document(account.id))?;
    let provider = app.providers.get(&account.provider_id).ok();
    let tells = provider.as_ref().is_some_and(|provider| TELL.contains(&&*provider.speaks));
    Ok(Quota {
        account_id: account.id,
        provider_name: provider.map_or_else(|| account.provider_id.clone(), |provider| provider.name.clone()),
        provider_id: account.provider_id,
        label: account.label,
        enabled: true,
        status: match &seen {
            Some(_) => QuotaStatus::Ready,
            None if tells => QuotaStatus::Unavailable,
            None => QuotaStatus::Unsupported,
        },
        source: seen.is_some().then_some(Observation::Observation),
        checked_at: seen.as_ref().map(|seen| seen.at),
        error: None,
        windows: seen.map(|seen| seen.limits.windows).unwrap_or_default(),
    })
}
