//! Signing in: the agent's own sign-in runs to its end, and the person follows it from wherever they are.
//!
//! It gives an address to open. Some also give a code to type there, some ask for the one that the page shows, and
//! some wait for the browser to come back to an address of this very machine, which a phone cannot reach: the person
//! pastes that address, and it is called from here.

use super::{prepare, set_status, status};
use crate::{
    App,
    errand::{Errand, Said},
    error::{Error, Result, log, refuse},
    limits,
    providers::{self, Provider, behind, models},
    router::{Ctx, Routes},
    store::Tx,
    terminals,
};
use agents::{
    Env, Out,
    rpc::{self, Message, Rpc},
};
use api::{
    AccountId, DONE, Done,
    accounts::{
        self, Account, AccountStatus, InputParams, Login,
        LoginState::{self, Failed, Running},
        Named,
    },
    terminals::TerminalId,
};
use host::Spec;
use serde_json::{Value, json};
use std::{collections::HashMap, env, iter, mem::take, sync::Arc, time::Duration};
use tokio::{
    io::AsyncWriteExt,
    net::TcpStream,
    sync::mpsc,
    time::{Instant, sleep_until, timeout},
};

/// How long the person has. The codes themselves do not live longer.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

/// The sign-ins that run, by account.
pub type Logins = HashMap<AccountId, Followed>;

pub struct Followed {
    /// The last thing it said.
    news: Login,
    orders: mpsc::UnboundedSender<Order>,
}

