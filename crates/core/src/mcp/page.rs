//! What comes before the page of a sign-in: where it is, for which client, and what is asked there.

use super::{
    discover::{Found, discover},
    landing::{self, Landing},
    oauth::{self, Client, Method, Source},
    safe::{Grant, Held, Safe},
    signin::door,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    token,
};
use api::mcp::{Server, Way};
use std::{collections::BTreeSet, sync::Arc};

/// Mail can be read through Boite, whatever a server or a person asks for.
const GMAIL: (&str, &str) =
    ("https://gmailmcp.googleapis.com/mcp/v1", "https://www.googleapis.com/auth/gmail.readonly");
/// The longest id and secret of a client.
const LONGEST: (usize, usize) = (512, 2048);

/// Boite may not register itself there: the person does, for this address.
#[derive(Clone)]
pub struct Needs {
    pub redirect: String,
    pub has_secret: bool,
}

/// The page of an authorization server, and what its answer is good for.
pub struct Page {
    pub address: String,
    pub port: u16,
    pub state: String,
    pub verifier: String,
    pub found: Found,
    pub client: Client,
}

pub enum Ready {
    Needs(Needs),
    Page(Arc<Page>, Landing),
}

/// A client that a person gives, if it can be one.
pub fn whole(given: api::mcp::Client) -> Result<api::mcp::Client> {
    let (id, secret) = (given.id.trim(), given.secret.filter(|secret| !secret.is_empty()));
    if id.is_empty() || given.id.len() > LONGEST.0 || given.id.contains(char::is_control) {
        return Err(Error::Invalid(format!(
            "client.id must be a client ID of up to {} characters without control characters",
            LONGEST.0
        )));
    }
    if secret.as_ref().is_some_and(|secret| secret.len() > LONGEST.1 || secret.contains(char::is_control)) {
        return Err(Error::Invalid(format!(
            "client.secret must be a client secret of up to {} characters without control characters",
            LONGEST.1
        )));
    }
    Ok(api::mcp::Client { id: id.into(), secret })
}

/// Finds where one signs in and as whom, or what the person has to give for that.
pub async fn look(
    app: &'static App,
    id: &str,
    url: &str,
    saved: &api::mcp::OAuth,
    given: Option<api::mcp::Client>,
) -> Result<Ready> {
    let found = discover(url).await?;
    let mine = app.mcp.safe.of(id).grant.filter(|grant| grant.url == url).unwrap_or_default();
    let known = mine.clients.get(&found.desk.issuer);
    let preset = saved.client_id.as_deref().filter(|id| !id.is_empty());
    // A client that the person registered comes back to one address and no other.
    let is_own = given.is_some() || known.is_some_and(|known| known.source == Source::User);
    let is_fixed = is_own || preset.is_none() && found.desk.register.is_none();
    let Some(landing) = Landing::open(mine.port, is_fixed).await? else {
        let port = mine.port.unwrap_or_default();
        refuse!(
            { "port": port },
            "port {port} is taken by another program, and the sign-in comes back to {} only, the redirect address of \
             your own client: close that program, then sign in again",
            landing::redirect(port)
        );
    };
    let redirect = landing::redirect(landing.port);
    let client = match choose(&found, given, preset, known, &redirect)? {
        Some(client) => Some(client),
        None => oauth::register(&found.desk, &redirect).await?,
    };
    if !door(app, id).is_ok_and(|(_, now, _)| now == url) {
        refuse!("The server changed while its sign-in started");
    }
    let wanted = Safe::change(app, |held| {
        let grant = grant_for(held, id, url);
        grant.port = Some(landing.port);
        // It stays, or the next sign-in would register another.
        grant.clients.extend(client.clone().map(|client| (found.desk.issuer.clone(), client)));
        grant.wanted_scope.clone()
    })?;
    let Some(client) = client else {
        let has_secret = oauth::method(&found.desk, false).is_none();
        return Ok(Ready::Needs(Needs { redirect, has_secret }));
    };
    let (state, (verifier, shown)) = (token::id::<32>(""), oauth::pkce());
    let scope = scope(url, saved.scope.as_deref(), &found, wanted.as_deref());
    let address = oauth::page(&found, &client.client_id, &redirect, &state, &shown, scope.as_deref());
    let page = Page { address, port: landing.port, state, verifier, found, client };
    Ok(Ready::Page(page.into(), landing))
}

/// What came of the sign-ins at the address of a server, and of no other that it had.
fn grant_for<'a>(held: &'a mut Held, id: &str, url: &str) -> &'a mut Grant {
    let grant = held.servers.entry(id.into()).or_default().grant.get_or_insert_default();
    if grant.url != url {
        *grant = Grant { url: url.into(), ..Grant::default() };
    }
    grant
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
        let Some(method) = oauth::method(&found.desk, given.secret.is_some()) else {
            let has = given.secret.is_some();
            let what = if has { "takes no client secret Boite can send" } else { "needs a client secret" };
            refuse!("The authorization server {what}");
        };
        return Ok(Some(made(&given.id, given.secret, method, Source::User)));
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

/// What the agent is told of what such a server refuses, so that it neither tries again nor asks for more.
pub fn is_read_only(server: &Server) -> Option<String> {
    let is_it = matches!(&server.way, Way::Http { url, .. } if url == GMAIL.0);
    is_it.then(|| {
        format!(
            "{} is read-only in Boite (gmail.readonly): sending, replying, forwarding, drafts, deleting, spam and labels \
             are refused. Do not retry and do not ask for more access; tell the user what you would have done instead.",
            server.name
        )
    })
}
