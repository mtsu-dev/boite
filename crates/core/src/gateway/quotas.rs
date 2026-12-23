//! How much of their plans the accounts of the gateway have used. Only Douane says it.

mod decode;

use super::{Address, address};
use crate::{
    App,
    error::Result,
    limits::{self, Haste},
    store::{Db, Tx},
};
use api::{
    Time,
    accounts::{Limits, Quota, QuotaGateway, QuotaStatus},
    gateway::{EntryStatus, Pool, PoolEntry, PoolStatus, Pools, PoolsUpdated},
    settings::ProxyKind,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const DOCUMENT: &str = "gateway.quotas";
/// Its last answer, and whose it is.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    route: String,
    asked: Option<Time>,
    pools: Pools,
}

fn last(db: &Db, to: &Address) -> Result<Kept> {
    let route = to.route();
    let kept: Kept = db.document(DOCUMENT)?;
    let pools = Pools { status: PoolStatus::Unavailable, ..Pools::default() };
    Ok(if kept.route == route { kept } else { Kept { route, pools, asked: None } })
}

/// It started again: what it said before is asked again.
pub fn forget(tx: &mut Tx) -> Result<()> {
    tx.put_document(DOCUMENT, &Kept::default())
}

/// What it said last, without asking.
pub fn kept(db: &Db) -> Result<Pools> {
    Ok(match address(db)? {
        Some(to) if to.kind == ProxyKind::Douane => last(db, &to)?.pools,
        Some(_) => Pools { status: PoolStatus::Unsupported, ..Pools::default() },
        None => Pools::default(),
    })
}

/// Asks again if its last answer is old enough. Gives nothing when no gateway can say.
pub async fn read(app: &'static App, haste: Haste) -> Result<Option<Pools>> {
    let to = app.read(|view| address(view))?.filter(|to| to.kind == ProxyKind::Douane);
    let Some(to) = to else { return Ok(None) };
    let find = async {
        let kept = app.read(|view| last(view, &to))?;
        if !haste.is_due(kept.asked, kept.pools.error.is_some(), Time::now()) {
            return Ok(kept.pools);
        }
        let path = if haste == Haste::Look { "quotas" } else { "quotas?refresh=1" };
        let found = to.get(path, "quotas").await;
        app.write(|tx| keep(tx, &to, found))
    };
    // Whoever asks again is not served by a look that began before.
    app.pools.get(format!("{} {}", to.route(), haste == Haste::Look), find).await.map(Some)
}

fn keep(tx: &mut Tx, to: &Address, found: Result<Option<Value>>) -> Result<Pools> {
    let kept = last(tx, to)?;
    if address(tx)?.is_none_or(|now| now.route() != kept.route) {
        return Ok(kept.pools);
    }
    let checked_at = Some(tx.now);
    let pools = match found {
        Ok(Some(said)) if !said["providers"].is_array() => Pools {
            status: PoolStatus::Unavailable,
            error: Some("Douane quotas expected an object with a providers array.".into()),
            ..kept.pools
        },
        Ok(Some(said)) => {
            let providers = decode::pools(&said, &|text| tx.moment(text));
            let providers = decode::with_what_was_known(providers, &kept.pools.providers);
            let updated_at = said["updated_at"].as_str().and_then(|text| tx.moment(text));
            Pools { status: PoolStatus::Ready, providers, updated_at, checked_at, error: None }
        }
        // An older one, which has no such page.
        Ok(None) => Pools { status: PoolStatus::Unsupported, ..Pools::default() },
        Err(error) => Pools { status: PoolStatus::Unavailable, error: Some(error.problem().message), ..kept.pools },
    };
    tx.put_document(DOCUMENT, &Kept { route: kept.route, asked: checked_at, pools: pools.clone() })?;
    tx.emit(&PoolsUpdated(pools.clone()));
    limits::tell(tx)?;
    Ok(pools)
}

/// The rows of its accounts among the limits, while they pay for what the agents of this machine do.
pub fn rows(db: &Db) -> Result<Option<Vec<Quota>>> {
    if address(db)?.is_none_or(|to| to.kind != ProxyKind::Douane) {
        return Ok(None);
    }
    let pools = kept(db)?;
    let rows = pools.providers.iter().flat_map(|pool| pool.entries.iter().map(|entry| row(&pools, pool, entry)));
    Ok(Some(rows.collect()))
}

fn row(pools: &Pools, pool: &Pool, entry: &PoolEntry) -> Quota {
    let own =
        entry.error.clone().or_else(|| entry.status_reason.clone().filter(|_| entry.status == EntryStatus::Error));
    let is_down = pools.status == PoolStatus::Unavailable;
    let error = if is_down { pools.error.clone() } else { own };
    let is_ready = !is_down && error.is_none() && entry.status != EntryStatus::Error;
    Quota {
        account_id: format!("proxy:{}:{}", pool.provider_id, entry.id),
        provider_id: pool.provider_id.clone(),
        provider_name: pool.name.clone(),
        label: entry.label.clone(),
        enabled: true,
        status: if is_ready { QuotaStatus::Ready } else { QuotaStatus::Unavailable },
        source: None,
        checked_at: entry.updated_at.or(pools.checked_at),
        error,
        limits: Limits { windows: entry.windows.clone(), ..Limits::default() },
        gateway: Some(QuotaGateway {
            kind: ProxyKind::Douane,
            entry_id: entry.id.clone(),
            display: pool.display,
            plan: entry.plan.clone(),
            accounts: entry.accounts,
            status: entry.status,
            status_reason: entry.status_reason.clone(),
            retry_at: entry.retry_at.clone(),
            credits: entry.credits.clone(),
        }),
        alerts: None,
    }
}