enum Order {
    Write(String),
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

/// What a sign-in runs, with the agent's own program where it names that.
fn command(provider: &Provider, login: &providers::Login) -> Result<Vec<String>> {
    let program = provider.installed()?;
    let fill = |text: &String| provider.places.fill(text).unwrap_or_else(|| text.clone());
    match login.command.split_first() {
        Some((name, args)) if provider.is_named(name) => {
            Ok(iter::once(behind(&program.path)).chain(program.script.iter().chain(args).cloned()).collect())
        }
        Some(_) => Ok(login.command.iter().map(fill).collect()),
        None => refuse!("{} has no sign-in that Boite can run.", provider.name),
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
    let Some(login) = provider.login.as_ref().filter(|login| login.terminal) else {
        refuse!("{} does not sign in from a terminal.", provider.name);
    };
    if app.logins.lock().contains_key(&id) {
        refuse!("{} is already being signed in.", account.label);
    }
    prepare(&provider, &account);
    let folder = account.isolation_dir.as_deref();
    let home = || env::home_dir().unwrap_or_default().to_string_lossy().into_owned();
    Ok((command(&provider, login)?, env(&provider, login, folder), folder.map_or_else(home, String::from)))
}

/// The shell an account signed in from has ended. If it can work now, it may be as someone else, unless the sign-in was
/// `cancelled`.
pub fn left_terminal(app: &'static App, id: AccountId, cancelled: bool) {
    let found = app.write(|tx| {
        // It may have been removed meanwhile, with its folder.
        let Some(account) = tx.find::<Account>(id)? else { return Ok(None) };
        let provider = app.providers.get(&account.provider_id)?;
        let found = status(&provider, account.isolation_dir.as_deref());
        if cancelled || found == AccountStatus::Unauthenticated {
            set_status(tx, id, found)?;
            return Ok(None);
        }
        connect(tx, id, found)?;
        Ok(Some((account, provider)))
    });
    match found {
        Ok(Some((account, provider))) => read_models(app, account, provider),
        Ok(None) => {}
        Err(error) => log!("sign-in of {id}: {error:?}"),
    }
}

fn connect(tx: &mut Tx, id: AccountId, found: AccountStatus) -> Result<()> {
    tx.edit(id, |account: &mut Account| {
        account.status = found;
        account.login_revision = Some(String::from_utf8_lossy(&api::random::<12>("")).into());
    })?;
    limits::forget(tx, id, false)
}

fn read_models(app: &'static App, account: Account, provider: Arc<Provider>) {
    tokio::spawn(async move {
        if let Err(Error::Internal(error)) = models::read(app, account, true).await {
            log!("models of {}: {error:?}", provider.name);
        }
    });
}

fn start(app: &'static App, id: AccountId) -> Result<Done> {
    let account = app.read(|view| view.get::<Account>(id))?;
    let provider = app.providers.get(&account.provider_id)?;
    let program = provider.installed()?;
    let Some(folder) = account.isolation_dir.clone() else {
        refuse!("{} is the login that {} already uses: sign in with it, outside Boite.", account.label, provider.name);
    };
    let Some(login) = &provider.login else { refuse!("{} has no sign-in that Boite can run.", provider.name) };
    if login.terminal {
        refuse!("{} signs in from a terminal: open that of {}.", provider.name, account.label);
    }
    prepare(&provider, &account);

    let mut talk = match &login.acp {
        _ if provider.speaks == "codex-appserver" => Some(Talk::new(Way::Codex)),
        Some(acp) => Some(Talk::new(Way::Acp(acp.method_id.clone()))),
        None => None,
    };
    let (path, args) = match talk {
        // The agent itself is asked.
        Some(_) => (program.path.clone(), provider.args.clone()),
        None => {
            let mut words = command(&provider, login)?;
            (words.remove(0), words)
        }
    };
    let env = env(&provider, login, Some(&folder));

    let (orders, hears) = mpsc::unbounded_channel();
    let news = Login { account_id: id, state: Running, output: String::new(), url: None, exit_code: None };
    let mut logins = app.logins.lock();
    if logins.contains_key(&id) {
        refuse!("{} is already being signed in.", account.label);
    }
    let mut errand = Errand::start(app, Spec { program: path, args, env, cwd: folder, ..Spec::default() })?;
    logins.insert(id, Followed { news: news.clone(), orders });
    drop(logins);
    app.hub.lock().emit(&news);
    if let Some(talk) = &mut talk {
        errand.write(talk.open());
    }
    tokio::spawn(async move {
        let mut attempt = Attempt { app, account, provider, errand, talk, news };
        let mut cancelled = None;
        let ended = attempt.follow(hears, &mut cancelled).await;
        if let Err(error) = attempt.end(ended) {
            log!("sign-in of {id}: {error:?}");
        }
        drop(cancelled);
    });
    Ok(DONE)
}

async fn input(ctx: Ctx, InputParams { account_id, text }: InputParams) -> Result<Done> {
    let (asks, url, orders) = match ctx.app.logins.lock().get(&account_id) {
        Some(login) => {
            let account = ctx.app.read(|view| view.get::<Account>(account_id))?;
            let provider = ctx.app.providers.get(&account.provider_id)?;
            let asks = provider.login.as_ref().is_some_and(|login| login.acp.is_none());
            (asks && provider.speaks != "codex-appserver", login.news.url.clone(), login.orders.clone())
        }
        None => refuse!("No sign-in is running for this account."),
    };
    if asks {
        // One that has just ended says so itself.
        let _ = orders.send(Order::Write(text + "\n"));
        return Ok(DONE);
    }
    let Some((address, path)) = way_back(text.trim(), url.as_deref().unwrap_or_default()) else {
        refuse!("Paste the whole address that the browser came back to after the sign-in.");
    };
    let call = async {
        let mut stream = TcpStream::connect(address).await?;
        stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes()).await?;
        // It has read the request once it answers anything.
        stream.readable().await
    };
    match timeout(Duration::from_secs(10), call).await {
        Ok(Ok(())) => Ok(DONE),
        _ => refuse!("The sign-in no longer waits at {address}. Start it again."),
    }
}

/// Splits an address of this machine that a browser was sent back to, if it is the one the link of the sign-in
/// announced. Nothing else is ever called.
fn way_back<'a>(pasted: &'a str, link: &str) -> Option<(&'a str, &'a str)> {
    let rest = pasted.strip_prefix("http://")?;
    let (address, path) = rest.split_at(rest.find('/')?);
    let is_here = ["127.0.0.1:", "localhost:", "[::1]:"].iter().any(|here| address.starts_with(here));
    let route = pasted.split(['?', '#']).next()?;
    let written = route.replace(':', "%3A").replace('/', "%2F");
    let announced = link.split(['?', '&']).filter_map(|part| part.split_once('='));
    let mut announced = announced.filter(|(name, _)| matches!(*name, "redirect_uri" | "redirect_url"));
    let is_it = announced.any(|(_, value)| value == route || value.eq_ignore_ascii_case(&written));
    let is_line = !pasted.contains(|letter: char| letter.is_whitespace() || letter.is_control());
    (is_here && is_it && is_line).then_some((address, path))
}

