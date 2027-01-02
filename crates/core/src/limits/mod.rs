//! How much of its plan each account has used: what its agent says while it works, and what its provider answers when
//! somebody looks.
//!
//! An account has one [`Reading`], whoever it comes from. The accounts of a [gateway](crate::gateway) are read as one,
//! and take the place of those of this machine while it serves its agents.

pub mod alerts;
mod antigravity;
mod claude;
pub mod codex;
mod grok;
mod length;
mod opencode;
mod page;
pub mod reset;
pub mod room;

pub use alerts::due;

use crate::{
    App,
    error::{Error, Result, refuse},
    gateway::{self, quotas},
    hub::{ClientId, Frame, To},
    logs::story,
    policy,
    providers::Provider,
    router::{Caller, Ctx, Routes},
    shared::{Shared, Turnstile},
    store::{Db, Document, Tx},
    turns,
};
use api::{
    AccountId, Method, Time,
    accounts::{
        Account, ConfigureQuota, ConfigureQuotaParams, CreditKind, Credits, Limits, Observation, Quota, QuotaProgress,
        QuotaStatus, Quotas, QuotasParams, QuotasUpdated, ResetOutcome, ResetQuota, SetAlert, Window,
    },
    logs::Level,
    policy::Rule,
};
use futures_util::future::try_join_all;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    env,
    sync::Arc,
    time::Duration,
};
use tokio::{sync::Semaphore, time::timeout};

/// How long a reading is enough for whoever opens the page, and for whoever asks again.
pub const FRESH: Duration = Duration::from_secs(60);
const AGAIN: Duration = Duration::from_secs(10);
/// How long a provider that gave none is left alone, whoever asks.
const FAILED: Duration = Duration::from_secs(300);
const PATIENCE: Duration = Duration::from_secs(45);
/// How many accounts of a provider are read at the same time.
const TOGETHER: usize = 2;
/// The accounts whose owner does not want to know.
pub const OFF: &str = "limits.off";

/// What is being asked of the providers.
#[derive(Default)]
pub struct Asking {
    /// The readings under way of an account and its login: one for those who look, and one for those who know that it
    /// moved, which comes after.
    accounts: Shared<(AccountId, Option<String>, bool), ()>,
    turns: Turnstile<(AccountId, Option<String>)>,
    /// By the folder of the login: two accounts can be of the same one.
    resets: Shared<String, ResetOutcome>,
    lent: antigravity::Lent,
}

/// How much whoever asks wants an answer of now.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Haste {
    Look,
    Again,
    /// What is known was just proved wrong.
    Now,
}

impl Haste {
    /// A device does not hurry the providers of its owner.
    pub fn of(caller: Caller, method: &str, refresh: bool) -> Result<Self> {
        if refresh && caller.is_guest() {
            refuse!(
                { "method": method, "principal": "device" },
                "{method}: paired devices read the last reading; refresh must be false or absent"
            );
        }
        Ok(if refresh { Self::Again } else { Self::Look })
    }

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
    said: Option<Value>,
}

impl Document for Reading {
    const NAME: &'static str = "limits";
    type Id = AccountId;
}

impl Reading {
    /// Its provider said nothing when it was last asked. A part of the limits counts, with what went wrong beside it.
    fn is_lost(&self) -> bool {
        self.error.is_some() && self.at != self.asked
    }
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Quotas, _>(list);
    routes.write::<ConfigureQuota>(configure);
    routes.write::<SetAlert>(alerts::set);
    routes.call::<ResetQuota, _>(reset::reset);
}

/// Who says how far an account is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Claude,
    Codex,
    Grok,
    OpenCode,
    OpenCode2,
    Antigravity,
    /// Its agent alone, while it works.
    Muse,
}

