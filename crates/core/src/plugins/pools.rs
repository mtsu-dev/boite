//! The logins that a plugin keeps for an agent, of which one at a time is the login of this machine. The plugin tells
//! which there are and changes them. Meanwhile nothing starts on that login.

use super::{
    access, brings, choices, command,
    disk::{self, Installed},
    hold, shown, unfit,
};
use crate::{
    App, accounts,
    error::{Error, Result, log, refuse},
    router::Ctx,
    store::Db,
    turns,
};
use anyhow::{Context, anyhow};
use api::{
    AccountId,
    accounts::{Account, Window},
    plugins::{AccountAction, AccountParams, AccountsParams, Pool, PoolAccount},
};
use serde_json::Value;
use std::{pin::pin, sync::Arc, time::Duration};
use tokio::{
    sync::Mutex,
    time::{Instant, timeout},
};

/// How long a listing is good for, and one that somebody asked to be read again.
const FRESH: [Duration; 2] = [Duration::from_secs(60), Duration::from_secs(10)];
const LIMIT: Duration = Duration::from_secs(60);
const MOST: usize = 4 << 20;
/// For an agent that has nothing to do to be gone.
const LEAVES: Duration = Duration::from_secs(10);
const BUSY: &str = "Stop this provider's default-account turns before changing its saved login.";

/// What a plugin said, and when. Held by whoever asks it.
pub type Known = Arc<Mutex<Option<(Instant, Vec<Pool>)>>>;

fn known(app: &'static App, id: &str) -> Known {
    app.plugins.lock().pools.entry(id.into()).or_default().clone()
}

/// The plugin is another one, or is off: what it said holds no more, and nothing of it goes on.
pub fn forget(app: &'static App, id: &str) {
    let plugins = &mut app.plugins.lock();
    plugins.pools.remove(id);
    if let Some(off) = plugins.off.get(id) {
        off.notify_waiters();
    }
}

pub async fn list(Ctx { app, .. }: Ctx, AccountsParams { id, refresh }: AccountsParams) -> Result<Vec<Pool>> {
    let plugin = shown::usable(app, &id)?;
    let known = known(app, &id);
    // Who asks at the same time has the same answer.
    let mut known = known.lock().await;
    if let Some((at, pools)) = &*known
        && at.elapsed() < FRESH[usize::from(refresh)]
    {
        return Ok(pools.clone());
    }
    let _held = hold::shared(app, &id)?;
    let pools = read(app, &plugin, refresh).await?;
    *known = Some((Instant::now(), pools.clone()));
    Ok(pools)
}

async fn read(app: &'static App, plugin: &Installed, refresh: bool) -> Result<Vec<Pool>> {
    let mut pools = vec![];
    for provider in brings::pools(&plugin.manifest) {
        let more = if refresh { &["-Json", "-Refresh"][..] } else { &["-Json"] };
        let said = run(app, plugin, brings::pool_command("list", provider, more)).await?;
        let name = plugin.manifest.executable.as_deref().unwrap_or(&plugin.manifest.id);
        let pool = pool(provider, &said).map_err(|error| Error::Refused(format!("{name} {provider} {error}")))?;
        pools.push(pool);
    }
    Ok(pools)
}

/// Reads what `list` prints. It has percentages, and no time at which they start again.
fn pool(provider: &str, said: &str) -> anyhow::Result<Pool> {
    let said: Value = api::json::read(said).map_err(|_| anyhow!("returned invalid JSON."))?;
    let said = said.as_object().context("JSON must be an object.")?;
    let accounts = said.get("accounts").and_then(Value::as_array).context("JSON must contain an accounts array.")?;
    let account = |row: &Value| {
        let row = row.as_object().context("account must be an object.")?;
        let email = row.get("email").and_then(Value::as_str).filter(|email| !email.is_empty());
        let window = |(id, label): (&str, &str)| {
            let used_percent = row.get(id)?.as_f64()?.clamp(0.0, 100.0);
            Some(Window {
                id: id.into(),
                label: label.into(),
                used_percent,
                resets_at: None,
                duration_ms: None,
                outside_percent: None,
                primary: None,
            })
        };
        anyhow::Ok(PoolAccount {
            email: email.context("account.email must be a nonempty string.")?.into(),
            active: row.get("live") == Some(&Value::Bool(true)),
            checked_seconds_ago: row.get("checkedSecondsAgo").and_then(Value::as_f64),
            windows: [("fiveHour", "5 hours"), ("sevenDay", "Weekly")].into_iter().filter_map(window).collect(),
        })
    };
    Ok(Pool { provider: provider.into(), accounts: accounts.iter().map(account).collect::<anyhow::Result<_>>()? })
}

/// What a command of a pool prints.
async fn run(app: &'static App, plugin: &Installed, args: Vec<String>) -> Result<String> {
    let (id, manifest) = (&plugin.manifest.id, &plugin.manifest);
    let Some(program) = plugin.program() else { refuse!("{id} ships no executable.") };
    let env = access::of_pool(app, plugin, &choices::of(app, id)?)?;
    // Without the login it is about.
    let called = format!("{} {}", manifest.executable.as_deref().unwrap_or(id), args[..2].join(" "));
    let folder = plugin.dev.clone().unwrap_or_else(|| disk::folder(app, id));
    let ran = command::execute(app, id, &program, args, (env, &folder), (LIMIT, MOST)).await?;
    let Some(status) = ran.status else {
        refuse!(
            { "says": "plugin-slow", "id": id, "seconds": LIMIT.as_secs() },
            "{id} did not finish within {} seconds.",
            LIMIT.as_secs()
        );
    };
    if ran.is_cut {
        refuse!({ "says": "plugin-long", "id": id, "most": MOST >> 20 }, "{id} output exceeds {} MB.", MOST >> 20);
    }
    if !status.success() {
        let how = status.code().map_or_else(|| "was killed".into(), |code| format!("failed with exit code {code}"));
        refuse!("{called} {how}.");
    }
    Ok(String::from_utf8_lossy(&ran.stdout).into_owned())
}

