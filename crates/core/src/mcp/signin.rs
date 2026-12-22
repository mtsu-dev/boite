//! The servers where a person signs in: the page that is open, the tokens that came of it, and their renewal, which
//! happens once however many ask at that moment.

use super::{
    end,
    link::Trouble,
    oauth::{self, Client, Found, Method, Source, Tokens},
    safe::{Grant, Safe},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    policy,
    router::{Ctx, Routes},
    secrets::check_link,
    server::{Body, whole},
    store::View,
    token,
};
use api::{
    Time,
    mcp::{
        Changed, Complete, CompleteParams, Disconnect, Failure, Server, ServerParams, SignIn, SignInState, Standing,
        Start, StartParams, Way,
    },
    policy::Rule,
};
use hyper::{
    Response, StatusCode, Uri,
    header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE},
};
use std::{collections::BTreeSet, time::Duration};
use tokio::time::sleep;

/// Where the page of a sign-in comes back to.
pub const ROUTE: &str = "/callback";
/// How long a person has to sign in.
const PATIENCE: Duration = Duration::from_secs(600);
/// A token is renewed when it has less than this left, in milliseconds.
const EARLY: i64 = 60_000;
/// Mail can be read through Boite, whatever a server or a person asks for.
const GMAIL: (&str, &str) =
    ("https://gmailmcp.googleapis.com/mcp/v1", "https://www.googleapis.com/auth/gmail.readonly");

/// How far the sign-in of a server is. It is gone with the core, unlike what came of it.
#[derive(Clone, Default)]
pub struct Attempt {
    open: Option<Open>,
    /// Boite may not register itself there, and whether the person's own client needs a secret.
    needs: Option<bool>,
    error: Option<String>,
}

/// A page that waits for the person.
#[derive(Clone)]
struct Open {
    /// The address of the server.
    server: String,
    page: String,
    redirect: String,
    state: String,
    verifier: String,
    found: Found,
    client: Client,
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Standing>(|view, ServerParams { id }| standing(view, &id));
    routes.call::<Start, _>(start);
    routes.call::<Complete, _>(complete);
    routes.call::<Disconnect, _>(disconnect);
}

/// A sign-in moved, and the clients look at the servers again.
fn say(app: &'static App) -> Result<()> {
    app.write(|tx| {
        tx.emit(&Changed {});
        Ok(())
    })
}

/// The address of a server where one signs in, and the client the person saved with it.
fn door(app: &'static App, id: &str) -> Result<(Server, String, api::mcp::OAuth)> {
    let server = app.read(|view| view.get::<Server>(id.to_string()))?;
    match &server.way {
        Way::Http { url, oauth: Some(oauth) } => Ok((server.clone(), url.clone(), oauth.clone())),
        _ => Err(Error::Invalid("id must be the id of a server where one signs in".into())),
    }
}

fn standing(view: &View, id: &str) -> Result<SignIn> {
    let app = view.app;
    let server = view.get::<Server>(id.to_string())?;
    let Attempt { open, needs, error } = app.mcp.attempts.lock().get(id).cloned().unwrap_or_default();
    let grant = app.mcp.safe.of(id).grant;
    let state = match (&open, &grant) {
        (Some(_), _) => SignInState::Pending,
        (None, Some(grant)) if grant.lost => SignInState::Reconnect,
        (None, Some(grant)) if grant.is_good(&server) => SignInState::Connected,
        _ => SignInState::Disconnected,
    };
    let is_in = state == SignInState::Connected;
    let tokens = grant.as_ref().filter(|_| is_in).and_then(|grant| grant.tokens.as_ref());
    Ok(SignIn {
        id: id.into(),
        state,
        redirect_uri: open.as_ref().map(|open| open.redirect.clone()).or(needs.map(|_| redirect(app))),
        url: open.map(|open| open.page),
        needs_client: needs.map(|_| true),
        needs_secret: needs.filter(|needs| *needs),
        insufficient_scope: grant.as_ref().filter(|grant| is_in && grant.wanted_scope.is_some()).map(|_| true),
        expires_at: tokens.and_then(|tokens| tokens.expires_at).map(Time),
        error,
    })
}

fn redirect(app: &App) -> String {
    format!("{}{ROUTE}", app.url)
}

