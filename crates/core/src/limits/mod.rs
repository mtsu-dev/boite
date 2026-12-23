//! How much of its plan each account has used: what its agent says while it works, and what its provider answers when
//! somebody looks.
//!
//! An account has one [`Reading`], whoever it comes from. The accounts of a [gateway](crate::gateway) are read as one,
//! and take the place of those of this machine while it serves its agents.

mod alerts;
mod antigravity;
mod claude;
mod codex;
mod grok;
mod reset;
pub mod room;

pub use alerts::{due, title};

use crate::{
    App,
    error::{Error, Result, log, refuse},
    gateway::{self, quotas},
    hub::{ClientId, Frame, To},
    policy,
    providers::Provider,
    router::{Ctx, Routes},
    shared::Shared,
    store::{Db, Document, Tx},
};
use api::{
    AccountId, Time,
    accounts::{
        Account, ConfigureQuota, ConfigureQuotaParams, Limits, Observation, Quota, QuotaProgress, QuotaStatus, Quotas,
        QuotasParams, QuotasUpdated, ResetQuota, SetAlert, Window,
    },
    policy::Rule,
};
use futures_util::future::try_join_all;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::Duration,
};
use tokio::{sync::Semaphore, time::timeout};

/// How long a reading is enough for whoever opens the page, and for whoever asks again.
const FRESH: Duration = Duration::from_secs(60);
const AGAIN: Duration = Duration::from_secs(10);
/// How long a provider that gave none is left alone, whoever asks.
const FAILED: Duration = Duration::from_secs(300);
const PATIENCE: Duration = Duration::from_secs(45);
/// How many accounts of a provider are read at the same time.
const TOGETHER: usize = 2;
/// The protocols whose agents say it.
const TELL: [&str; 3] = ["claude-sdk", "codex-appserver", "muse"];
/// The accounts whose owner does not want to know.
pub const OFF: &str = "limits.off";

/// The accounts that are being asked about.
pub type Asking = Shared<AccountId, ()>;

/// How much whoever asks wants an answer of now.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Haste {
    Look,
    Again,
    /// What is known was just proved wrong.
    Now,
}

impl Haste {
    /// Whether to ask again, after an answer or a failure of `asked`.
    pub fn is_due(self, asked: Option<Time>, failed: bool, now: Time) -> bool {
        let wait = match self {
            _ if failed => FAILED,
            Self::Look => FRESH,
            Self::Again => AGAIN,
            Self::Now => return true,
        };
        asked.is_none_or(|asked| now - asked >= wait)
    }
}

/// The last limits known of an account, which a failure leaves there.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Reading {
    limits: Limits,
    at: Option<Time>,
    /// Its agent said so, rather than its provider.
    heard: bool,
    /// When its provider was last asked, and what went wrong.
    asked: Option<Time>,
    error: Option<String>,
}

impl Document for Reading {
    const NAME: &'static str = "limits";
    type Id = AccountId;
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Quotas, _>(list);
    routes.write::<ConfigureQuota>(configure);
    routes.write::<SetAlert>(alerts::set);
    routes.call::<ResetQuota, _>(reset::reset);
}

/// The providers that can be asked.
#[derive(Clone, Copy)]
enum Source {
    Antigravity,
    Claude,
    Codex,
    Grok,
}

fn source(provider: &Provider, account: &Account) -> Option<Source> {
    match &*provider.id {
        "claude" => Some(Source::Claude),
        "codex" => Some(Source::Codex),
        "grok" => Some(Source::Grok),
        // Only a server in a folder of its own has its sign-in in a file.
        _ if account.isolation_dir.is_some() && provider.quirks.iter().any(|quirk| quirk == "antigravity") => {
            Some(Source::Antigravity)
        }
        _ => None,
    }
}

/// How much of a window is used, up to all of it.
fn window(id: &str, label: &str, used: f64, resets_at: Option<Time>) -> Window {
    let used_percent = used.clamp(0.0, 100.0);
    Window { id: id.into(), label: label.into(), used_percent, resets_at, primary: None, outside_percent: None }
}

