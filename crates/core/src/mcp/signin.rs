//! The servers where a person signs in: what happens from the moment they want to until the page came back, and what
//! they are told of it.

use super::{
    changed,
    discover::{Found, discover},
    end, installed, landing,
    oauth::{self, Source},
    page::{Needs, Page, Ready, choose, grant_for, look, whole},
    safe::{Grant, Safe},
    tokens::{forget, revoke, take},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    policy,
    router::{Ctx, Routes},
    secrets::check_link,
    server::LOOPBACK,
    store::View,
};
use api::{
    ById, Time,
    mcp::{Complete, CompleteParams, Disconnect, Server, SignIn, SignInState, Standing, Start, StartParams, Way},
    policy::Rule,
};
use hyper::Uri;
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::oneshot::{self, error::TryRecvError};

/// The longest address that comes back.
const LONGEST: usize = 32 << 10;

/// How far the sign-in of a server is. It is gone with the core, unlike what came of it.
#[derive(Default)]
pub struct Attempt {
    now: Option<Now>,
    needs: Option<Needs>,
    error: Option<String>,
    /// When its token was renewed last, or was meant to be.
    pub tried: i64,
}

/// What goes on. Whoever takes it away ends it: the other end hears that the sender is gone.
enum Now {
    /// Boite finds out where one signs in.
    Looking { _goes_on: oneshot::Sender<()> },
    /// The page is there, and the person has to come back from it.
    Waiting { page: Arc<Page>, is_settling: bool, _is_open: oneshot::Sender<()> },
}

/// What a page that came back was.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Came {
    In,
    Failed,
    /// It is of no sign-in that waits.
    Astray,
}

impl Attempt {
    /// Its page, until somebody comes back from it.
    fn waiting(&self) -> Option<&Arc<Page>> {
        match &self.now {
            Some(Now::Waiting { page, is_settling: false, .. }) => Some(page),
            _ => None,
        }
    }

    fn is_of(&self, state: &str) -> bool {
        matches!(&self.now, Some(Now::Waiting { page, .. }) if page.state == state)
    }

    /// Nothing goes on any more.
    fn over(&self, error: Option<String>) -> Self {
        Self { error, tried: self.tried, ..Self::default() }
    }