struct Attempt {
    app: &'static App,
    account: Account,
    provider: Arc<Provider>,
    errand: Errand,
    talk: Option<Talk>,
    news: Login,
}

/// Why a sign-in failed, and the code its program ended with.
type Ended = Result<(), (String, i32)>;

impl Attempt {
    /// Until it is signed in, or will not be. Whoever cancels it goes to `cancelled`, and waits there.
    async fn follow(
        &mut self,
        mut orders: mpsc::UnboundedReceiver<Order>,
        cancelled: &mut Option<mpsc::Sender<()>>,
    ) -> Ended {
        let end = Instant::now() + PATIENCE;
        loop {
            tokio::select! {
                said = self.errand.next() => match (said, &mut self.talk) {
                    (Said::Line(line), Some(talk)) => {
                        let mut out = Out::default();
                        match talk.hear(&line, &mut out) {
                            Heard::Nothing => {}
                            Heard::Text(text) => self.tell(&text),
                            Heard::Ended(ended) => return ended.map_err(|why| (why, 1)),
                        }
                        self.errand.write(out.stdin);
                    }
                    (Said::Line(line) | Said::Complaint(line), _) => self.tell(&line),
                    (Said::Ended { code: Some(0) }, None) => return Ok(()),
                    (Said::Ended { code }, _) => return Err((take(&mut self.news.output), code.unwrap_or(1).max(1))),
                },
                order = orders.recv() => match order {
                    Some(Order::Write(text)) => self.errand.write(text),
                    Some(Order::Cancel(over)) => {
                        *cancelled = Some(over);
                        return Err(("The sign-in was cancelled.".into(), 1));
                    }
                    None => return Err((String::new(), 1)),
                },
                () = sleep_until(end) => return Err(("The sign-in took too long. Start it again.".into(), 1)),
            }
        }
    }

    fn tell(&mut self, text: &str) {
        let text = plain(text);
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // The terms of use may come first: the first address stands until one that looks like a sign-in.
        if let Some(link) = text.split_whitespace().find(|word| word.starts_with("https://"))
            && self.news.url.as_ref().is_none_or(|known| !signs_in(known) && signs_in(link))
        {
            self.news.url = Some(link.into());
        }
        self.news.output = text.into();
        if let Some(login) = self.app.logins.lock().get_mut(&self.account.id) {
            login.news = self.news.clone();
        }
        self.app.hub.lock().emit(&self.news);
    }

    fn end(self, ended: Ended) -> Result<()> {
        let Self { app, account, provider, errand, mut news, .. } = self;
        drop(errand);
        app.logins.lock().remove(&account.id);
        let connected = app.write(|tx| {
            let found = status(&provider, account.isolation_dir.as_deref());
            let ended = ended.and_then(|()| match found {
                AccountStatus::Unauthenticated => {
                    Err(("The sign-in ended, but the agent is not signed in. Try again.".into(), 1))
                }
                _ => Ok(()),
            });
            match ended {
                Ok(()) => {
                    (news.state, news.exit_code) = (LoginState::Done, Some(0));
                    connect(tx, account.id, found)?;
                }
                Err((why, code)) => (news.state, news.output, news.exit_code) = (Failed, why, Some(code)),
            }
            tx.emit(&news);
            Ok(news.state == LoginState::Done)
        })?;
        if connected {
            read_models(app, account, provider);
        }
        Ok(())
    }
}