async fn list(ctx: Ctx, asked: QuotasParams) -> Result<Vec<Quota>> {
    if asked.request_id.as_ref().is_some_and(|id| !(1..=128).contains(&id.len())) {
        let what = "quotas.list requestId must be a non-empty string of at most 128 characters";
        return Err(Error::Invalid(what.into()));
    }
    // A device does not hurry the providers of its owner.
    let haste = if asked.refresh && !ctx.caller.is_guest() { Haste::Again } else { Haste::Look };
    look(ctx.app, haste, asked.request_id.map(|id| (ctx.client, id))).await?;
    ctx.app.read(|view| all(view, view.app))
}

/// Reads again every plan whose reading is old enough. `listener` hears of each as it comes.
pub async fn look(app: &'static App, haste: Haste, listener: Option<(ClientId, String)>) -> Result<()> {
    if quotas::read(app, haste).await?.is_some() {
        return Ok(());
    }
    let mut rooms = HashMap::<String, Arc<Semaphore>>::new();
    let accounts = app.read(|view| view.rows::<Account>("ORDER BY rowid", []))?;
    let reads = accounts.into_iter().map(|account| {
        let room = rooms.entry(account.provider_id.clone()).or_insert_with(|| Arc::new(Semaphore::new(TOGETHER)));
        let (room, listener) = (room.clone(), listener.clone());
        async move {
            let _room = room.acquire().await;
            read(app, &account, haste).await?;
            if let Some((client, request_id)) = listener {
                let quota = app.read(|view| quota(view, app, account))?;
                let frame = Frame::event(&QuotaProgress { request_id, quota });
                app.hub.lock().send(To::Client(client), frame);
            }
            Ok(())
        }
    });
    try_join_all(reads).await.map(drop)
}

/// Asks the provider of an account, unless it was a moment ago. Whoever comes meanwhile has the same answer.
pub async fn read(app: &'static App, account: &Account, haste: Haste) -> Result<()> {
    let Ok(provider) = app.providers.get(&account.provider_id) else { return Ok(()) };
    let Some(source) = source(&provider, account) else { return Ok(()) };
    let find = async {
        let due = app.read(|view| {
            let kept = Reading::of(view, account.id)?;
            let is_ours = !is_off(view, account.id)? && !is_served(view, &provider)?;
            Ok(is_ours && haste.is_due(kept.asked, kept.error.is_some(), Time::now()))
        })?;
        if !due {
            return Ok(());
        }
        let ask = async {
            let limits = match source {
                Source::Antigravity => antigravity::ask(app, account).await?,
                Source::Claude => claude::ask(app, account).await?,
                Source::Codex => codex::ask(app, account).await?,
                Source::Grok => grok::ask(app, account).await?,
            };
            if limits.windows.is_empty() {
                refuse!("No subscription usage limits were returned. Retrying in five minutes.");
            }
            Ok(limits)
        };
        let late =
            || Error::Refused(format!("{} did not say its limits within {} s.", provider.name, PATIENCE.as_secs()));
        let found = timeout(PATIENCE, ask).await.map_err(|_| late()).flatten();
        app.write(|tx| keep(tx, account, found))
    };
    app.limits.get(account.id, find).await
}

fn keep(tx: &mut Tx, account: &Account, found: Result<Limits>) -> Result<()> {
    // It signed in as somebody else since, or is gone.
    let now = tx.find::<Account>(account.id)?;
    if now.is_none_or(|now| now.login_revision != account.login_revision) || is_off(tx, account.id)? {
        return Ok(());
    }
    let before = Reading::of(tx, account.id)?;
    let asked = Some(tx.now);
    let reading = match found {
        Ok(limits) => Reading { limits, at: asked, asked, ..Reading::default() },
        Err(error) => {
            log!("limits of {}: {error:?}", account.id);
            Reading { asked, error: Some(error.problem().message), ..before }
        }
    };
    reading.put(tx, account.id)?;
    tell(tx)
}

/// An agent says how far an account is. It may name only the windows that moved.
pub fn heard(tx: &mut Tx, account: AccountId, limits: Limits) -> Result<()> {
    if is_off(tx, account)? {
        return Ok(());
    }
    let mut reading = Reading::of(tx, account)?;
    let before = reading.limits.clone();
    for window in limits.windows {
        match reading.limits.windows.iter_mut().find(|known| known.id == window.id) {
            Some(known) => *known = window,
            None => reading.limits.windows.push(window),
        }
    }
    // It says so with every answer, and it is worth a line of the journal only when it moved.
    if reading.limits != before || reading.error.is_some() {
        (reading.at, reading.heard, reading.error) = (Some(tx.now), true, None);
        reading.put(tx, account)?;
        tell(tx)?;
    }
    Ok(())
}

