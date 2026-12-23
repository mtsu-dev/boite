//! Accounts: the logins of each agent.
//!
//! The first one is the login the agent already uses on this machine. Every other has a folder of its own, which the
//! agent takes for the person's: it keeps the login there, and finds [what they share](share) with the others.

pub mod logins;
pub mod share;

use crate::{
    App,
    error::{Error, Result, log, refuse},
    gateway, limits, opencode,
    providers::{AuthKind, Provider, behind, models},
    router::{Ctx, Routes},
    store::{Db, Row, Tx},
};
use agents::{Env, Protocol, Session};
use api::{
    AccountId, DONE, Done, ThreadId, Time,
    accounts::{
        self, Account, AccountStatus, AddParams, CheckParams, Count, List, Named, Removed, RenameParams, Updated,
    },
    threads::Thread,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use tokio::task::spawn_blocking;

/// The agents whose own login a person took out of Boite: it does not come back by itself.
const REMOVED: &str = "accounts.removed";
/// The accounts whose login their agent refused, whatever the files say, until something shows that it works again.
const REFUSED: &str = "accounts.refused";
/// The agents that count what a conversation costs from zero again when another process goes on with it.
const COUNTS_ANEW: &str = "accounts.countsAnew";

impl Row for Account {
    const TABLE: &'static str = "accounts";
    const NAME: &'static str = "account";
    type Id = AccountId;

    fn id(&self) -> AccountId {
        self.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.emit(&Updated(self.clone()));
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(|view, _| view.rows("ORDER BY rowid", []));
    routes.read::<accounts::Threads>(|view, Named { account_id }| {
        let sql = "SELECT count(*) FROM threads WHERE parent IS NULL AND data ->> 'accountId' = ?1";
        Ok(Count { count: view.one(sql, [account_id])?.unwrap_or(0) })
    });
    routes.call::<accounts::Add, _>(|ctx, asked| async move { spawn_blocking(move || add(ctx.app, asked)).await? });
    routes.write::<accounts::Rename>(|tx, RenameParams { account_id, label }| {
        let label = checked(&label)?;
        tx.edit(account_id, |account: &mut Account| account.label = label)
    });
    routes.write::<accounts::Check>(|tx, CheckParams { account_id, refresh }| look(tx, account_id, refresh));
    routes.call::<accounts::Remove, _>(remove);
    logins::routes(routes);
}

/// Every agent this machine has comes with the login it already uses. One that has none, and that Boite can sign in,
/// waits for that instead.
pub fn seed(tx: &mut Tx) -> Result<()> {
    let removed: BTreeSet<String> = tx.document(REMOVED)?;
    for provider in tx.app.providers.available() {
        let known = tx.one::<String>("SELECT id FROM accounts WHERE provider = ?1", [&provider.id])?.is_some();
        let waits = provider.login.as_ref().is_some_and(|login| !login.terminal)
            && !provider.isolation.always_isolated
            && standing(tx, &provider, None)? == AccountStatus::Unauthenticated;
        if !known && !waits && !removed.contains(&provider.id) {
            tx.put(&new(tx, &provider, "Default".into(), provider.isolation.always_isolated)?)?;
        }
    }
    Ok(())
}

/// Some agents have their models from somewhere else than before. What is known of their logins holds no more, and
/// neither do the lists of models.
pub fn review(tx: &mut Tx, moved: impl Fn(&Provider) -> bool) -> Result<()> {
    for account in tx.rows::<Account>("", [])? {
        // An agent that is no more on this machine keeps its accounts.
        let Ok(provider) = tx.app.providers.get(&account.provider_id) else { continue };
        if moved(&provider) {
            let status = standing(tx, &provider, account.isolation_dir.as_deref())?;
            set_status(tx, account.id, status)?;
            models::forget(tx, account.id)?;
        }
    }
    seed(tx)
}

fn add(app: &'static App, asked: AddParams) -> Result<Account> {
    let provider = app.providers.get(&asked.provider_id)?;
    let label = if asked.label.trim().is_empty() { "Account".into() } else { checked(&asked.label)? };
    let isolated = !asked.use_default_location || provider.isolation.always_isolated;
    if isolated && provider.profile.isolation.is_empty() && provider.login.is_none() {
        refuse!("{} has one login on this machine, the one it already uses.", provider.name);
    }
    app.write(|tx| {
        let account = new(tx, &provider, label, isolated)?;
        tx.put(&account)?;
        Ok(account)
    })
}

fn checked(label: &str) -> Result<String> {
    let label = label.trim();
    if !(1..=100).contains(&label.chars().count()) {
        return Err(Error::Invalid("The name must have 1 to 100 characters.".into()));
    }
    Ok(label.into())
}

/// An account whose folder is ready, and which the journal does not have yet.
fn new(tx: &Tx, provider: &Provider, label: String, isolated: bool) -> Result<Account> {
    let id = AccountId::new();
    let folder = tx.app.dir.join("accounts").join(id.to_string());
    let mut account = Account {
        id,
        provider_id: provider.id.clone(),
        label,
        isolation_dir: isolated.then(|| folder.to_string_lossy().into_owned()),
        status: AccountStatus::Unknown,
        identity: None,
        created_at: Time::now(),
        login_revision: None,
    };
    prepare(provider, &account);
    account.status = standing(tx, provider, account.isolation_dir.as_deref())?;
    Ok(account)
}

/// What an agent starts with to work for an account. Of a session, its program, its arguments and its folder are
/// said here.
pub fn outfit(app: &App, db: &Db, account: &Account, session: Session) -> Result<(Protocol, Session, Env)> {
    let provider = app.providers.get(&account.provider_id)?;
    let (protocol, program) = provider.runnable()?;
    prepare(&provider, account);
    let mut session = Session {
        program: behind(program),
        args: provider.args.clone(),
        home: account.isolation_dir.clone(),
        name: provider.name.clone(),
        quirks: provider.quirks.clone(),
        ..session
    };
    if protocol == Protocol::Acp {
        session.known = models::offers(db, account)?;
        session.added = gateway::of(db, &provider)?.map(|gateway| gateway.prefix());
        if db.document::<Vec<String>>(COUNTS_ANEW)?.contains(&provider.id) {
            session.spent = None;
        }
    } else {
        session.spent = None;
    }
    let mut env = provider.env(account.isolation_dir.as_deref());
    // An agent that is led through another gateway than that of Boite says so itself.
    let led = env.iter().find(|(name, _)| name == "BOITE_SUBSCRIPTION_PROXY_PREFIX").and_then(|(_, own)| own.clone());
    session.added = session.added.or(led);
    if let Some(gateway) = gateway::of(db, &provider)? {
        gateway.lead(app, db, &provider, &mut session, &mut env)?;
    }
    let is_second = provider.id == "opencode-v2";
    if let Some(context) = session.context.as_ref().filter(|_| is_second || provider.id == "opencode") {
        opencode::leave_out(is_second, context, &mut env, Path::new(&session.cwd));
    }
    if is_second {
        opencode::lead(&mut session, &mut env, &app.dir.join("opencode-windows.json"));
    }
    Ok((protocol, session, env))
}

/// Remembers that of the agent of a conversation.
pub fn counts_anew(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let provider = tx.get::<Thread>(thread)?.provider_id;
    let mut known = tx.document::<Vec<String>>(COUNTS_ANEW)?;
    if !known.contains(&provider) {
        known.push(provider);
        tx.put_document(COUNTS_ANEW, &known)?;
    }
    Ok(())
}

/// Makes the folder of an account ready for its agent, which starts right after. What cannot be shared is no reason
/// not to work.
fn prepare(provider: &Provider, account: &Account) {
    if let Some(folder) = &account.isolation_dir
        && let Err(error) = share::prepare(provider, Path::new(folder))
    {
        log!("account {}: {error:?}", account.id);
    }
}

/// The folder an account keeps its login in.
pub fn home(app: &App, account: &Account) -> Result<PathBuf> {
    if let Some(own) = &account.isolation_dir {
        return Ok(own.into());
    }
    let homes = share::homes(&*app.providers.get(&account.provider_id)?);
    Ok(homes.into_iter().next().unwrap_or_default())
}

/// Whether an agent can work with a login. Whoever the gateway serves needs none.
fn standing(db: &Db, provider: &Provider, folder: Option<&str>) -> Result<AccountStatus> {
    Ok(if gateway::of(db, provider)?.is_some() { AccountStatus::Ok } else { status(provider, folder) })
}

/// What the files of a login say of it.
fn status(provider: &Provider, folder: Option<&str>) -> AccountStatus {
    let auth = &provider.auth;
    let own = provider.profile.session.as_ref();
    let files = own.filter(|files| !files.is_empty()).unwrap_or(&auth.session);
    if auth.kind == AuthKind::None {
        return AccountStatus::Ok;
    }
    if files.is_empty() && auth.sqlite.is_none() {
        return AccountStatus::Unknown;
    }
    let homes = folder.map_or_else(|| share::homes(provider), |folder| vec![folder.into()]);
    let signed_in = homes.iter().any(|home| {
        !files.is_empty() && files.iter().all(|file| home.join(file).exists())
            || auth.sqlite.as_ref().is_some_and(|base| has_rows(&home.join(&base.file), &base.tables))
    });
    match signed_in {
        true => AccountStatus::Ok,
        // It works without, or it keeps the login somewhere else.
        false if auth.optional || own.is_some_and(Vec::is_empty) => AccountStatus::Unknown,
        false => AccountStatus::Unauthenticated,
    }
}

/// A database the agent keeps its logins in.
fn has_rows(file: &Path, tables: &[String]) -> bool {
    let Ok(base) = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY) else { return false };
    tables.iter().any(|table| base.query_row(&format!("SELECT 1 FROM \"{table}\" LIMIT 1"), [], |_| Ok(())).is_ok())
}

/// The one of these that work would go to by itself: signed in for sure if there is one, and rather the login this
/// machine already had.
pub fn first_choice<'a>(accounts: impl IntoIterator<Item = &'a Account>) -> Option<&'a Account> {
    let usable = accounts.into_iter().filter(|account| account.status != AccountStatus::Unauthenticated);
    usable.min_by_key(|account| (account.status != AccountStatus::Ok, account.isolation_dir.is_some()))
}