fn signs_in(link: &str) -> bool {
    let link = link.to_lowercase();
    ["auth", "redirect_uri", "client_id", "user_code", "/device", "/login"].iter().any(|word| link.contains(word))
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

/// A sign-in that is a request to the agent, not a program of its own.
struct Talk {
    way: Way,
    rpc: Rpc<Step>,
}

enum Way {
    /// ACP, with the method of signing in that Boite wants. The agent writes the address on its error stream.
    Acp(String),
    /// Codex, which answers with an address and a code to type there.
    Codex,
}

enum Step {
    Greeting,
    SigningIn,
}

enum Heard {
    Nothing,
    Text(String),
    Ended(Result<(), String>),
}

impl Talk {
    fn new(way: Way) -> Self {
        Self { way, rpc: Rpc::default() }
    }

    fn open(&mut self) -> String {
        let mut out = Out::default();
        let info = json!({ "name": "boite", "title": "Boite", "version": *crate::update::VERSION });
        let hello = match self.way {
            Way::Acp(_) => json!({ "protocolVersion": 1, "clientCapabilities": {}, "clientInfo": info }),
            Way::Codex => json!({ "clientInfo": info, "capabilities": null }),
        };
        self.rpc.ask(&mut out, "initialize", hello, Step::Greeting);
        out.stdin
    }

    fn hear(&mut self, line: &str, out: &mut Out) -> Heard {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        match (self.rpc.read(line), &self.way) {
            (Some(Message::Answer { result: Err(fault), .. }), _) => Heard::Ended(Err(fault.message)),
            (Some(Message::Answer { to: Step::Greeting, .. }), Way::Acp(method)) => {
                self.rpc.ask(out, "authenticate", json!({ "methodId": method }), Step::SigningIn);
                Heard::Nothing
            }
            (Some(Message::Answer { to: Step::Greeting, .. }), Way::Codex) => {
                rpc::notify(out, "initialized", json!({}));
                self.rpc.ask(out, "account/login/start", json!({ "type": "chatgptDeviceCode" }), Step::SigningIn);
                Heard::Nothing
            }
            (Some(Message::Answer { to: Step::SigningIn, .. }), Way::Acp(_)) => Heard::Ended(Ok(())),
            (Some(Message::Answer { to: Step::SigningIn, result: Ok(given) }), Way::Codex) => {
                Heard::Text(format!("{}\n{}", text(&given["verificationUrl"]), text(&given["userCode"])))
            }
            (Some(Message::Notice { method, params }), Way::Codex) if method == "account/login/completed" => {
                let refused =
                    || params["error"].as_str().unwrap_or("Codex refused the sign-in. Try again.").to_string();
                Heard::Ended(if params["success"] == json!(true) { Ok(()) } else { Err(refused()) })
            }
            // An agent that signs in has nothing to ask of a client.
            (Some(Message::Request { id, method, .. }), _) => {
                rpc::refuse(out, &id, -32601, &format!("no {method} during a sign-in"));
                Heard::Nothing
            }
            // Some print a line of text among their messages.
            (None, _) if !line.starts_with('{') => Heard::Text(line.into()),
            _ => Heard::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_announced_address_is_called() {
        let link = "https://a.example/auth?client_id=1&redirect_uri=http%3A%2F%2F127.0.0.1%3A4100%2Fback&state=2";
        assert_eq!(way_back("http://127.0.0.1:4100/back?code=3", link), Some(("127.0.0.1:4100", "/back?code=3")));
        for other in [
            "http://127.0.0.1:4101/back?code=3",
            "http://127.0.0.1:4100/else?code=3",
            "http://example.com/back?code=3",
            "https://127.0.0.1:4100/back?code=3",
            "http://127.0.0.1:4100/back?code=3\r\nX: 1",
            "3",
        ] {
            assert_eq!(way_back(other, link), None, "{other}");
        }
    }

    #[test]
    fn a_line_loses_what_only_a_terminal_understands() {
        assert_eq!(plain("\x1b[1;32mOpen\x1b[0m \x1b]8;;https://a\x07here\x1b]8;;\x1b\\ now\r"), "Open here now");
    }
}
