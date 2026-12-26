//! Has the windows of a plan emptied before their time, with one of the resets its owner has in reserve.
//!
//! It cannot be taken back, so an attempt has a name that is written down before it is made. One whose end nobody
//! saw is made again under that name, which spends nothing twice.

use super::{Haste, PATIENCE, Source, claude, codex, is_unwanted, page, quota, read, retry};
use crate::{
    App, accounts,
    error::{Error, Result, refuse},
    router::Ctx,
    store::{Document, Tx},
    token, turns,
};
use agents::codex::{is_whole, next_reset};
use api::accounts::{Account, AccountStatus, QuotaReset, ResetOutcome, ResetQuotaParams};
use hyper::{Request, StatusCode, header::CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};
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
    /// The folder of the login: two accounts can be of the same one.
    type Id = String;
}

/// Names a login by its folder.
fn login(home: PathBuf) -> String {
    let folder = host::real(&home).unwrap_or(home);
    token::hash(folder.to_string_lossy().as_bytes())
}

/// The attempts of the Boite before this one that nobody knows the end of. Each goes on under its name, so that none
/// spends a second reset.
pub fn take_over(tx: &mut Tx, attempts: BTreeMap<String, Value>) -> Result<()> {
    for (login_of, attempt) in attempts {
        let Ok((_, home)) = serde_json::from_str::<(String, PathBuf)>(&login_of) else { continue };
        let name = attempt.as_str().or(attempt["requestId"].as_str()).unwrap_or_default();
        if !name.is_empty() {
            let credit = attempt["creditId"].as_str().map(Into::into);
            Attempt { name: name.into(), credit }.put(tx, login(home))?;
        }
    }
    Ok(())
}

/// Why none was spent, or why nobody knows.
enum Failed {
    /// None was, so the next attempt is another one.
    Settled(Error),
    Unsure(Error),
}

impl From<Error> for Failed {
    fn from(error: Error) -> Self {
        Self::Unsure(error)
    }
}

type Spent = Result<ResetOutcome, Failed>;

fn settled<T>(said: Value, why: &str) -> Result<T, Failed> {
    Err(Failed::Settled(Error::Because(why.into(), said)))
}

fn unsure<T>(name: &str, why: &str) -> Result<T, Failed> {
    let why = format!("{why} Refresh the limits before trying again.");
    Err(Failed::Unsure(Error::Because(why, json!({ "says": "reset-unsure", "name": name }))))
}

/// What an attempt works with.
struct Reset<'a> {
    app: &'static App,
    account: &'a Account,
    /// The name of the login among the attempts.
    login: String,
    attempt: Attempt,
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
    let source = check(app, &account)?;
    let home = accounts::home(app, &account)?;
    let login = login(home);
    let spend = async {
        let attempt = app.write(|tx| {
            let mut attempt = Attempt::of(tx, login.clone())?;
            if attempt.name.is_empty() {
                attempt.name = token::new();
                attempt.put(tx, login.clone())?;
            }
            Ok(attempt)
        })?;
        let reset = Reset { app, account: &account, login: login.clone(), attempt };
        let spend = async {
            match source {
                Source::Codex => reset.of_codex().await,
                _ => reset.of_claude().await,
            }
        };
        let late = || unsure(&account.provider_id, "The provider could not confirm the reset.");
        let spent = timeout(PATIENCE, spend).await.unwrap_or_else(|_| late());
        if !matches!(spent, Err(Failed::Unsure(_))) {
            // Before anything else can fail: a second attempt would spend another one.
            app.write(|tx| Attempt::forget(tx, login.clone()))?;
        }
        spent.map_err(|failed| match failed {
            Failed::Settled(error) | Failed::Unsure(error) => error,
        })
    };
    let outcome = app.limits.resets.get(login.clone(), spend).await?;
    app.write(|tx| retry(tx, account_id))?;
    read(app, &account, Haste::Now).await?;
    if outcome == ResetOutcome::Reset {
        app.write(|tx| turns::freed(tx, account_id))?;
    }
    Ok(QuotaReset { outcome, quota: app.read(|view| quota(view, app, account))? })
}

fn check(app: &'static App, account: &Account) -> Result<Source> {
    let provider = app.providers.get(&account.provider_id)?;
    if !matches!(&*provider.id, "claude" | "codex") {
        refuse!(
            { "says": "reset-unknown", "name": provider.name },
            "Banked resets are not supported for {}.",
            account.provider_id
        );
    }
    provider.allowed()?;
    let Some(source) = Source::of(&provider, account) else {
        refuse!(
            { "says": "reset-off", "name": provider.name },
            "Turn this provider on in Settings > Providers before using a reset."
        );
    };
    if account.status == AccountStatus::Unauthenticated {
        refuse!({ "says": "reset-signed-out", "name": provider.name }, "Sign in to this account before using a reset.");
    }
    if app.read(|view| is_unwanted(view, account.id))? {
        refuse!({ "says": "reset-unwatched" }, "Enable quota monitoring for this account before using a reset.");
    }
    Ok(source)
}

fn text<'a>(from: &'a Value, path: &str) -> Option<&'a str> {
    from.pointer(path)?.as_str().map(str::trim).filter(|text| !text.is_empty())
}

