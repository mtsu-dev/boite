//! Signing in: the agent's own sign-in runs to its end, and the person follows it from wherever they are.
//!
//! It gives an address to open. Some also give a code to type there, some ask for the one that the page shows, and
//! some wait for the browser to come back to an address of this very machine, which a phone cannot reach: the person
//! pastes that address, and it is called from here.

mod attempt;
mod back;
mod talk;

use super::{
    connect, linked, look, prepare, scratch,
    standing::{standing, status},
};
use crate::{
    App,
    ask::SignedIn,
    errand::Errand,
    error::{Error, Result, log, refuse},
    providers::{self, Provider, behind, models},
    router::{Ctx, Routes},
    store::View,
    terminals,
};
use agents::Env;
use api::{
    AccountId, DONE, Done,
    accounts::{self, Account, AccountStatus, InputParams, Login, LoginState::Running, Named},
    terminals::TerminalId,
};
use attempt::Attempt;
use host::{ChildId, Left, Spec};
use serde_json::json;
use std::{collections::HashMap, env, iter, sync::Arc};
use talk::Talk;
use tokio::sync::mpsc;

/// The sign-ins that run, by account.
pub type Logins = HashMap<AccountId, Followed>;

pub struct Followed {
    /// The last thing it said.
    news: Login,
    orders: mpsc::UnboundedSender<Order>,
    child: ChildId,
}

enum Order {
    Write(String),
    /// Something about the sign-in that its program does not know.
    Tell(String),
    /// Whoever holds the other end hears when it is over.
    Cancel(mpsc::Sender<()>),
}

pub fn routes(routes: &mut Routes) {
    routes.read::<accounts::SignIns>(|view, _| {
        Ok(view.app.logins.lock().values().map(|login| login.news.clone()).collect())
    });
    routes.call::<accounts::SignIn, _>(|ctx, Named { account_id }| async move { start(ctx.app, account_id) });
    routes.call::<accounts::SignInInput, _>(input);
    routes.call::<accounts::CancelSignIn, _>(
        |ctx, Named { account_id }| async move { cancel(ctx.app, account_id).await },
    );
    routes.open::<accounts::SignInTerminal>(terminals::sign_in, |view, asked| {
        terminals::state(view, TerminalId::SignIn(asked.account_id))
    });
}

/// The programs that sign an account in now.
pub fn signing_in(view: &View) -> Vec<(ChildId, AccountId)> {
    view.app.logins.lock().iter().map(|(account, login)| (login.child, *account)).collect()
}

/// Ends the sign-in of an account, if one runs, and waits until it is over.
pub async fn cancel(app: &'static App, account: AccountId) -> Result<Done> {
    let (over, mut hears) = mpsc::channel(1);
    if let Some(login) = app.logins.lock().get(&account) {
        let _ = login.orders.send(Order::Cancel(over));
    } else {
        drop(over);
    }
    hears.recv().await;
    terminals::cancel(app, TerminalId::SignIn(account)).await
}

/// What a sign-in runs, with the agent's own program where it names that, for an account whose credentials live in
/// `folder`.
fn command(provider: &Provider, login: &providers::Login, folder: Option<&str>) -> Result<Vec<String>> {
    let fill = |text: &String| {
        let text = folder.map_or_else(|| text.clone(), |folder| text.replace("{isolationDir}", folder));
        provider.places.fill(&text).unwrap_or(text)
    };
    match login.command.split_first() {
        Some((name, args)) if provider.is_named(name) => {
            let program = provider.installed()?;
            let own = iter::once(behind(&program.path)).chain(program.script.clone());
            Ok(own.chain(args.iter().map(fill)).collect())
        }
        Some(_) => Ok(login.command.iter().map(fill).collect()),
        None => refuse!({ "field": "login.command" }, "the login command is empty"),
    }
}