impl Source {
    /// Nobody asks for an agent that is turned off.
    fn of(provider: &Provider, account: &Account) -> Option<Self> {
        provider.is_on().ok()?;
        match &*provider.id {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "grok" => Some(Self::Grok),
            "opencode" => Some(Self::OpenCode),
            "opencode-v2" => Some(Self::OpenCode2),
            _ if provider.speaks == "muse" => Some(Self::Muse),
            _ if provider.is("antigravity") && account.isolation_dir.is_some() => Some(Self::Antigravity),
            _ => None,
        }
    }

    /// The limits, and what went wrong when that may hide others.
    async fn ask(self, app: &'static App, account: &Account) -> Result<(Limits, Option<Error>)> {
        let limits = match self {
            Self::Claude => claude::ask(app, account).await,
            Self::Codex => codex::ask(app, account).await,
            Self::Grok => grok::ask(app, account).await,
            Self::OpenCode | Self::OpenCode2 => opencode::ask(app, account, self == Self::OpenCode2).await,
            Self::Antigravity => return antigravity::ask(app, account).await,
            Self::Muse => Ok(Limits::default()),
        };
        limits.map(|limits| (limits, None))
    }
}

/// Whether an answer says anything of a plan.
fn is_something(limits: &Limits) -> bool {
    let is_paid =
        |credits: &Credits| matches!(credits.kind, CreditKind::Balance) || credits.enabled.unwrap_or_default();
    !limits.windows.is_empty()
        || limits.reset_credits.is_some()
        || limits.credits.as_ref().is_some_and(is_paid)
        || limits.scoped_windows.iter().flatten().any(|(_, windows)| !windows.is_empty())
}

/// A variable as the agent of an account has it.
fn variable(app: &App, account: &Account, name: &str) -> Result<Option<String>> {
    let env = app.providers.get(&account.provider_id)?.env(account.isolation_dir.as_deref());
    let own = env.into_iter().rev().find(|(known, _)| known == name).map(|(_, value)| value);
    Ok(own.unwrap_or_else(|| env::var(name).ok()).filter(|value| !value.is_empty()))
}

async fn list(ctx: Ctx, asked: QuotasParams) -> Result<Vec<Quota>> {
    if asked.request_id.as_ref().is_some_and(|id| !(1..=128).contains(&id.len())) {
        let expected = "a non-empty string of at most 128 characters";
        let data = json!({ "field": "requestId", "expected": expected });
        return Err(Error::Wrong(format!("quotas.list requestId must be {expected}"), data));
    }
    let haste = Haste::of(ctx.caller, Quotas::NAME, asked.refresh)?;
    look(ctx.app, haste, asked.request_id.map(|id| (ctx.client, id))).await?;
    ctx.app.read(|view| all(view, view.app))
}

/// Reads again every plan whose reading is old enough. `listener` hears of each as it comes.
pub async fn look(app: &'static App, haste: Haste, listener: Option<(ClientId, String)>) -> Result<()> {
    let tell = |quota: Quota| {
        if let Some((client, request_id)) = &listener {
            let frame = Frame::event(&QuotaProgress { request_id: request_id.clone(), quota });
            app.hub.lock().send(To::Client(*client), frame);
        }
    };
    if quotas::read(app, haste).await?.is_some() {
        app.read(|view| all(view, app))?.into_iter().for_each(tell);
        return Ok(());
    }
    let mut rooms = HashMap::<String, Arc<Semaphore>>::new();
    let accounts = app.read(|view| view.rows::<Account>("ORDER BY rowid", []))?;
    let reads = accounts.into_iter().map(|account| {
        let room = rooms.entry(account.provider_id.clone()).or_insert_with(|| Arc::new(Semaphore::new(TOGETHER)));
        let (room, tell) = (room.clone(), &tell);
        async move {
            let _room = room.acquire().await;
            read(app, &account, haste).await?;
            let mut rows = [app.read(|view| quota(view, app, account))?];
            app.read(|view| alerts::show(view, &mut rows))?;
            rows.into_iter().for_each(tell);
            Ok(())
        }
    });
    try_join_all(reads).await.map(drop)
}

