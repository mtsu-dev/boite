//! Has the windows of a plan emptied before their time, with one of the resets its owner has in reserve.
//!
//! It cannot be taken back, so an attempt has a name that is written down before it is made. One whose end nobody
//! saw is made again under that name, which spends nothing twice.

use super::{Haste, PATIENCE, Source, claude, codex, quota, read, source};
use crate::{
    App, accounts,
    error::{Error, Result, refuse},
    router::Ctx,
    store::Document,
    token, turns, web,
};
use agents::codex::next_reset;
use api::{
    AccountId,
    accounts::{Account, QuotaReset, ResetOutcome, ResetQuotaParams},
};
use hyper::{Request, header::CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, path::Path};
use tokio::time::timeout;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Attempt {
    name: String,
    /// The reset it spends.
    credit: Option<String>,
}

impl Document for Attempt {
    const NAME: &'static str = "limits.reset";
    type Id = AccountId;
}

pub async fn reset(ctx: Ctx, ResetQuotaParams { account_id, confirmed }: ResetQuotaParams) -> Result<QuotaReset> {
    let app = ctx.app;
    if !confirmed {
        return Err(Error::Wrong(
            "quotas.reset confirmed: expected true".into(),
            json!({ "field": "confirmed", "expected": true }),
        ));
    }
    let account = app.read(|view| view.get::<Account>(account_id))?;
    let provider = app.providers.get(&account.provider_id)?;
    let is_claude = match source(&provider, &account) {
        Some(Source::Claude) => true,
        Some(Source::Codex) => false,
        Some(Source::Antigravity | Source::Grok) | None => refuse!("{} has no reset in reserve.", provider.name),
    };
    let _alone = app.repositories.lock(accounts::home(app, &account)?).await;
    let attempt = app.write(|tx| {
        let mut attempt = Attempt::of(tx, account_id)?;
        if attempt.name.is_empty() {
            attempt.name = token::new();
            attempt.put(tx, account_id)?;
        }
        Ok(attempt)
    })?;
    let spend = async {
        if is_claude { spend_claude(app, &account, attempt).await } else { spend_codex(app, &account, attempt).await }
    };
    let unsure = || {
        Error::Refused(format!("{} did not confirm the reset. Look at the limits before you try again.", provider.name))
    };
    let outcome = timeout(PATIENCE, spend).await.map_err(|_| unsure())??;
    app.write(|tx| Attempt::forget(tx, account_id))?;
    read(app, &account, Haste::Now).await?;
    if outcome == ResetOutcome::Reset {
        app.write(|tx| turns::freed(tx, account_id))?;
    }
    Ok(QuotaReset { outcome, quota: app.read(|view| quota(view, app, account))? })
}

/// Which reset the attempt spends, for good.
fn choose(app: &'static App, account: &Account, attempt: &mut Attempt, credit: &Value) -> Result<String> {
    let Some(credit) = credit.as_str() else { refuse!("The reset in reserve has no name.") };
    attempt.credit = Some(credit.into());
    app.write(|tx| attempt.put(tx, account.id))?;
    Ok(credit.into())
}

async fn spend_claude(app: &'static App, account: &Account, mut attempt: Attempt) -> Result<ResetOutcome> {
    if claude::version(app, account).is_none() {
        refuse!("Check the installed Claude version in Providers before using a reset.");
    }
    let grant = match attempt.credit.clone() {
        Some(grant) => grant,
        None => {
            let said = claude::read(app, account).await?;
            // The first to be lost.
            let next = claude::grants(&said).min_by_key(|grant| grant["ends_at"].as_str().unwrap_or("~").to_string());
            let Some(next) = next else { return Ok(ResetOutcome::NoCredit) };
            if next["usable_now"] == false {
                return Ok(ResetOutcome::NothingToReset);
            }
            choose(app, account, &mut attempt, &next["id"])?
        }
    };
    let home = accounts::home(app, account)?;
    // The person's own Claude Code keeps it beside its folder.
    let beside = home.parent().map(|parent| parent.join(".claude.json")).filter(|_| account.isolation_dir.is_none());
    let state = beside.into_iter().chain([home.join(".claude.json")]).find_map(|file| read_json(&file));
    let state = state.unwrap_or_default();
    let organization = state["oauthAccount"]["organizationUuid"].as_str().unwrap_or_default();
    if organization.is_empty() || !organization.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        refuse!("This Claude account does not say its organization. Connect it again in Providers.");
    }
    let to = format!("{}/organizations/{organization}/reset_rate_limits", claude::API);
    let body = json!({ "program": claude::PROGRAM, "grant_id": grant, "request_id": attempt.name });
    let request = claude::sign(app, account, Request::post(to))?.header(CONTENT_TYPE, "application/json");
    let answer = web::send(request.body(serde_json::to_vec(&body)?)?).await?;
    let said: Value = serde_json::from_slice(answer.body()).unwrap_or_default();
    match said["result"].as_str().filter(|_| answer.status().is_success()) {
        Some("reset") => Ok(ResetOutcome::Reset),
        Some("not_limited") => Ok(ResetOutcome::NothingToReset),
        Some("already_used") => Ok(ResetOutcome::AlreadyRedeemed),
        Some("ineligible" | "cooldown") => Ok(ResetOutcome::NoCredit),
        _ => refuse!("Claude did not confirm the reset. Look at the limits before you try again."),
    }
}

fn read_json(file: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

async fn spend_codex(app: &'static App, account: &Account, mut attempt: Attempt) -> Result<ResetOutcome> {
    let mut codex = codex::Talk::open(app, account).await?;
    let credit = match attempt.credit.clone() {
        Some(credit) => credit,
        None => {
            let said = codex.ask("account/rateLimits/read", json!({})).await?;
            let Some(next) = next_reset(&said) else { return Ok(ResetOutcome::NoCredit) };
            choose(app, account, &mut attempt, &next["id"])?
        }
    };
    let spend = json!({ "idempotencyKey": attempt.name, "creditId": credit });
    let said = codex.ask("account/rateLimitResetCredit/consume", spend).await?;
    match ResetOutcome::deserialize(&said["outcome"]) {
        Ok(outcome) => Ok(outcome),
        Err(_) => refuse!("Codex did not confirm the reset. Look at the limits before you try again."),
    }
}
