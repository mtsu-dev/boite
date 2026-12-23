//! How much of their plans the accounts of the gateway have used. Only Douane says it.

use super::{Address, address};
use crate::{
    App,
    error::Result,
    limits::{self, Haste},
    store::{Db, Tx},
    words,
};
use api::{
    Time,
    accounts::{Limits, Quota, QuotaGateway, QuotaStatus, Window},
    gateway::{Display, EntryStatus, Pool, PoolCredit, PoolEntry, PoolStatus, Pools, PoolsUpdated},
    settings::ProxyKind,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const DOCUMENT: &str = "gateway.quotas";
/// What a gateway can have of each before the rest is left out.
const POOLS: usize = 32;
const ENTRIES: usize = 1024;
const LINES: usize = 16;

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
        let found = to.get(path, "say how much of its plans is used").await;
        app.write(|tx| keep(tx, &to, found))
    };
    app.pools.get(to.route(), find).await.map(Some)
}

fn keep(tx: &mut Tx, to: &Address, found: Result<Option<Value>>) -> Result<Pools> {
    let kept = last(tx, to)?;
    if address(tx)?.is_none_or(|now| now.route() != kept.route) {
        return Ok(kept.pools);
    }
    let checked_at = Some(tx.now);
    let pools = match found {
        Ok(Some(said)) => {
            let when = |value: &Value| value.as_str().and_then(|text| tx.moment(text));
            let rows = said["providers"].as_array().into_iter().flatten().take(POOLS);
            let providers = rows.filter_map(|row| pool(row, &kept.pools.providers, &when)).collect();
            let updated_at = when(&said["updated_at"]);
            Pools { status: PoolStatus::Ready, providers, updated_at, checked_at, error: None }
        }
        // An older one, which has no such page.
        Ok(None) => Pools { status: PoolStatus::Unsupported, checked_at, ..Pools::default() },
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

type When<'a> = &'a dyn Fn(&Value) -> Option<Time>;

fn word(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| words::start(text, 300))
}

fn pool(row: &Value, before: &[Pool], when: When) -> Option<Pool> {
    let provider_id = word(&row["provider"])?;
    let before = before.iter().find(|pool| pool.provider_id == provider_id);
    let known = before.map_or(&[][..], |pool| &pool.entries);
    let entries = row["entries"].as_array()?.iter().take(ENTRIES);
    Some(Pool {
        name: word(&row["name"]).unwrap_or_else(|| provider_id.clone()),
        display: if row["display"] == "average" { Display::Average } else { Display::Accounts },
        entries: entries.filter_map(|row| entry(row, known, when)).collect(),
        provider_id,
    })
}

fn entry(row: &Value, known: &[PoolEntry], when: When) -> Option<PoolEntry> {
    let id = word(&row["id"])?;
    let lines = |name: &str| row[name].as_array().into_iter().flatten().take(LINES);
    let mut status = EntryStatus::deserialize(&row["status"]).unwrap_or(EntryStatus::Error);
    let mut error = word(&row["error"]).or_else(|| word(&row["read_error"]));
    let mut status_reason = word(&row["status_reason"]);
    // An older gateway gives as an error that an account is used up.
    if error.as_deref().is_some_and(|error| error.ends_with("upstream quota exceeded")) {
        status_reason = status_reason.or(error.take());
        status = if status == EntryStatus::Error { EntryStatus::Cooldown } else { status };
    }
    let mut entry = PoolEntry {
        label: word(&row["label"]).unwrap_or_default(),
        plan: word(&row["plan"]),
        accounts: row["accounts"].as_u64().and_then(|count| count.try_into().ok()).unwrap_or(1),
        status,
        error,
        status_reason,
        retry_at: word(&row["retry_at"]),
        updated_at: when(&row["updated_at"]),
        windows: lines("windows").filter_map(|row| window(row, when)).collect(),
        credits: lines("credits").filter_map(|row| credit(row, when)).collect(),
        id,
    };
    // What it knew before it failed is old, not gone.
    if entry.error.is_some()
        && entry.windows.is_empty()
        && entry.credits.is_empty()
        && let Some(before) = known.iter().find(|before| before.id == entry.id)
    {
        (entry.windows, entry.credits) = (before.windows.clone(), before.credits.clone());
    }
    Some(entry)
}

fn window(row: &Value, when: When) -> Option<Window> {
    let used = row["used_percent"].as_f64().or_else(|| Some(100.0 - row["remaining_percent"].as_f64()?))?;
    let id = word(&row["id"])?;
    Some(Window {
        label: word(&row["label"]).unwrap_or_else(|| id.clone()),
        id,
        used_percent: used.clamp(0.0, 100.0),
        resets_at: when(&row["reset_at"]),
        primary: (row["primary"] == true).then_some(true),
        outside_percent: row["outside_percent"].as_f64().map(|share| share.clamp(0.0, 100.0)),
    })
}

fn credit(row: &Value, when: When) -> Option<PoolCredit> {
    let id = word(&row["id"])?;
    Some(PoolCredit {
        label: word(&row["label"]).unwrap_or_else(|| id.clone()),
        id,
        unit: word(&row["unit"]),
        remaining: row["remaining"].as_f64(),
        limit: row["limit"].as_f64(),
        used: row["used"].as_f64(),
        resets_at: when(&row["reset_at"]),
    })
}