/// Finds out where one signs in and has the page ready. Whoever asked opens it.
async fn start(Ctx { app, client, .. }: Ctx, StartParams { id, client: given }: StartParams) -> Result<SignIn> {
    policy::check(Rule::Mcp)?;
    if given.as_ref().is_some_and(|given| given.secret.is_some()) {
        check_link(app, Some(client))?;
    }
    let (_, url, saved) = door(app, &id)?;
    app.mcp.attempts.lock().remove(&id);
    let redirect = redirect(app);
    let mine = app.mcp.safe.of(&id).grant.filter(|grant| grant.url == url).unwrap_or_default();
    let found = oauth::discover(&url).await;
    let ready = async {
        let found = found?;
        let known = mine.clients.get(&found.desk.issuer);
        let client = match choose(&found, given, saved.client_id.as_deref(), known, &redirect)? {
            Some(client) => client,
            None => match oauth::register(&found.desk, &redirect).await? {
                Some(client) => client,
                None => return Ok::<_, Error>((oauth::method(&found.desk, false).is_none(), None)),
            },
        };
        let (state, (verifier, shown)) = (token::new(), oauth::pkce());
        let scope = scope(&url, saved.scope.as_deref(), &found, mine.wanted_scope.as_deref());
        let page = oauth::page(&found, &client.client_id, &redirect, &state, &shown, scope.as_deref());
        let server = url.clone();
        Ok((false, Some(Open { server, page, redirect, state, verifier, found, client })))
    };
    let attempt = match ready.await {
        Ok((secret, None)) => Attempt { needs: Some(secret), ..Attempt::default() },
        Ok((_, open)) => {
            // The client stays, or the next sign-in would register another.
            if let Some(Open { client, found, .. }) = &open {
                Safe::change(app, |held| {
                    let grant = held.servers.entry(id.clone()).or_default().grant.get_or_insert_default();
                    if grant.url != url {
                        *grant = Grant { url: url.clone(), ..Grant::default() };
                    }
                    grant.clients.insert(found.desk.issuer.clone(), client.clone());
                })?;
            }
            Attempt { open, ..Attempt::default() }
        }
        Err(error) => {
            let why = Error::Refused(format!("The sign-in could not begin. {}", error.problem().message));
            say(app)?;
            return Err(why);
        }
    };
    let state = attempt.open.as_ref().map(|open| open.state.clone());
    app.mcp.attempts.lock().insert(id.clone(), attempt);
    if let Some(state) = state {
        tokio::spawn(async move {
            sleep(PATIENCE).await;
            if let Some(id) = finds(app, &state) {
                fail(app, &id, "Nobody signed in within ten minutes.");
            }
        });
    }
    say(app)?;
    app.read(|view| standing(view, &id))
}

/// The person brings the address on which the page ended, for a browser that could not come back by itself.
async fn complete(Ctx { app, .. }: Ctx, CompleteParams { id, callback }: CompleteParams) -> Result<SignIn> {
    let fields = oauth::query(&callback);
    if fields.get("state").and_then(|state| finds(app, state)).is_none_or(|found| found != id) {
        return Err(Error::Invalid("callback must be the address on which the page of this sign-in ended".into()));
    }
    finish(app, &callback).await;
    app.read(|view| standing(view, &id))
}

/// The client to go there with, in the order of the specification. `None` when Boite has to register itself.
fn choose(
    found: &Found,
    given: Option<api::mcp::Client>,
    saved: Option<&str>,
    known: Option<&Client>,
    redirect: &str,
) -> Result<Option<Client>> {
    let made = |client_id: &str, client_secret, auth_method, source| Client {
        client_id: client_id.into(),
        client_secret,
        auth_method,
        source,
        redirect_uri: None,
    };
    if let Some(given) = given {
        let secret = given.secret.filter(|secret| !secret.is_empty());
        let Some(method) = oauth::method(&found.desk, secret.is_some()) else {
            let what = if secret.is_some() { "takes no secret that Boite can send" } else { "needs a client secret" };
            refuse!("{} {what}.", found.desk.issuer);
        };
        return Ok(Some(made(&given.id, secret, method, Source::User)));
    }
    if let Some(saved) = saved {
        let same = known.filter(|known| known.client_id == saved).cloned();
        return Ok(Some(same.unwrap_or_else(|| made(saved, None, Method::None, Source::Preset))));
    }
    let good = |known: &&Client| {
        known.source == Source::User || known.source == Source::Dcr && known.redirect_uri.as_deref() == Some(redirect)
    };
    Ok(known.filter(good).cloned())
}

