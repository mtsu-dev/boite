//! Who an account is, as its agent says. Files only tell that somebody signed in once: the agent also knows who, and
//! whether that still works. Two agents say so without a conversation, Claude Code and Codex.

use super::{connect, forget_refusal, look, outfit, tell_status};
use crate::{
    App,
    errand::{Errand, Said},
    error::{Error, Result, refuse},
    gateway,
    limits::codex::Talk,
    providers::{AuthKind, Provider},
    shared::{Shared, Turnstile},
    store::{Db, Tx},
};
use agents::Session;
use api::{
    AccountId,
    accounts::{Account, AccountStatus},
};
use host::Spec;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::time::timeout;

/// How long an agent has to answer.
const PATIENCE: Duration = Duration::from_secs(20);
/// The most that Claude Code says of itself, in bytes.
const MOST: usize = 64 << 10;

/// The questions that are being asked.
#[derive(Default)]
pub struct Checks {
    asked: Shared<AccountId, Account>,
    /// Two never run for one account, for they would write the same login.
    turns: Turnstile<AccountId>,
    /// Those that were asked about without anybody wanting to know. It happens once.
    tried: Mutex<HashSet<AccountId>>,
    /// How often an agent refused the login of each, since this core started.
    pub refusals: Mutex<HashMap<AccountId, u32>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Why {
    Asked,
    /// Somebody just signed in: whoever it is, it may be someone else than before.
    SignedIn,
    /// Nobody waits for it, so nobody hears of a failure.
    Unasked,
}

/// What an agent answered.
struct Known {
    status: AccountStatus,
    identity: Option<String>,
}

/// Asks who an account is, for somebody who wants to know. Those who ask meanwhile have the same answer.
pub async fn check(app: &'static App, id: AccountId) -> Result<Account> {
    app.checks.asked.get(id, ask(app, id, Why::Asked)).await
}

/// The same after a sign-in, for which no earlier question can answer.
pub async fn signed_in(app: &'static App, id: AccountId) -> Result<Account> {
    ask(app, id, Why::SignedIn).await
}

/// Finds out who the accounts are that nobody knows yet, one after the other. It begins once a client shows them, for
/// each starts its agent.
pub fn learn(app: &'static App) {
    host::task::spawn(async move {
        let unknown =
            |account: &Account| account.identity.is_none() && account.status != AccountStatus::Unauthenticated;
        let Ok(accounts) = app.read(|view| view.rows::<Account>("ORDER BY rowid", [])) else { return };
        let due: Vec<_> = {
            let mut tried = app.checks.tried.lock();
            accounts.iter().filter(|account| unknown(account) && tried.insert(account.id)).map(|one| one.id).collect()
        };
        for id in due {
            let is_due = app.read(|view| Ok(view.find::<Account>(id)?.is_some_and(|account| unknown(&account))));
            if is_due.unwrap_or(false) {
                // An account that is gone meanwhile, an agent that does not start: whoever asks will hear it.
                let _ = ask(app, id, Why::Unasked).await;
            }
        }
    });
}

/// Whether an agent can be asked who its account is. Behind a gateway it would answer for that one.
pub fn tells(db: &Db, provider: &Provider) -> Result<bool> {
    let can = matches!(&*provider.speaks, "codex-appserver" | "claude-sdk") && provider.is_on().is_ok();
    Ok(can && gateway::of(db, provider)?.is_none())
}

async fn ask(app: &'static App, id: AccountId, why: Why) -> Result<Account> {
    let _turn = app.checks.turns.lock(id).await;
    let refusals = || app.checks.refusals.lock().get(&id).copied().unwrap_or_default();
    let mut before = refusals();
    loop {
        let (account, provider, can) = app.read(|view| {
            let account = view.get::<Account>(id)?;
            let provider = app.providers.get(&account.provider_id)?;
            let can = tells(view, &provider)? && (why != Why::Unasked || provider.auth.kind != AuthKind::None);
            Ok((account, provider, can))
        })?;
        if !can {
            return if why == Why::Unasked { Ok(account) } else { app.write(|tx| look(tx, id, true)) };
        }
        // Nothing is known of an account whose agent is not there to say it.
        provider.installed()?;
        let said = match timeout(PATIENCE, answer(app, &account, &provider)).await {
            Ok(said) => said,
            Err(_) => Err(late(&provider)),
        };
        // Of a login that is new, only what is said after the agent took it counts.
        if why == Why::SignedIn {
            before = refusals();
        }
        let settled = app.write(|tx| {
            let now = tx.get::<Account>(id)?;
            // Another setup, or a gateway since: the answer is of something that is no more.
            if !Arc::ptr_eq(&app.providers.get(&now.provider_id)?, &provider) || !tells(tx, &provider)? {
                return Ok(None);
            }
            // A turn was refused meanwhile, which is newer.
            let is_old = refusals() != before;
            match &said {
                Ok(said) if !is_old => settle(tx, now, said, why).map(Some),
                Err(_) if !is_old && why != Why::Unasked => {
                    settle(tx, now, &Known { status: AccountStatus::Error, identity: None }, Why::Asked).map(Some)
                }
                _ => Ok(Some(now)),
            }
        })?;
        let Some(account) = settled else { continue };
        return match said {
            Err(error) if why != Why::Unasked => {
                refuse!(
                    { "says": "account-check", "why": error.problem().message, "accountId": id },
                    "connection check failed: {}",
                    error.problem().message
                )
            }
            _ => Ok(account),
        };
    }
}

fn settle(tx: &mut Tx, account: Account, said: &Known, why: Why) -> Result<Account> {
    let id = account.id;
    if said.status == AccountStatus::Ok {
        forget_refusal(tx, id)?;
    }
    let is_someone_else = said.identity.is_some() && said.identity != account.identity;
    if account.status != said.status || account.identity != said.identity {
        tell_status(&account, said.status);
        tx.edit(id, |account: &mut Account| {
            account.status = said.status;
            account.identity.clone_from(&said.identity);
        })?;
    }
    if is_someone_else || why == Why::SignedIn && said.status == AccountStatus::Ok {
        connect(tx, id, said.status)?;
    }
    tx.get(id)
}

fn late(provider: &Provider) -> Error {
    let seconds = PATIENCE.as_secs();
    Error::Refused(match &*provider.speaks {
        "claude-sdk" => format!("Claude did not check its connection within {seconds} seconds."),
        _ => format!("Codex did not verify the connection within {seconds} seconds."),
    })
}

async fn answer(app: &'static App, account: &Account, provider: &Provider) -> Result<Known> {
    if provider.speaks == "claude-sdk" { claude(app, account).await } else { codex(app, account).await }
}

async fn claude(app: &'static App, account: &Account) -> Result<Known> {
    let (_, session, env) = app.write(|tx| outfit(app, tx, account, Session::default()))?;
    let folder = account.isolation_dir.clone().unwrap_or_else(|| app.dir.to_string_lossy().into_owned());
    let args = session.args.into_iter().chain(["auth", "status", "--json"].map(String::from)).collect();
    let spec = Spec { program: session.program, args, env, cwd: folder, ..Spec::default() };
    let (mut errand, mut output) = (Errand::with(app, account.id, spec)?, String::new());
    loop {
        match errand.next().await {
            Said::Line(line) if output.len() + line.len() > MOST => {
                refuse!({ "says": "claude-status-large" }, "Claude returned too much connection output.")
            }
            Said::Line(line) => output += &line,
            Said::Complaint(_) => {}
            Said::Ended { .. } => break,
        }
    }
    let said: Value = serde_json::from_str(&output).unwrap_or_default();
    let Some(is_in) = said["loggedIn"].as_bool() else {
        refuse!(
            { "says": "claude-status-none" },
            "Claude did not return a connection status. Update Claude and retry."
        );
    };
    let email = said["email"].as_str().filter(|_| is_in);
    let status = if is_in { AccountStatus::Ok } else { AccountStatus::Unauthenticated };
    Ok(Known { status, identity: email.map(String::from) })
}

async fn codex(app: &'static App, account: &Account) -> Result<Known> {
    let mut codex = Talk::open(app, account).await?;
    let said = match codex.ask("account/read", json!({ "refreshToken": true })).await? {
        Ok(said) => said,
        Err(fault) => refuse!("{fault}"),
    };
    let is_in = !said["account"].is_null() || said["requiresOpenaiAuth"] == false;
    let status = if is_in { AccountStatus::Ok } else { AccountStatus::Unauthenticated };
    Ok(Known { status, identity: said["account"]["email"].as_str().map(String::from) })
}