/// Asks the provider of an account, unless it was a moment ago. Whoever comes meanwhile has the same answer.
pub async fn read(app: &'static App, account: &Account, haste: Haste) -> Result<()> {
    let Ok(provider) = app.providers.get(&account.provider_id) else { return Ok(()) };
    let Some(source) = Source::of(&provider, account).filter(|source| *source != Source::Muse) else { return Ok(()) };
    let login = account.login_revision.clone();
    let find = async {
        let _turn = app.limits.turns.lock((account.id, login.clone())).await;
        let due = app.read(|view| {
            let kept = Reading::of(view, account.id)?;
            let is_ours = !is_off(view, account.id)? && !is_served(view, &provider)?;
            let failed = if haste == Haste::Now { kept.is_lost() } else { kept.error.is_some() };
            Ok(is_ours && haste.is_due(kept.asked, failed, Time::now()))
        })?;
        if !due {
            return Ok(());
        }
        let ask = async {
            let found = source.ask(app, account).await?;
            if !is_something(&found.0) {
                refuse!(
                    { "says": "limits-none", "name": provider.name },
                    "No subscription usage limits were returned. Retrying in five minutes."
                );
            }
            Ok(found)
        };
        let late = || {
            let seconds = PATIENCE.as_secs();
            let said = json!({ "says": "limits-late", "name": provider.name, "seconds": seconds });
            Error::Because(format!("{} did not say its limits within {seconds} s.", provider.name), said)
        };
        let found = timeout(PATIENCE, ask).await.map_err(|_| late()).flatten();
        app.write(|tx| keep(tx, account, found))
    };
    app.limits.accounts.get((account.id, login.clone(), haste == Haste::Now), find).await
}

fn keep(tx: &mut Tx, account: &Account, found: Result<(Limits, Option<Error>)>) -> Result<()> {
    // It signed in as somebody else since, or is gone.
    let now = tx.find::<Account>(account.id)?;
    if now.is_none_or(|now| now.login_revision != account.login_revision) || is_off(tx, account.id)? {
        return Ok(());
    }
    let mut before = Reading::of(tx, account.id)?;
    let asked = Some(tx.now);
    let is_whole = matches!(found, Ok((_, None)));
    let (limits, failure) = found.unwrap_or_else(|error| (Limits::default(), Some(error)));
    let reading = match failure {
        None => Reading { limits, at: asked, asked, ..Reading::default() },
        Some(error) => {
            if !limits.windows.is_empty() {
                before.at = asked;
                merge(&mut before.limits.windows, limits.windows);
            }
            let message = format!("Reading the limits of account {} failed: {error:?}", account.id);
            let data = json!({ "accountId": account.id, "providerId": account.provider_id });
            story::told(Level::Warn, "quotas", "quota.read-failed", message, data);
            let said = error.said();
            Reading { asked, error: Some(error.problem().message), said, ..before }
        }
    };
    reading.put(tx, account.id)?;
    if is_whole {
        turns::reviewed(tx, Some(account.id))?;
    }
    tell(tx)
}

/// A window that is not said again stays as it was.
fn merge(known: &mut Vec<Window>, said: Vec<Window>) {
    for window in said {
        match known.iter_mut().find(|known| known.id == window.id) {
            Some(known) => *known = window,
            None => known.push(window),
        }
    }
}

/// An agent says how far an account is. It may name only the windows that moved.
pub fn heard(tx: &mut Tx, account: AccountId, limits: Limits) -> Result<()> {
    if is_off(tx, account)? {
        return Ok(());
    }
    let mut reading = Reading::of(tx, account)?;
    let before = reading.limits.clone();
    merge(&mut reading.limits.windows, limits.windows);
    // It says so with every answer, and it is worth a line of the journal only when it moved.
    if reading.limits != before || reading.error.is_some() {
        (reading.at, reading.heard, reading.error, reading.said) = (Some(tx.now), true, None, None);
        reading.put(tx, account)?;
        turns::reviewed(tx, Some(account))?;
        tell(tx)?;
    }
    Ok(())
}