/// Whether nothing may start on an account, since a plugin changes its login.
pub fn is_held(db: &Db, app: &App, account: AccountId) -> Result<bool> {
    let changing = app.plugins.lock().changing.clone();
    let Some(provider) = changing else { return Ok(false) };
    Ok(db.find::<Account>(account)?.is_some_and(|account| is_default(&account, &provider)))
}

fn is_default(account: &Account, provider: &str) -> bool {
    account.provider_id == provider && account.isolation_dir.is_none()
}

/// The login of an agent is being changed. What waited for it begins once this is dropped.
struct Changing(&'static App);

impl Changing {
    /// One at a time, whichever the plugin.
    fn begin(app: &'static App, provider: &str) -> Result<Self> {
        let changing = &mut app.plugins.lock().changing;
        if changing.is_some() {
            refuse!({ "says": "plugin-busy" }, "Wait for the current plugin operation to finish.");
        }
        *changing = Some(provider.into());
        Ok(Self(app))
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        self.0.plugins.lock().changing = None;
        if let Err(error) = self.0.write(turns::begin_waiting) {
            log!("turns that waited for a login: {error:?}");
        }
    }
}

pub async fn change(Ctx { app, .. }: Ctx, asked: AccountParams) -> Result<Vec<Pool>> {
    let AccountParams { id, provider, action, email } = asked;
    let plugin = shown::usable(app, &id)?;
    let pools = brings::pools(&plugin.manifest);
    if !pools.contains(&provider) {
        let expected = format!("one of {}", pools.join(", "));
        return Err(unfit("provider", &expected, format!("plugin provider must be {expected}")));
    }
    let email = email.filter(|email| is_address(email));
    let args = match (action, &email) {
        (AccountAction::Add, _) => brings::pool_command("add", &provider, &[]),
        (AccountAction::Switch, Some(email)) => brings::pool_change("switch", &provider, email),
        (AccountAction::Remove, Some(email)) => brings::pool_change("remove", &provider, email),
        (_, None) => return Err(unfit("email", "an email address", "plugin email must be an email address".into())),
    };
    let known = known(app, &id);
    let Ok(mut known) = known.try_lock() else {
        refuse!({ "says": "plugin-busy" }, "Wait for the current plugin operation to finish.")
    };
    let _held = hold::shared(app, &id)?;
    let changing = Changing::begin(app, &provider)?;
    until_free(app, &provider).await?;
    run(app, &plugin, args).await?;
    *known = None;
    app.write(|tx| accounts::changed_hands(tx, |account| is_default(account, &provider)))?;
    let pools = read(app, &plugin, false).await?;
    *known = Some((Instant::now(), pools.clone()));
    drop(changing);
    Ok(pools)
}

fn is_address(email: &str) -> bool {
    let is_part = |part: &str| !part.is_empty() && !part.contains(char::is_whitespace);
    // One that begins with a dash would be an option of its program.
    email.split_once('@').is_some_and(|(name, host)| is_part(name) && is_part(host) && !host.contains('@'))
        && !email.starts_with('-')
}

/// Has the agents that rest on that login leave, or says that one works.
async fn until_free(app: &'static App, provider: &str) -> Result<()> {
    let freed = async {
        loop {
            // Before looking, so that what ends right after is heard.
            let mut ended = pin!(app.providers.ended.notified());
            ended.as_mut().enable();
            let left = app.write(|tx| {
                let mut left = 0;
                for account in tx.rows::<Account>("", [])?.iter().filter(|account| is_default(account, provider)) {
                    let busy = "SELECT 1 FROM turns WHERE (status = 'queued' OR status = 'running')
                                AND data ->> '$.execution.accountId' = ?1 LIMIT 1";
                    if tx.one::<i64>(busy, [account.id])?.is_some() {
                        refuse!("{BUSY}");
                    }
                    left += turns::let_go(tx, "accountId", &account.id.to_string())?;
                }
                Ok(left)
            })?;
            if left == 0 {
                return Ok(());
            }
            ended.await;
        }
    };
    timeout(LEAVES, freed).await.unwrap_or_else(|_| refuse!("{BUSY}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_says_what_is_wrong_with_it() {
        let read = |said: &str| pool("codex", said).map_err(|error| error.to_string());
        let said = r#"{"accounts":[{"email":"a@b.c","live":true,"fiveHour":130,"sevenDay":-4,"checkedSecondsAgo":5}]}"#;
        let pool = read(said).unwrap();
        let of = |one: &Window| (one.id.clone(), one.used_percent);
        let windows: Vec<_> = pool.accounts[0].windows.iter().map(of).collect();
        assert_eq!(windows, [("fiveHour".into(), 100.0), ("sevenDay".into(), 0.0)]);
        assert!(pool.accounts[0].active);
        for (said, why) in [
            ("no", "returned invalid JSON."),
            ("[]", "JSON must be an object."),
            ("{}", "JSON must contain an accounts array."),
            (r#"{"accounts":[1]}"#, "account must be an object."),
            (r#"{"accounts":[{"email":""}]}"#, "account.email must be a nonempty string."),
        ] {
            assert_eq!(read(said).unwrap_err(), why);
        }
        assert!(["a@b", "a.b@c.d"].iter().all(|email| is_address(email)));
        assert!(["", "a", "@b", "a@", "a b@c", "a@b@c", "-x@y"].iter().all(|email| !is_address(email)));
    }
}
