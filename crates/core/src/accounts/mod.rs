//! Accounts: the logins of each agent.
//!
//! The first one is the login the agent already uses on this machine. Every other has a folder of its own, which the
//! agent takes for the person's: it keeps the login there, and finds [what they share](share) with the others.

pub mod identity;
pub mod logins;
pub mod share;

use crate::{
    App,
    error::{Error, Result, log, refuse},
    gateway, limits, mochis,
    providers::{AuthKind, Provider, behind, models, pi},
    router::{Ctx, Routes},
    store::{Db, Row, Tx},
    token, turns,
};
use agents::{Env, Protocol, Session};
use api::{
    AccountId, DONE, Done, Time,
    accounts::{
        self, Account, AccountStatus, AddParams, CheckParams, Count, List, Named, Removed, RenameParams, Updated,
    },
    threads::Thread,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use tokio::task::spawn_blocking;

/// The agents whose own login a person took out of Boite: it does not come back by itself.
const REMOVED: &str = "accounts.removed";
/// An agent that ran `agy` for each prompt. Another one has its place.
const RETIRED: &str = "antigravity-cli";
/// The accounts whose login their agent refused, whatever the files say, until something shows that it works again.
const REFUSED: &str = "accounts.refused";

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
    routes.read::<List>(|view, _| {
        identity::learn(view.app);
        view.rows("ORDER BY rowid", [])
    });
    routes.read::<accounts::Threads>(|view, Named { account_id }| {
        let sql = "SELECT count(*) FROM threads WHERE parent IS NULL AND data ->> 'accountId' = ?1";
        Ok(Count { count: view.one(sql, [account_id])?.unwrap_or(0) })
    });
    routes.call::<accounts::Add, _>(|ctx, asked| async move { spawn_blocking(move || add(ctx.app, asked)).await? });
    routes.write::<accounts::Rename>(|tx, RenameParams { account_id, label }| {
        let label = checked(&label)?;
        tx.edit(account_id, |account: &mut Account| account.label = label)
    });
    routes.call::<accounts::Check, _>(|Ctx { app, .. }, CheckParams { account_id, refresh }| async move {
        if refresh { identity::check(app, account_id).await } else { app.write(|tx| look(tx, account_id, false)) }
    });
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

/// Whether the agent of a conversation can take more work: it is on, and its account is still here.
pub fn is_usable(tx: &Tx, thread: &Thread) -> Result<bool> {
    let is_on = tx.app.providers.get(&thread.provider_id).is_ok_and(|provider| provider.is_on().is_ok());
    Ok(is_on && tx.find::<Account>(thread.account_id)?.is_some())
}

/// What an older core left: the accounts of an agent that Boite no longer has, and what it read of the others.
pub fn start(app: &'static App) -> Result<()> {
    let gone = app.write(|tx| {
        let (gone, kept): (Vec<_>, Vec<_>) =
            tx.rows::<Account>("", [])?.into_iter().partition(|account| account.provider_id == RETIRED);
        for account in &gone {
            forget(tx, account)?;
            log!(Info, "removed the account {} of {RETIRED}, which Boite no longer has", account.id);
        }
        // Read anew: how it is found out changes with the versions of Boite and of the agents.
        for account in kept.iter().filter(|account| account.status == AccountStatus::Unauthenticated) {
            look(tx, account.id, false)?;
        }
        Ok(gone)
    })?;
    spawn_blocking(move || {
        for account in gone {
            if let Err(error) = host::remove_folder(&folder(app, account.id)) {
                log!("the folder of account {}: {error}", account.id);
            }
        }
    });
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
        return Err(Error::Invalid("label: expected 1 to 100 characters".into()));
    }
    Ok(label.into())
}

/// Where an account has its login, unless it is the one that the agent already uses.
fn folder(app: &App, id: AccountId) -> PathBuf {
    app.dir.join("accounts").join(id.to_string())
}