/// What is known of an account is no longer so: somebody else signed in, or, with `gone`, nobody will.
pub fn forget(tx: &mut Tx, account: AccountId, gone: bool) -> Result<()> {
    Reading::forget(tx, account)?;
    alerts::forget(tx, &account.to_string(), gone)
}

/// Every plan as it is known now, for whoever shows them, and an alert for those that fell far enough.
pub fn tell(tx: &mut Tx) -> Result<()> {
    let all = all(tx, tx.app)?;
    alerts::review(tx, &all)?;
    tx.emit(&QuotasUpdated(all));
    Ok(())
}

fn configure(tx: &mut Tx, ConfigureQuotaParams { account_id, enabled }: ConfigureQuotaParams) -> Result<Vec<Quota>> {
    let account = tx.get::<Account>(account_id)?;
    if source(&*tx.app.providers.get(&account.provider_id)?, &account).is_none() {
        refuse!("{} does not say how much of its plan is used.", account.label);
    }
    let mut off: BTreeSet<AccountId> = tx.document(OFF)?;
    let is_new = if enabled { off.remove(&account_id) } else { off.insert(account_id) };
    if is_new {
        tx.put_document(OFF, &off)?;
        forget(tx, account_id, false)?;
        tell(tx)?;
    }
    all(tx, tx.app)
}

/// The accounts of a gateway pay for what its agent does, and this one for nothing.
fn is_served(db: &Db, provider: &Provider) -> Result<bool> {
    Ok(gateway::of(db, provider)?.is_some_and(|gateway| gateway.pays()))
}

/// Whether nobody asks how far the plan of an account is.
fn is_off(db: &Db, account: AccountId) -> Result<bool> {
    Ok(policy::forbids(Rule::QuotaReads) || is_unwanted(db, account)?)
}

fn is_unwanted(db: &Db, account: AccountId) -> Result<bool> {
    Ok(db.document::<BTreeSet<AccountId>>(OFF)?.contains(&account))
}

/// Every account as it was last read.
pub fn all(db: &Db, app: &App) -> Result<Vec<Quota>> {
    let mut rows = match quotas::rows(db)? {
        Some(rows) => rows,
        None => {
            let accounts = db.rows::<Account>("ORDER BY rowid", [])?;
            accounts.into_iter().map(|account| quota(db, app, account)).collect::<Result<_>>()?
        }
    };
    alerts::show(db, &mut rows)?;
    Ok(rows)
}

fn quota(db: &Db, app: &App, account: Account) -> Result<Quota> {
    let provider = app.providers.get(&account.provider_id).ok();
    let tells = provider
        .as_ref()
        .is_some_and(|provider| TELL.contains(&&*provider.speaks) || source(provider, &account).is_some());
    let is_served = provider.as_ref().map_or(Ok(false), |provider| is_served(db, provider))?;
    let is_unwanted = is_unwanted(db, account.id)?;
    let forbidden = policy::check(Rule::QuotaReads).err().filter(|_| tells && !is_unwanted);
    let kept = match &forbidden {
        _ if is_served => Reading::default(),
        Some(error) => Reading { error: Some(error.problem().message), ..Reading::default() },
        None => Reading::of(db, account.id)?,
    };
    let status = match &kept {
        _ if is_served => QuotaStatus::Unsupported,
        _ if is_unwanted || forbidden.is_some() => QuotaStatus::Disabled,
        Reading { error: Some(_), .. } => QuotaStatus::Unavailable,
        Reading { at: Some(_), .. } => QuotaStatus::Ready,
        _ if tells => QuotaStatus::Unavailable,
        _ => QuotaStatus::Unsupported,
    };
    Ok(Quota {
        account_id: account.id.to_string(),
        provider_name: provider.map_or_else(|| account.provider_id.clone(), |provider| provider.name.clone()),
        provider_id: account.provider_id,
        label: account.label,
        enabled: !is_unwanted,
        status,
        source: (status == QuotaStatus::Ready && kept.heard).then_some(Observation::Observation),
        checked_at: kept.at,
        error: kept.error,
        limits: kept.limits,
        gateway: None,
        alerts: None,
    })
}