/// The variables of a sign-in, for an account whose credentials live in `folder`.
fn env(provider: &Provider, login: &providers::Login, folder: Option<&str>) -> Env {
    let own = login.env.iter().map(|(name, value)| {
        let value = folder.map_or_else(|| value.clone(), |folder| value.replace("{isolationDir}", folder));
        (name.clone(), Some(value))
    });
    provider.env(folder).into_iter().chain(own).collect()
}

/// What a shell starts with where an account signs in from it: a command, its variables and a folder. The agent's own
/// login may do so too, since the person sees all of it and types into it.
pub fn in_terminal(app: &'static App, id: AccountId) -> Result<(Vec<String>, Env, String)> {
    let account = app.read(|view| view.get::<Account>(id))?;
    let provider = app.providers.get(&account.provider_id)?;
    provider.is_on()?;
    let person = || env::home_dir().unwrap_or_default().to_string_lossy().into_owned();
    if linked::is_it(&account) {
        // It has a menu for that.
        let program = app.read(|view| linked::needed(view, &provider))?;
        return Ok((vec![program], linked::env(), person()));
    }
    let Some(login) = provider.login.as_ref().filter(|login| login.terminal) else {
        refuse!(
            {
                "says": "login-no-terminal", "name": provider.name, "accountId": id, "providerId": provider.id,
                "field": "login.terminal", "expected": true
            },
            "{} does not sign in from a terminal",
            provider.name
        );
    };
    if app.logins.lock().contains_key(&id) {
        return Err(running(&account));
    }
    prepare(app, &provider, &account);
    let folder = account.isolation_dir.as_deref();
    Ok((command(&provider, login, folder)?, env(&provider, login, folder), folder.map_or_else(person, String::from)))
}

/// The shell an account signed in from has ended. If it can work now, it may be as someone else, unless the sign-in was
/// `cancelled`.
pub fn left_terminal(app: &'static App, id: AccountId, cancelled: bool) {
    let found = app.write(|tx| {
        // It may have been removed meanwhile, with its folder.
        let Some(account) = tx.find::<Account>(id)? else { return Ok(None) };
        let provider = app.providers.get(&account.provider_id)?;
        let found = match linked::is_it(&account) {
            true => standing(tx, &provider, None)?,
            false => status(&provider, account.isolation_dir.as_deref()),
        };
        if cancelled || found == AccountStatus::Unauthenticated {
            look(tx, id, false)?;
            return Ok(None);
        }
        connect(tx, id, found)?;
        Ok(Some((account, provider)))
    });
    match found {
        Ok(Some((account, provider))) => read_models(app, account, provider, None),
        Ok(None) => {}
        Err(error) => log!("sign-in of {id}: {error:?}"),
    }
}

fn read_models(app: &'static App, account: Account, provider: Arc<Provider>, agent: Option<SignedIn>) {
    host::task::spawn(async move {
        if let Err(Error::Internal(error)) = models::read_signed_in(app, account, agent).await {
            log!("models of {}: {error:?}", provider.name);
        }
    });
}

fn running(account: &Account) -> Error {
    let message = format!("a login is already running for {}", account.label);
    Error::Because(message, json!({ "says": "login-running", "name": account.label, "accountId": account.id }))
}