/// What to ask for: what the person saved, else what the server wants, and what it missed since.
fn scope(url: &str, saved: Option<&str>, found: &Found, wanted: Option<&str>) -> Option<String> {
    if url == GMAIL.0 {
        return Some(GMAIL.1.into());
    }
    let mut asked = saved.or(found.scope.as_deref()).into_iter().chain(wanted).collect::<Vec<_>>().join(" ");
    if saved.is_none() && !asked.is_empty() && found.desk.scopes.iter().any(|scope| scope == "offline_access") {
        asked += " offline_access";
    }
    let mut seen = BTreeSet::new();
    let words = asked.split_whitespace().filter(|word| seen.insert(*word)).collect::<Vec<_>>();
    (!words.is_empty()).then(|| words.join(" "))
}

/// The server whose page has this `state`.
fn finds(app: &App, state: &str) -> Option<String> {
    let attempts = app.mcp.attempts.lock();
    let is_it = |attempt: &Attempt| attempt.open.as_ref().is_some_and(|open| open.state == state);
    attempts.iter().find(|(_, attempt)| is_it(attempt)).map(|(id, _)| id.clone())
}

fn fail(app: &'static App, id: &str, why: &str) {
    app.mcp.attempts.lock().insert(id.into(), Attempt { error: Some(why.into()), ..Attempt::default() });
    if let Err(error) = say(app) {
        log!("mcp: {error:?}");
    }
}

/// The browser of the person comes back. It is shown whether that worked, and nothing of what it brought.
pub async fn come_back(app: &'static App, uri: &Uri) -> Response<Body> {
    let (status, words) = match finish(app, &uri.to_string()).await {
        Some(true) => (StatusCode::OK, "You are signed in. You can close this page and go back to Boite."),
        Some(false) => (StatusCode::BAD_REQUEST, "The sign-in did not go through. Boite says why."),
        None => (StatusCode::NOT_FOUND, "No sign-in waits for this page. Start again in Boite."),
    };
    let page = format!("<!doctype html><meta charset=utf-8><title>Boite</title><p>{words}");
    let response = Response::builder().status(status).header(CONTENT_TYPE, "text/html; charset=utf-8");
    let response = response.header(CONTENT_SECURITY_POLICY, "default-src 'none'");
    response.body(whole(page)).expect("its headers are written here")
}

/// Changes the code of an address that a page came back to into tokens. `None` when no page has its `state`.
async fn finish(app: &'static App, address: &str) -> Option<bool> {
    let fields = oauth::query(address);
    let id = finds(app, fields.get("state")?)?;
    // It is good for one answer.
    let open = app.mcp.attempts.lock().get_mut(&id)?.open.take()?;
    let signed_in = async {
        let desk = &open.found.desk;
        let code = oauth::returned(&fields, desk)?;
        let asked = [
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &open.redirect),
            ("code_verifier", &open.verifier),
            ("resource", &open.found.resource),
        ];
        let tokens = match oauth::tokens(&desk.tokens, &open.client, &asked, Time::now().0).await? {
            Ok(tokens) => tokens,
            Err(why) => refuse!("{} gives no token: {}.", desk.issuer, why.0),
        };
        if door(app, &id)?.1 != open.server {
            refuse!("The server changed while you signed in.");
        }
        Safe::change(app, |held| {
            let grant = held.servers.entry(id.clone()).or_default().grant.get_or_insert_default();
            grant.resource = open.found.resource.clone();
            grant.issuer = desk.issuer.clone();
            grant.token_endpoint = desk.tokens.clone();
            grant.revocation_endpoint = desk.revoke.clone();
            grant.tokens = Some(tokens);
            (grant.lost, grant.wanted_scope) = (false, None);
        })?;
        app.mcp.attempts.lock().remove(&id);
        app.write(|tx| {
            end(tx, &id);
            tx.emit(&Changed {});
            Ok(())
        })
    };
    match signed_in.await {
        Ok(()) => Some(true),
        Err(error) => {
            fail(app, &id, &error.problem().message);
            Some(false)
        }
    }
}