/// Reads the login of an account again. Its files do not know that the agent refused what is in them: only somebody who
/// asks for it to be tried `anew` makes that forgotten.
fn look(tx: &mut Tx, id: AccountId, anew: bool) -> Result<Account> {
    let account = tx.get::<Account>(id)?;
    if anew || !tx.document::<BTreeSet<AccountId>>(REFUSED)?.contains(&id) {
        let provider = tx.app.providers.get(&account.provider_id)?;
        let status = standing(tx, &provider, account.isolation_dir.as_deref())?;
        set_status(tx, id, status)?;
    }
    tx.get(id)
}

/// Refuses work for an account that is signed out. Somebody may have signed in with the agent itself since the last look.
pub fn check_login(tx: &mut Tx, id: AccountId) -> Result<()> {
    if tx.get::<Account>(id)?.status != AccountStatus::Unauthenticated {
        return Ok(());
    }
    let Account { label, provider_id, status, .. } = look(tx, id, false)?;
    if status != AccountStatus::Unauthenticated {
        return Ok(());
    }
    let name = tx.app.providers.get(&provider_id)?.name.clone();
    let data = json!({ "accountId": id, "providerId": provider_id, "providerName": name });
    Err(Error::Away(format!("the account {label} is not logged in"), data))
}

/// What is known now of the login of an account.
pub fn set_status(tx: &mut Tx, id: AccountId, status: AccountStatus) -> Result<()> {
    if tx.find::<Account>(id)?.is_some_and(|account| account.status != status) {
        tx.edit(id, |account: &mut Account| account.status = status)?;
        forget_refusal(tx, id)?;
    }
    Ok(())
}

