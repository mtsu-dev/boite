//! The tokens of the servers one is signed in at. Each is renewed before it runs out, once however many ask at that
//! moment, and given up where it came from when nobody takes it any more.

use super::{
    link::Trouble,
    oauth::{self, Tokens},
    safe::{Grant, Safe},
    signin::say,
};
use crate::{
    App,
    error::{Result, log, refuse},
    policy,
};
use api::{
    Time,
    mcp::{Failure, Server},
    policy::Rule,
};

/// A token is renewed when it has less than this left, in milliseconds.
const EARLY: i64 = 60_000;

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