/// Gives up a sign-in that is open, else signs out. The clients stay: they are good for the next sign-in.
async fn disconnect(Ctx { app, .. }: Ctx, ServerParams { id }: ServerParams) -> Result<SignIn> {
    app.read(|view| view.get::<Server>(id.clone()).map(drop))?;
    let left = app.mcp.attempts.lock().remove(&id);
    if left.is_none_or(|left| left.open.is_none()) {
        Safe::change(app, |held| {
            if let Some(grant) = held.servers.get_mut(&id).and_then(|own| own.grant.as_mut()) {
                forget(grant);
            }
        })?;
        app.write(|tx| {
            end(tx, &id);
            Ok(())
        })?;
    }
    say(app)?;
    app.read(|view| standing(view, &id))
}

/// Its tokens are good for nothing from now on, there as here.
pub fn forget(grant: &mut Grant) {
    (grant.lost, grant.wanted_scope) = (false, None);
    let Some(tokens) = grant.tokens.take() else { return };
    let client = grant.clients.get(&grant.issuer);
    let (Some(address), Some(client)) = (&grant.revocation_endpoint, client) else { return };
    if !policy::forbids(Rule::Mcp) {
        let token = tokens.refresh_token.unwrap_or(tokens.access_token);
        tokio::spawn(oauth::revoke(address.clone(), client.clone(), token));
    }
}

fn signed_out() -> Trouble {
    Trouble::new(
        Failure::SignIn,
        "Nobody is signed in there any more: the user signs in again in Settings, MCP Servers.",
    )
}

/// The token for a server where one signs in. One that ends soon, or that the server just `refused`, is renewed first.
pub async fn token(app: &'static App, server: &Server, refused: Option<&str>) -> std::result::Result<String, Trouble> {
    let now = || app.mcp.safe.of(&server.id).grant.filter(|grant| grant.is_good(server)).and_then(|grant| grant.tokens);
    let is_good = |tokens: &Tokens| {
        refused != Some(&*tokens.access_token) && tokens.expires_at.is_none_or(|end| end - EARLY > Time::now().0)
    };
    let tokens = now().ok_or_else(signed_out)?;
    if is_good(&tokens) {
        return Ok(tokens.access_token);
    }
    let renewed = app.mcp.renewals.get(server.id.clone(), async {
        // Somebody else may have just done it.
        match now() {
            Some(tokens) if is_good(&tokens) => Ok(Some(tokens)),
            Some(tokens) => renew(app, server, tokens).await,
            None => Ok(None),
        }
    });
    renewed.await?.map(|tokens| tokens.access_token).ok_or_else(signed_out)
}

/// Renews the token of a server. `None` once the person has to sign in again.
async fn renew(app: &'static App, server: &Server, before: Tokens) -> Result<Option<Tokens>> {
    let Some(grant) = app.mcp.safe.of(&server.id).grant else { return Ok(None) };
    let renewed = match (&before.refresh_token, grant.clients.get(&grant.issuer)) {
        (Some(with), Some(client)) => {
            let mut asked = vec![("grant_type", "refresh_token"), ("refresh_token", with)];
            asked.push(("resource", &grant.resource));
            match oauth::tokens(&grant.token_endpoint, client, &asked, Time::now().0).await? {
                Ok(tokens) => Some(tokens),
                Err(why) if why.is_final() => None,
                Err(why) => refuse!("{} does not renew the token: {}.", grant.issuer, why.0),
            }
        }
        _ => None,
    };
    // A server that keeps its token does not say it again.
    let renewed =
        renewed.map(|tokens| Tokens { refresh_token: tokens.refresh_token.or(before.refresh_token), ..tokens });
    Safe::change(app, |held| {
        let grant = held.servers.get_mut(&server.id).and_then(|own| own.grant.as_mut());
        if let Some(grant) =
            grant.filter(|now| now.tokens.as_ref().is_some_and(|now| now.access_token == before.access_token))
        {
            grant.lost = renewed.is_none();
            grant.tokens = renewed.clone();
        }
    })?;
    if renewed.is_none() {
        say(app)?;
    }
    Ok(renewed)
}

/// A server wants more than it was asked for. The next sign-in asks for it.
pub fn wants(app: &'static App, id: &str, scope: &str) {
    let kept = Safe::change(app, |held| {
        if let Some(grant) = held.servers.get_mut(id).and_then(|own| own.grant.as_mut()) {
            let before = grant.wanted_scope.take().unwrap_or_default();
            grant.wanted_scope = Some(format!("{before} {scope}").trim().into());
        }
    });
    if let Err(error) = kept.and_then(|()| say(app)) {
        log!("mcp: {error:?}");
    }
}