/// An agent refused the login of its account.
pub fn signed_out(tx: &mut Tx, id: AccountId) -> Result<()> {
    set_status(tx, id, AccountStatus::Unauthenticated)?;
    let mut refused: BTreeSet<AccountId> = tx.document(REFUSED)?;
    refused.insert(id);
    tx.put_document(REFUSED, &refused)
}

fn forget_refusal(tx: &mut Tx, id: AccountId) -> Result<()> {
    let mut refused: BTreeSet<AccountId> = tx.document(REFUSED)?;
    if refused.remove(&id) {
        tx.put_document(REFUSED, &refused)?;
    }
    Ok(())
}

/// The account goes with its login. Its conversations stay, and wait for another.
async fn remove(ctx: Ctx, Named { account_id }: Named) -> Result<Done> {
    let app = ctx.app;
    logins::cancel(app, account_id).await?;
    spawn_blocking(move || {
        app.write(|tx| {
            let account = tx.get::<Account>(account_id)?;
            let busy = "SELECT 1 FROM turns WHERE (status = 'queued' OR status = 'running')
                        AND data ->> '$.execution.accountId' = ?1 LIMIT 1";
            if tx.one::<i64>(busy, [account_id])?.is_some() {
                refuse!(
                    "{} is at work in a conversation. Stop it, or wait for it, before you remove it.",
                    account.label
                );
            }
            if account.isolation_dir.is_none() {
                let mut removed: BTreeSet<String> = tx.document(REMOVED)?;
                removed.insert(account.provider_id);
                tx.put_document(REMOVED, &removed)?;
            }
            tx.remove::<Account>(account_id)?;
            forget_refusal(tx, account_id)?;
            limits::forget(tx, account_id, true)?;
            models::forget(tx, account_id)?;
            tx.emit(&Removed { account_id });
            Ok(())
        })?;
        // Never what the row says: a folder of ours, or none. The folders it shares are links, which go alone.
        let folder = app.dir.join("accounts").join(account_id.to_string());
        if folder.exists() {
            fs::remove_dir_all(folder)?;
        }
        Ok(DONE)
    })
    .await?
}