impl Reset<'_> {
    /// Which reset the attempt spends, for good.
    fn choose(&self, credit: &str) -> Result<()> {
        let attempt = Attempt { credit: Some(credit.into()), ..self.attempt.clone() };
        self.app.write(|tx| attempt.put(tx, self.login.clone()))
    }

    async fn of_claude(&self) -> Spent {
        let (app, account) = (self.app, self.account);
        if claude::version(app, account).is_none() {
            return settled(
                json!({ "says": "reset-version" }),
                "Check the installed Claude version in Providers before using a reset.",
            );
        }
        let home = accounts::home(app, account)?;
        // Without a folder of its own, Claude Code keeps it beside the usual one.
        let is_usual = account.isolation_dir.is_none() && env::var_os("CLAUDE_CONFIG_DIR").is_none();
        let beside = home.parent().filter(|_| is_usual).unwrap_or(&home);
        let read = |file: &Path| -> Option<Value> { serde_json::from_slice(&fs::read(file).ok()?).ok() };
        let (Some(login), Some(state)) = (claude::login(app, account)?, read(&beside.join(".claude.json"))) else {
            return settled(
                json!({ "says": "reset-files" }),
                "Claude .credentials.json and .claude.json must be readable JSON files for this account. Check its \
                 connection in Providers.",
            );
        };
        let Some(token) = text(&login, "/claudeAiOauth/accessToken") else {
            return settled(
                json!({ "says": "reset-files" }),
                "Claude .credentials.json: claudeAiOauth.accessToken must be a non-empty string. Connect this account \
                 in Providers.",
            );
        };
        let Some(organization) = text(&state, "/oauthAccount/organizationUuid") else {
            return settled(
                json!({ "says": "reset-files" }),
                "Claude .claude.json: oauthAccount.organizationUuid must be a non-empty string. Connect this account \
                 in Providers.",
            );
        };
        if !organization.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return settled(
                json!({ "says": "reset-files" }),
                "Claude .claude.json: oauthAccount.organizationUuid is not the id of an organization.",
            );
        }
        let grant = match self.attempt.credit.clone() {
            Some(grant) => grant,
            None => {
                let page = format!("{}/oauth/usage?{}=1&skip_spend=1", claude::API, claude::PROGRAM);
                let said = self.ask_claude(token, Request::get(page).body(vec![])).await?;
                let next = claude::next_grant(&said).and_then(|grant| grant["id"].as_str());
                let Some(grant) = next else { return Ok(ResetOutcome::NoCredit) };
                self.choose(grant)?;
                grant.into()
            }
        };
        let page = format!("{}/organizations/{organization}/reset_rate_limits", claude::API);
        let body = json!({ "program": claude::PROGRAM, "grant_id": grant, "request_id": self.attempt.name });
        let request = Request::post(page).header(CONTENT_TYPE, "application/json").body(body.to_string().into_bytes());
        match self.ask_claude(token, request).await?["result"].as_str() {
            Some("reset") => Ok(ResetOutcome::Reset),
            Some("not_limited") => Ok(ResetOutcome::NothingToReset),
            Some("already_used") => Ok(ResetOutcome::AlreadyRedeemed),
            Some("ineligible") => Ok(ResetOutcome::NoCredit),
            Some("cooldown") => settled(
                json!({ "says": "reset-later", "name": "Claude" }),
                "Claude resets are cooling down. Try again later.",
            ),
            _ => unsure("Claude", "The provider could not confirm the reset."),
        }
    }

    async fn ask_claude(&self, token: &str, request: hyper::http::Result<Request<Vec<u8>>>) -> Result<Value, Failed> {
        let (parts, body) = request.map_err(Error::from)?.into_parts();
        let builder = Request::builder().method(parts.method).uri(parts.uri);
        let builder = parts.headers.iter().fold(builder, |builder, (name, value)| builder.header(name, value));
        let request = claude::sign(self.app, self.account, token, builder).body(body).map_err(Error::from)?;
        let Some(answer) = page::send(request).await else {
            return unsure("Claude", "Claude could not confirm the reset request.");
        };
        match answer.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => settled(
                json!({ "says": "reset-signed-out", "name": "Claude" }),
                "Sign in to this Claude account again before using a reset.",
            ),
            StatusCode::TOO_MANY_REQUESTS => settled(
                json!({ "says": "reset-later", "name": "Claude" }),
                "Claude is rate limiting resets. Try again later.",
            ),
            status if !status.is_success() => {
                unsure("Claude", &format!("Claude could not confirm the reset request (HTTP {}).", status.as_u16()))
            }
            _ => serde_json::from_slice(answer.body())
                .or_else(|_| unsure("Claude", "Claude could not confirm the reset response.")),
        }
    }

    async fn of_codex(&self) -> Spent {
        const UNSURE: &str = "Codex could not confirm the reset.";
        let Ok(mut codex) = codex::Talk::open(self.app, self.account).await else { return unsure("Codex", UNSURE) };
        let credit = match self.attempt.credit.clone() {
            Some(credit) => credit,
            None => {
                // Its own words can hold what the server of the account answered.
                let Ok(Ok(said)) = codex.ask("account/rateLimits/read", json!({})).await else {
                    return unsure("Codex", UNSURE);
                };
                if !is_whole(&said) {
                    return settled(
                        json!({ "says": "reset-partial", "name": "Codex" }),
                        "Codex did not report all available reset details. Refresh the limits or update Codex before \
                         using a reset.",
                    );
                }
                let Some(next) = next_reset(&said).and_then(|reset| reset["id"].as_str()) else {
                    return Ok(ResetOutcome::NoCredit);
                };
                self.choose(next)?;
                next.into()
            }
        };
        let spend = json!({ "idempotencyKey": self.attempt.name, "creditId": credit });
        let Ok(Ok(said)) = codex.ask("account/rateLimitResetCredit/consume", spend).await else {
            return unsure("Codex", UNSURE);
        };
        api::from_value(&said["outcome"]).or_else(|_| unsure("Codex", "The provider could not confirm the reset."))
    }
}