/// What is known of an account is no longer so: somebody else signed in, or, with `gone`, nobody will.
pub fn forget(tx: &mut Tx, account: AccountId, gone: bool) -> Result<()> {
    Reading::forget(tx, account)?;
    alerts::forget(tx, &account.to_string(), gone)
}

/// It is worth asking again of an account, whatever went wrong a moment ago.
pub fn retry(tx: &mut Tx, account: AccountId) -> Result<()> {
    let kept = Reading::of(tx, account)?;
    if kept.error.is_some() { Reading { asked: None, ..kept }.put(tx, account) } else { Ok(()) }
}

/// Every plan as it is known now, for whoever shows them, and an alert for those that fell far enough.
pub fn tell(tx: &mut Tx) -> Result<()> {
    let all = all(tx, tx.app)?;
    alerts::review(tx, &all)?;
    tx.emit(&QuotasUpdated(all));
    Ok(())
}

fn configure(tx: &mut Tx, ConfigureQuotaParams { account_id, enabled }: ConfigureQuotaParams) -> Result<Vec<Quota>> {
    tx.get::<Account>(account_id)?;
    let mut off: BTreeSet<AccountId> = tx.document(OFF)?;
    let is_new = if enabled { off.remove(&account_id) } else { off.insert(account_id) };
    if is_new {
        tx.put_document(OFF, &off)?;
        forget(tx, account_id, false)?;
        tell(tx)?;
    }
    all(tx, tx.app)
}

/// The accounts of a gateway pay for what its agent does, and this one for nothing. OpenCode still has its own models
/// beside those of the gateway.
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
        Some(mut rows) => {
            rows.iter_mut().for_each(|row| length::fill(&mut row.limits.windows));
            rows
        }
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
    let source = provider.as_ref().and_then(|provider| Source::of(provider, &account));
    let kept = Reading::of(db, account.id)?;
    // An agent that nobody can ask may still say so while it works.
    let is_heard = kept.heard && provider.as_ref().is_some_and(|provider| provider.is_on().is_ok());
    let tells = source.is_some() || is_heard;
    let is_served = provider.as_ref().map_or(Ok(false), |provider| is_served(db, provider))?;
    let is_unwanted = is_unwanted(db, account.id)?;
    let forbidden = policy::check(Rule::QuotaReads).err().filter(|_| tells && !is_unwanted);
    let kept = match &forbidden {
        _ if is_served || !tells => Reading::default(),
        Some(error) => Reading { error: Some(error.problem().message), said: error.said(), ..Reading::default() },
        None => kept,
    };
    let mut kept = kept;
    length::fill(&mut kept.limits.windows);
    let status = match &kept {
        _ if is_served || !tells => QuotaStatus::Unsupported,
        _ if is_unwanted || forbidden.is_some() => QuotaStatus::Disabled,
        kept if kept.is_lost() => QuotaStatus::Unavailable,
        Reading { at: Some(_), .. } => QuotaStatus::Ready,
        _ => QuotaStatus::Unavailable,
    };
    let provider_name = match source {
        Some(Source::OpenCode | Source::OpenCode2) => "OpenCode Go".into(),
        _ => provider.map_or_else(|| account.provider_id.clone(), |provider| provider.name.clone()),
    };
    Ok(Quota {
        account_id: account.id.to_string(),
        provider_name,
        provider_id: account.provider_id,
        label: account.label,
        enabled: !is_unwanted,
        status,
        source: (status == QuotaStatus::Ready && kept.heard).then_some(Observation::Observation),
        checked_at: kept.at,
        error: kept.error,
        said: kept.said,
        limits: kept.limits,
        gateway: None,
        alerts: None,
    })
}