/// An account whose folder is ready, and which the journal does not have yet.
fn new(tx: &Tx, provider: &Provider, label: String, isolated: bool) -> Result<Account> {
    let id = AccountId::new();
    let folder = folder(tx.app, id);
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
    prepare(tx.app, provider, &account);
    account.status = standing(tx, provider, account.isolation_dir.as_deref())?;
    Ok(account)
}

/// What an agent starts with to work for an account. Of a session, its program, its arguments and its folder are
/// said here.
pub fn outfit(app: &App, db: &Db, account: &Account, session: Session) -> Result<(Protocol, Session, Env)> {
    let provider = app.providers.get(&account.provider_id)?;
    let (protocol, program) = provider.runnable()?;
    prepare(app, &provider, account);
    let mut session = Session {
        program: behind(program),
        args: provider.args.clone(),
        home: account.isolation_dir.clone(),
        ..session
    };
    let mut env = provider.env(account.isolation_dir.as_deref());
    if let Some(gateway) = gateway::of(db, &provider)? {
        gateway.lead(app, db, &provider, &mut session, &mut env)?;
    }
    if protocol == Protocol::Pi {
        pi::know(db, &provider, account, &mut session, &env)?;
    }
    Ok((protocol, session, env))
}

/// Makes the folder of an account ready for its agent, which starts right after. What cannot be shared is no reason
/// not to work, and is told once.
fn prepare(app: &App, provider: &Provider, account: &Account) {
    let Some(folder) = &account.isolation_dir else { return };
    let missed = share::prepare(provider, Path::new(folder));
    let said: Vec<_> = missed.iter().map(|missed| format!("{}: {}", missed.path, missed.message)).collect();
    let before = app.missed.lock().insert(account.id, said.clone()).unwrap_or_default();
    if said != before && !said.is_empty() {
        log!("accounts: {} ({}) does not share {}", account.label, provider.id, said.join("; "));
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

/// The first file an agent keeps its login in, from its folder.
pub fn session_file(provider: &Provider) -> Option<&str> {
    let own = provider.profile.session.as_ref().filter(|files| !files.is_empty());
    own.unwrap_or(&provider.auth.session).first().map(String::as_str)
}

/// Whether an agent can work with a login. Whoever the gateway serves needs none.
fn standing(db: &Db, provider: &Provider, folder: Option<&str>) -> Result<AccountStatus> {
    Ok(match gateway::of(db, provider)? {
        Some(_) => AccountStatus::Ok,
        // It has no login, and nobody else to pay.
        None if provider.protocol == Some(Protocol::Dsh) => AccountStatus::Unauthenticated,
        None => status(provider, folder),
    })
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
        // Nobody can work with that of an agent whose file is gone.
        let status = match tx.app.providers.get(&account.provider_id) {
            Ok(provider) => standing(tx, &provider, account.isolation_dir.as_deref())?,
            Err(_) => AccountStatus::Error,
        };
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
    if let Some(account) = tx.find::<Account>(id)?.filter(|account| account.status != status) {
        tell_status(&account, status);
        tx.edit(id, |account: &mut Account| account.status = status)?;
        forget_refusal(tx, id)?;
    }
    Ok(())
}

/// Never who the account is.
fn tell_status(account: &Account, status: AccountStatus) {
    let Account { id, provider_id, status: before, .. } = account;
    match status {
        AccountStatus::Ok => log!(Info, "Account {id} of {provider_id} went from {before} to {status}"),
        _ => log!("Account {id} of {provider_id} went from {before} to {status}"),
    }
}

/// Somebody signed in to an account, who may be someone else than before.
fn connect(tx: &mut Tx, id: AccountId, found: AccountStatus) -> Result<()> {
    tx.edit(id, |account: &mut Account| {
        account.status = found;
        account.login_revision = Some(token::id::<12>(""));
    })?;
    forget_refusal(tx, id)?;
    limits::forget(tx, id, false)
}

/// An agent refused the login of its account.
pub fn signed_out(tx: &mut Tx, id: AccountId) -> Result<()> {
    *tx.app.checks.refusals.lock().entry(id).or_default() += 1;
    set_status(tx, id, AccountStatus::Unauthenticated)?;
    let mut refused: BTreeSet<AccountId> = tx.document(REFUSED)?;
    if refused.insert(id) {
        log!("The agent rejected the login of account {id}; it is marked signed out");
        tx.put_document(REFUSED, &refused)?;
    }
    Ok(())
}

/// What the Boite before this one knew of its logins: whose own a person took out, and which their agents refused.
pub fn take_over(tx: &mut Tx, removed: Vec<String>, refused: Vec<AccountId>) -> Result<()> {
    let (mut gone, mut bad) = (tx.document::<BTreeSet<_>>(REMOVED)?, tx.document::<BTreeSet<_>>(REFUSED)?);
    gone.extend(removed);
    bad.extend(refused);
    tx.put_document(REMOVED, &gone)?;
    tx.put_document(REFUSED, &bad)
}

fn forget_refusal(tx: &mut Tx, id: AccountId) -> Result<()> {
    let mut refused: BTreeSet<AccountId> = tx.document(REFUSED)?;
    if refused.remove(&id) {
        tx.put_document(REFUSED, &refused)?;
    }
    Ok(())
}

/// Another login took the place of the one that these accounts had.
pub fn changed_hands(tx: &mut Tx, which: impl Fn(&Account) -> bool) -> Result<()> {
    for account in tx.rows::<Account>("", [])?.iter().filter(|account| which(account)) {
        if let Ok(provider) = tx.app.providers.get(&account.provider_id) {
            let found = standing(tx, &provider, account.isolation_dir.as_deref())?;
            connect(tx, account.id, found)?;
            models::forget(tx, account.id)?;
        }
    }
    limits::tell(tx)
}

/// The account goes with its login. Its conversations stay, and wait for another.
async fn remove(ctx: Ctx, Named { account_id: id }: Named) -> Result<Done> {
    let app = ctx.app;
    app.read(|view| removable(view, id))?;
    logins::cancel(app, id).await?;
    let _left = app.errands.clear(id).await;
    app.write(|tx| {
        // Something may have begun meanwhile.
        let account = removable(tx, id)?;
        if account.isolation_dir.is_none() {
            let mut removed: BTreeSet<String> = tx.document(REMOVED)?;
            removed.insert(account.provider_id.clone());
            tx.put_document(REMOVED, &removed)?;
        }
        forget(tx, &account)?;
        // An idle agent still has the login.
        turns::let_go(tx, "providerId", &account.provider_id)
    })?;
    // Never what the row says: a folder of ours, or none. The folders it shares are links, which go alone.
    let folder = folder(app, id);
    let place = folder.display().to_string();
    if let Err(error) = spawn_blocking(move || host::remove_folder(&folder)).await? {
        refuse!("The account is removed, but {place} could not be deleted: {error}");
    }
    Ok(DONE)
}

/// Only an account that nothing runs on can go.
fn removable(db: &Db, id: AccountId) -> Result<Account> {
    let account = db.get::<Account>(id)?;
    if mochis::uses(db, id)? {
        refuse!(
            { "accountId": id },
            "this account is used by a mochi; choose another account in its settings first"
        );
    }
    let busy = "SELECT 1 FROM turns WHERE (status = 'queued' OR status = 'running')
                AND data ->> '$.execution.accountId' = ?1 LIMIT 1";
    if db.one::<i64>(busy, [id])?.is_some() {
        refuse!(
            { "accountId": id },
            "this account is running a turn; stop it or wait for it before removing the account"
        );
    }
    Ok(account)
}

/// Takes an account and all that is known of it out of the journal.
fn forget(tx: &mut Tx, account: &Account) -> Result<()> {
    let account_id = account.id;
    tx.remove::<Account>(account_id)?;
    tx.app.missed.lock().remove(&account_id);
    tx.app.checks.refusals.lock().remove(&account_id);
    forget_refusal(tx, account_id)?;
    limits::forget(tx, account_id, true)?;
    models::forget(tx, account_id)?;
    mochis::revoke(tx, account_id)?;
    tx.emit(&Removed { account_id });
    Ok(())
}
