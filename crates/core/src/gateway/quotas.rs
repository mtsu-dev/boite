//! How much of their plans the accounts of the gateway have used. Only Douane says it.

mod ask;
mod said;

use super::{Address, MUSE, address};
use crate::{
    App, accounts,
    error::{Result, refuse},
    limits::{self, FRESH, Haste},
    shared::{Shared, Turnstile},
    store::{Db, Tx, View},
    turns,
};
use api::{
    Time,
    accounts::{Limits, Quota, QuotaGateway, QuotaStatus},
    gateway::{EntryStatus, LogoImage, LogoParams, Pool, PoolEntry, PoolStatus, Pools, PoolsUpdated},
    settings::ProxyKind,
};
use said::Reader;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const DOCUMENT: &str = "gateway.quotas";
/// The images its pools name. They have a place of their own, for the rest is read at each turn of an agent.
const LOGOS: &str = "gateway.logos";

/// The readings under way: one for those who look, and one for those who asked for a new one, which comes after.
#[derive(Default)]
pub struct Asking {
    answers: Shared<(String, bool), Pools>,
    turns: Turnstile<String>,
}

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

/// The image that a pool of its last answer names.
pub fn logo(view: &View, LogoParams { version }: LogoParams) -> Result<LogoImage> {
    let is_named = kept(view)?.providers.iter().any(|pool| pool.logo.as_ref() == Some(&version));
    let mut logos: BTreeMap<String, LogoImage> = view.document(LOGOS)?;
    let Some(image) = logos.remove(&version).filter(|_| is_named) else {
        refuse!(
            { "field": "version", "version": version, "expected": "a logo that subscriptionProxy.quotas names" },
            "subscriptionProxy.logo: the gateway gives none of its quotas this logo now; read subscriptionProxy.quotas again"
        );
    };
    Ok(image)
}

/// Whether it said that a plan of Meta pays for Muse there.
pub(super) fn has_muse(db: &Db) -> Result<bool> {
    Ok(kept(db)?.native_muse == Some(true))
}

/// Asks again if its last answer is old enough, or if whoever asks wants a new one. Gives nothing when no gateway can
/// say.
pub async fn read(app: &'static App, haste: Haste) -> Result<Option<Pools>> {
    let to = app.read(|view| address(view))?.filter(|to| to.kind == ProxyKind::Douane);
    let Some(to) = to else { return Ok(None) };
    let refresh = haste != Haste::Look;
    let find = async {
        let _turn = app.pools.turns.lock(to.route()).await;
        let kept = app.read(|view| last(view, &to))?;
        if !refresh && kept.asked.is_some_and(|asked| Time::now() - asked < FRESH) {
            return Ok(kept.pools);
        }
        let found = match ask::ask(&to, refresh).await {
            Ok(Some(said)) => {
                let is_muse = has_meta(&said) && ask::serves_muse(&to).await;
                Ok(Some((said, is_muse)))
            }
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        app.write(|tx| keep(tx, &to, found))
    };
    app.pools.answers.get((to.route(), refresh), find).await.map(Some)
}

/// Whether some account of Meta there can be used.
fn has_meta(said: &Value) -> bool {
    let mut pools = said["providers"].as_array().into_iter().flatten().filter(|pool| pool["provider"] == "meta");
    pools.any(|pool| pool["entries"].as_array().into_iter().flatten().any(|entry| entry["status"] != "disabled"))
}

fn keep(tx: &mut Tx, to: &Address, found: Result<Option<(Value, bool)>>) -> Result<Pools> {
    let kept = last(tx, to)?;
    if address(tx)?.is_none_or(|now| now.route() != kept.route) {
        return Ok(kept.pools);
    }
    if let Ok(found) = &found {
        let logos = found.as_ref().map(|(said, _)| said::logos(said)).unwrap_or_default();
        if logos != tx.document(LOGOS)? {
            tx.put_document(LOGOS, &logos)?;
        }
    }
    let is_whole = matches!(found, Ok(Some(_)));
    let pools = match found {
        Ok(Some((said, is_muse))) => {
            let (moment, app) = (|text: &str| tx.moment(text), tx.app);
            let name = |id: &str| app.providers.get(id).ok().map(|provider| provider.name.clone());
            let reader = Reader { moment: &moment, name: &name };
            Pools {
                status: PoolStatus::Ready,
                providers: reader.pools(&said, &kept.pools.providers),
                native_muse: has_meta(&said).then_some(is_muse),
                updated_at: reader.when(&said["updated_at"]),
                checked_at: Some(tx.now),
                error: None,
            }
        }
        // An older one, which has no such page.
        Ok(None) => Pools { status: PoolStatus::Unsupported, ..Pools::default() },
        Err(error) => Pools { status: PoolStatus::Unavailable, error: Some(error.problem().message), ..kept.pools },
    };
    let had_muse = kept.pools.native_muse == Some(true);
    tx.put_document(DOCUMENT, &Kept { route: kept.route, asked: Some(tx.now), pools })?;
    if has_muse(tx)? != had_muse {
        accounts::review(tx, |provider| provider.id == MUSE)?;
    }
    if is_whole {
        turns::reviewed(tx, None)?;
    }
    tell(tx)
}

/// What is known of it now, for all who show it.
pub fn tell(tx: &mut Tx) -> Result<Pools> {
    let pools = kept(tx)?;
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
    let own = entry
        .error
        .clone()
        .or_else(|| entry.status_reason.clone().flatten().filter(|_| entry.status == EntryStatus::Error));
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
        said: None,
        limits: Limits { windows: entry.windows.clone(), ..Limits::default() },
        gateway: Some(QuotaGateway {
            kind: ProxyKind::Douane,
            entry_id: entry.id.clone(),
            logo: pool.logo.clone(),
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