    /// Its token was renewed, or why it was not.
    pub fn renewed(&mut self, error: Option<String>) {
        self.error = error;
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Standing>(|view, ById { id }| standing(view, &id));
    routes.call::<Start, _>(start);
    routes.call::<Complete, _>(complete);
    routes.call::<Disconnect, _>(disconnect);
}

/// A sign-in moved, and the clients look at the servers again.
pub fn say(app: &'static App) -> Result<()> {
    app.write(|tx| {
        changed(tx);
        Ok(())
    })
}

/// The address of a server where one signs in, and the client the person saved with it.
pub fn door(app: &'static App, id: &str) -> Result<(Server, String, api::mcp::OAuth)> {
    let server = app.read(|view| installed(view, id))?;
    match &server.way {
        Way::Http { url, oauth: Some(oauth) } => Ok((server.clone(), url.clone(), oauth.clone())),
        _ => Err(Error::Invalid("id must be an installed HTTP server with oauth".into())),
    }
}

fn standing(view: &View, id: &str) -> Result<SignIn> {
    let server = installed(view, id)?;
    let mut said = SignIn { id: id.into(), ..SignIn::default() };
    let needs = {
        let attempts = view.app.mcp.attempts.lock();
        let attempt = attempts.get(id);
        said.error = attempt.and_then(|attempt| attempt.error.clone());
        match attempt.and_then(|attempt| attempt.now.as_ref()) {
            Some(now) => {
                (said.state, said.error) = (SignInState::Pending, None);
                if let Now::Waiting { page, .. } = now {
                    said.url = Some(page.address.clone());
                    said.redirect_uri = Some(landing::redirect(page.port));
                }
                return Ok(said);
            }
            None => attempt.and_then(|attempt| attempt.needs.clone()),
        }
    };
    let Way::Http { url, oauth: Some(_) } = &server.way else { return Ok(said) };
    let grant = view.app.mcp.safe.of(id).grant.filter(|grant| grant.url == *url).unwrap_or_default();
    if let Some(tokens) = grant.live() {
        said.state = SignInState::Connected;
        said.expires_at = tokens.expires_at.map(Time);
        said.insufficient_scope = grant.insufficient_scope.then_some(true);
    } else if grant.lost {
        said.state = SignInState::Reconnect;
    } else if let Some(Needs { redirect, has_secret }) = needs {
        (said.needs_client, said.redirect_uri) = (Some(true), Some(redirect));
        said.needs_secret = has_secret.then_some(true);
    }
    Ok(said)
}

/// Finds out where one signs in and has the page ready. Whoever asked opens it.
pub async fn start(Ctx { app, client, .. }: Ctx, StartParams { id, client: given }: StartParams) -> Result<SignIn> {
    policy::check(Rule::Mcp)?;
    if given.as_ref().is_some_and(|given| given.secret.is_some()) {
        check_link(
            app,
            Some(client),
            "mcp.oauth.start: a client secret does not travel in plain outside a private network",
        )?;
    }
    let (server, url, saved) = door(app, &id)?;
    let given = given.map(whole).transpose()?;
    let (goes_on, mut given_up) = oneshot::channel();
    let asked = {
        let mut attempts = app.mcp.attempts.lock();
        let attempt = attempts.entry(id.clone()).or_default();
        // What the person was asked for comes back with a failure, for they may have forgotten the secret.
        let asked = attempt.needs.take().filter(|_| given.is_some());
        *attempt = Attempt { now: Some(Now::Looking { _goes_on: goes_on }), ..attempt.over(None) };
        asked
    };
    let ready = tokio::select! {
        ready = look(app, &id, &url, &saved, given) => ready,
        // They changed their mind, and have heard so.
        _ = &mut given_up => return app.read(|view| standing(view, &id)),
    };
    let failed = {
        let mut attempts = app.mcp.attempts.lock();
        let Some(attempt) = attempts.get_mut(&id).filter(|_| given_up.try_recv() == Err(TryRecvError::Empty)) else {
            drop(attempts);
            return app.read(|view| standing(view, &id));
        };
        *attempt = attempt.over(None);
        match ready {
            Ok(Ready::Needs(needs)) => {
                attempt.needs = Some(needs);
                None
            }
            Ok(Ready::Page(page, landing)) => {
                let (is_open, over) = oneshot::channel();
                landing.wait(app, id.clone(), page.state.clone(), over);
                attempt.now = Some(Now::Waiting { page, is_settling: false, _is_open: is_open });
                None
            }
            Err(error) => {
                let why = error.problem().message;
                attempt.needs = asked;
                // That one stays true after the page was read.
                attempt.error = matches!(error, Error::Because(..)).then(|| why.clone());
                Some(Error::Unavailable(format!("Could not start the sign-in to {}: {why}", server.name)))
            }
        }
    };
    say(app)?;
    failed.map_or_else(|| app.read(|view| standing(view, &id)), Err)
}

/// Has a server signed in at with the client of its person, unless it has one already and this may not `replace` it.
/// The tokens that another client got are given up.
pub async fn keep_client(app: &'static App, id: &str, given: api::mcp::Client, replaces: bool) -> Result<bool> {
    policy::check(Rule::Mcp)?;
    let (server, url, _) = door(app, id)?;
    let name = &server.name;
    let found = discover(&url).await;
    let found = found.map_err(|error| {
        Error::Unavailable(format!("Could not reach the sign-in of {name}: {}", error.problem().message))
    })?;
    let client = choose(&found, Some(whole(given)?), None, None, "").ok().flatten();
    let client = client
        .ok_or_else(|| Error::Unavailable(format!("The sign-in of {name} takes no client secret Boite can send")))?;
    let issuer = found.desk.issuer;
    let is_kept = Safe::change(app, |held| {
        let grant = grant_for(held, id, &url);
        if !replaces && grant.clients.values().any(|known| known.source == Source::User) {
            return false;
        }
        if grant.issuer == issuer && grant.clients.get(&issuer).is_none_or(|old| old.client_id != client.client_id) {
            forget(grant);
        }
        grant.clients.insert(issuer, client);
        true
    })?;
    if is_kept {
        app.mcp.attempts.lock().remove(id);
        app.write(|tx| {
            end(tx, id);
            changed(tx);
            Ok(())
        })?;
    }
    Ok(is_kept)
}

/// The person brings the address on which the page ended, for a browser that could not come back by itself.
async fn complete(Ctx { app, .. }: Ctx, CompleteParams { id, callback }: CompleteParams) -> Result<SignIn> {
    policy::check(Rule::Mcp)?;
    door(app, &id)?;
    let port = match app.mcp.attempts.lock().get(&id).and_then(|attempt| attempt.now.as_ref()) {
        Some(Now::Waiting { page, .. }) => page.port,
        _ => return Err(Error::Invalid("id must be a server whose sign-in is in progress".into())),
    };
    let is_back = |uri: &Uri| {
        uri.scheme_str() == Some("http")
            && uri.host().is_some_and(|host| LOOPBACK.contains(&host))
            && (uri.port_u16(), uri.path()) == (Some(port), landing::PATH)
    };
    let callback = callback.trim();
    let is_its = callback.len() <= LONGEST && callback.parse().is_ok_and(|uri| is_back(&uri));
    let is_its = is_its && {
        let state = oauth::query(callback).remove("state").unwrap_or_default();
        app.mcp.attempts.lock().get(&id).is_some_and(|attempt| attempt.is_of(&state))
    };
    if !is_its {
        let redirect = landing::redirect(port);
        return Err(Error::Invalid(format!("callback must be {redirect}?... with this sign-in's state")));
    }
    come_back(app, &id, callback).await;
    app.read(|view| standing(view, &id))
}

/// Nobody came back from the page in time.
pub fn expire(app: &'static App, id: &str, state: &str) {
    {
        let mut attempts = app.mcp.attempts.lock();
        let Some(attempt) = attempts.get_mut(id).filter(|attempt| attempt.is_of(state)) else { return };
        if attempt.waiting().is_none() {
            return;
        }
        *attempt = attempt.over(Some("The sign-in page was not completed within 10 minutes".into()));
    }
    say(app).unwrap_or_else(|error| log!("mcp: {error:?}"));
}

/// A browser comes back to the address of a sign-in.
pub async fn come_back(app: &'static App, id: &str, address: &str) -> Came {
    let fields = oauth::query(address);
    let page = {
        let mut attempts = app.mcp.attempts.lock();
        let page = attempts.get(id).and_then(Attempt::waiting);
        let page = page.filter(|page| fields.get("state") == Some(&page.state)).cloned();
        // It is good for one answer.
        match (page, attempts.get_mut(id).and_then(|attempt| attempt.now.as_mut())) {
            (Some(page), Some(Now::Waiting { is_settling, .. })) => {
                *is_settling = true;
                page
            }
            _ => return Came::Astray,
        }
    };
    // The browser may hang up, and its code is good once.
    let is_in = host::task::spawn(finish(app, id.to_string(), page, fields)).await;
    if is_in.unwrap_or(false) { Came::In } else { Came::Failed }
}

/// Changes the code of a page into tokens, and tells whether that worked.
async fn finish(app: &'static App, id: String, page: Arc<Page>, fields: BTreeMap<String, String>) -> bool {
    let error = enter(app, &id, &page, &fields).await.err().map(|error| error.problem().message);
    let is_in = error.is_none();
    if let Some(attempt) = app.mcp.attempts.lock().get_mut(&id).filter(|attempt| attempt.is_of(&page.state)) {
        *attempt = attempt.over(error);
        if is_in {
            // What it was given is fresh, however soon it ends.
            attempt.tried = Time::now().0;
        }
    }
    app.mcp.moved.notify_one();
    say(app).unwrap_or_else(|error| log!("mcp: {error:?}"));
    is_in
}

async fn enter(app: &'static App, id: &str, page: &Page, fields: &BTreeMap<String, String>) -> Result<()> {
    let Page { found: Found { desk, resource, .. }, client, .. } = page;
    let code = oauth::returned(fields, desk)?;
    let redirect = landing::redirect(page.port);
    let asked = [
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", &redirect),
        ("code_verifier", &page.verifier),
        ("resource", resource),
    ];
    let tokens = match oauth::tokens(&desk.tokens, client, &asked, Time::now().0).await? {
        Ok(tokens) => tokens,
        Err(refusal) => refuse!("The authorization server refused the token request ({refusal})"),
    };
    let is_kept = Safe::change(app, |held| {
        // A change of the server takes the attempt away.
        app.mcp.attempts.lock().get(id).filter(|attempt| attempt.is_of(&page.state))?;
        let grant = held.grant(id)?;
        grant.clients.insert(desk.issuer.clone(), client.clone());
        *grant = Grant {
            url: grant.url.clone(),
            port: grant.port,
            clients: std::mem::take(&mut grant.clients),
            resource: resource.clone(),
            issuer: desk.issuer.clone(),
            token_endpoint: desk.tokens.clone(),
            revocation_endpoint: desk.revoke.clone(),
            tokens: Some(tokens.clone()),
            ..Grant::default()
        };
        Some(())
    })?;
    if is_kept.is_none() {
        host::task::spawn(revoke((desk.revoke.clone(), Some(client.clone()), tokens)));
        refuse!("The sign-in was cancelled or the server changed while it completed");
    }
    Ok(())
}

/// Gives up a sign-in that goes on, else signs out. The clients stay: they are good for the next sign-in.
pub async fn disconnect(Ctx { app, .. }: Ctx, ById { id }: ById) -> Result<SignIn> {
    app.read(|view| installed(view, &id).map(drop))?;
    let is_given_up = {
        let mut attempts = app.mcp.attempts.lock();
        attempts.get_mut(&id).is_some_and(|attempt| {
            let before = attempt.over(None);
            std::mem::replace(attempt, before).now.is_some()
        })
    };
    if !is_given_up {
        let left = match app.mcp.safe.of(&id).grant {
            Some(_) => Safe::change(app, |held| held.grant(&id).and_then(take))?,
            None => None,
        };
        app.mcp.attempts.lock().remove(&id);
        app.mcp.moved.notify_one();
        if let Some(left) = left {
            revoke(left).await;
        }
        app.write(|tx| {
            end(tx, &id);
            Ok(())
        })?;
    }
    say(app)?;
    app.read(|view| standing(view, &id))
}

/// The administrator allows no server any more: nobody signs in.
pub fn give_up(app: &App) {
    for attempt in app.mcp.attempts.lock().values_mut() {
        attempt.now = None;
    }
}