fn start(app: &'static App, id: AccountId) -> Result<Done> {
    let account = app.read(|view| view.get::<Account>(id))?;
    let provider = app.providers.get(&account.provider_id)?;
    provider.is_on()?;
    let Some(login) = provider.login.as_ref().filter(|login| !login.terminal) else {
        refuse!(
            {
                "says": "login-no-command", "name": provider.name, "accountId": id, "providerId": provider.id,
                "field": "login"
            },
            "{} has no login command Boite can run",
            provider.name
        );
    };
    let Some(folder) = account.isolation_dir.clone() else {
        refuse!(
            {
                "says": "login-own-place", "account": account.label, "name": provider.name,
                "cli": provider.short_name, "accountId": id, "providerId": provider.id, "field": "isolationDir"
            },
            "{} uses {}'s own location: log it in with your own {} CLI, outside Boite",
            account.label, provider.name, provider.short_name
        );
    };
    let is_open = terminals::is_open(app, TerminalId::SignIn(id));
    if is_open || app.logins.lock().contains_key(&id) {
        return Err(running(&account));
    }
    prepare(app, &provider, &account);

    let mut talk = Talk::with(&provider, login);
    let (path, args) = match talk {
        // The agent itself is asked.
        Some(_) => (provider.installed()?.path.clone(), provider.args.clone()),
        None => {
            let mut words = command(&provider, login, Some(&folder))?;
            (words.remove(0), words)
        }
    };
    let env = env(&provider, login, Some(&folder));
    let scratch = scratch(&provider.quirks, Some(&folder));

    let (orders, hears) = mpsc::unbounded_channel();
    let news = Login { account_id: id, state: Running, output: String::new(), url: None, exit_code: None };
    let mut logins = app.logins.lock();
    if logins.contains_key(&id) {
        return Err(running(&account));
    }
    // The browser of the person, if it opened that.
    let left = Left::GoesOn;
    let spec = Spec { program: path, args, env, cwd: folder, scratch, left, ..Spec::default() };
    let mut errand = Errand::start(app, spec)?;
    logins.insert(id, Followed { news: news.clone(), orders, child: errand.id() });
    drop(logins);
    app.hub.lock().emit(&news);
    log!(Info, "Login started for account {id} of {}", provider.id);
    if let Some(talk) = &mut talk {
        errand.write(talk.open());
    }
    host::task::spawn(async move {
        let attempt = Attempt { app, account, provider, talk, news, orders: hears, agent: None };
        if let Err(error) = attempt.run(errand).await {
            log!("sign-in of {id}: {error:?}");
        }
    });
    Ok(DONE)
}

async fn input(ctx: Ctx, InputParams { account_id, text }: InputParams) -> Result<Done> {
    let app = ctx.app;
    let known = app.logins.lock().get(&account_id).map(|login| (login.news.url.clone(), login.orders.clone()));
    let Some((url, orders)) = known else {
        refuse!({ "says": "login-none", "accountId": account_id }, "no login is running for {account_id}");
    };
    let account = app.read(|view| view.get::<Account>(account_id))?;
    let provider = app.providers.get(&account.provider_id)?;
    let talk = provider.login.as_ref().and_then(|login| Talk::with(&provider, login));
    let field = |why: String| Error::Because(why, json!({ "accountId": account_id, "field": "text" }));
    match talk {
        // One that has just ended says so itself.
        None => drop(orders.send(Order::Write(text + "\n"))),
        Some(talk) if talk.is_codex() => {
            return Err(field("enter the displayed code on the Codex sign-in page".into()));
        }
        Some(_) => {
            let call = back::find(&text, url.as_deref()).map_err(field)?;
            host::task::spawn(async move { orders.send(Order::Tell(back::call(call).await)) });
        }
    }
    Ok(DONE)
}

/// A text without what only a terminal understands: colours, and links behind words.
pub fn plain(text: &str) -> String {
    let mut letters = text.chars().peekable();
    let mut plain = String::new();
    while let Some(letter) = letters.next() {
        match letter {
            '\x1b' => match letters.next() {
                // Up to the letter that names the order.
                Some('[') => drop(letters.by_ref().find(|letter| ('@'..='~').contains(letter))),
                // Up to the bell, or to `ESC \`.
                Some(']') => {
                    let end = letters.by_ref().find(|letter| matches!(letter, '\x07' | '\x1b'));
                    letters.next_if(|_| end == Some('\x1b'));
                }
                _ => {}
            },
            letter if letter.is_control() && letter != '\n' => {}
            letter => plain.push(letter),
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_loses_what_only_a_terminal_understands() {
        assert_eq!(plain("\x1b[1;32mOpen\x1b[0m \x1b]8;;https://a\x07here\x1b]8;;\x1b\\ now\r"), "Open here now");
    }
}
